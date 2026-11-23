//! Conversations (copy.md, section 9): Gmail's own on Gmail (SYNC-85);
//! References elsewhere, with placeholders and loops (CONT-49), and the
//! subject fallback's rules (CONT-50).

use std::collections::BTreeSet;

use owl_bench::Sandbox;
use owl_store::{Address, AddressRole, Content, NewMessage, Options, Store, ThreadId};
use owl_sync::threads::{Node, base_subject, thread_new, tree};
use owl_types::{AccountId, LocalId};

const DAY: i64 = 24 * 3600;
/// 1 November 2026, 09:00 UTC.
const T0: i64 = 1_793_610_000;

struct Bench {
    _sandbox: Sandbox,
    store: Store,
}

impl Bench {
    fn new() -> Bench {
        let sandbox = Sandbox::new();
        let account = AccountId::try_from("perso".to_owned()).unwrap();
        let store = Store::open(&sandbox.root().join("store"), &account, Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"));
        Bench {
            _sandbox: sandbox,
            store,
        }
    }

    fn put(&mut self, mail: &Mail) -> LocalId {
        self.store.put(&mail.message()).unwrap().id()
    }

    fn thread(&mut self) {
        thread_new(&mut self.store).unwrap();
    }

    fn thread_of(&self, id: LocalId) -> ThreadId {
        self.store
            .thread_of(id)
            .unwrap()
            .unwrap_or_else(|| panic!("message {} in no conversation", id.0))
    }

    fn conversations(&self, ids: &[LocalId]) -> usize {
        ids.iter()
            .map(|&id| self.thread_of(id))
            .collect::<BTreeSet<_>>()
            .len()
    }

    fn tree_of(&self, id: LocalId) -> Vec<Node> {
        tree(&self.store.conversation(self.thread_of(id)).unwrap())
    }
}

/// An invented message: header fields only, as the copy's first phase
/// stores them.
#[derive(Clone)]
struct Mail {
    id: Option<&'static str>,
    references: Vec<&'static str>,
    subject: &'static str,
    from: &'static str,
    to: &'static str,
    at: i64,
    gm_thrid: Option<u64>,
}

fn mail(id: &'static str, subject: &'static str) -> Mail {
    Mail {
        id: Some(id),
        references: Vec::new(),
        subject,
        from: "alice@example.com",
        to: "bob@example.com",
        at: T0,
        gm_thrid: None,
    }
}

impl Mail {
    fn refs(mut self, references: &[&'static str]) -> Mail {
        self.references = references.to_vec();
        self
    }

    fn from(mut self, from: &'static str) -> Mail {
        self.from = from;
        self
    }

    fn at(mut self, at: i64) -> Mail {
        self.at = at;
        self
    }

    fn gmail(mut self, thrid: u64) -> Mail {
        self.gm_thrid = Some(thrid);
        self
    }

    fn message(&self) -> NewMessage<'static> {
        let address = |role, address: &str| Address {
            role,
            name: None,
            address: address.to_owned(),
        };
        NewMessage {
            content: Content::Headers { size: 1000 },
            gm_thrid: self.gm_thrid,
            internal_date: self.at,
            date: Some(self.at),
            message_id: self.id.map(str::to_owned),
            in_reply_to: self.references.last().map(|r| (*r).to_owned()),
            references: self.references.iter().map(|r| (*r).to_owned()).collect(),
            subject: self.subject.to_owned(),
            sender: self.from.to_owned(),
            addresses: vec![
                address(AddressRole::From, self.from),
                address(AddressRole::To, self.to),
            ],
            ..NewMessage::default()
        }
    }
}

fn leaf(id: LocalId, message_id: &str) -> Node {
    Node {
        message: Some(id),
        message_id: Some(message_id.to_owned()),
        children: Vec::new(),
    }
}

/// SYNC-85: three messages chained by References, which Gmail puts in two
/// conversations, are two conversations here, as on the phone.
#[test]
fn gmail_threads_are_gmails_own() {
    let mut bench = Bench::new();
    let a = bench.put(&mail("a@example.com", "Plans").gmail(100));
    let b = bench.put(
        &mail("b@example.com", "Re: Plans")
            .refs(&["a@example.com"])
            .gmail(100),
    );
    let c = bench.put(
        &mail("c@example.com", "Re: Plans")
            .refs(&["a@example.com", "b@example.com"])
            .gmail(200),
    );
    bench.thread();
    assert_eq!(bench.thread_of(a), bench.thread_of(b));
    assert_ne!(bench.thread_of(b), bench.thread_of(c));
    assert_eq!(bench.conversations(&[a, b, c]), 2);
}

/// CONT-49's four messages: A; B referencing A; C with only In-Reply-To
/// A; D, an Outlook reply without references, "RE : sujet". One
/// conversation rooted at A, in whatever order they arrive.
#[test]
fn four_messages_are_one_conversation_rooted_at_a() {
    let a = mail("a@example.com", "sujet");
    let b = mail("b@example.com", "Re: sujet")
        .refs(&["a@example.com"])
        .from("bob@example.com")
        .at(T0 + 3600);
    let c = Mail {
        to: "alice@example.com",
        ..mail("c@example.com", "Re: sujet")
            .refs(&["a@example.com"])
            .from("carol@example.com")
            .at(T0 + 7200)
    };
    let d = mail("d@example.com", "RE : sujet")
        .from("bob@example.com")
        .at(T0 + DAY);
    for order in [[&a, &b, &c, &d], [&d, &c, &b, &a], [&b, &d, &c, &a]] {
        let mut bench = Bench::new();
        let mut ids = Vec::new();
        for m in order {
            ids.push(bench.put(m));
            // Threaded as they arrive, one at a time.
            bench.thread();
        }
        let id_of = |m: &Mail| ids[order.iter().position(|o| o.id == m.id).unwrap()];
        assert_eq!(bench.conversations(&ids), 1);
        let (a, b, c, d) = (id_of(&a), id_of(&b), id_of(&c), id_of(&d));
        assert_eq!(
            bench.tree_of(a),
            [Node {
                message: Some(a),
                message_id: Some("a@example.com".to_owned()),
                children: vec![
                    leaf(b, "b@example.com"),
                    leaf(c, "c@example.com"),
                    leaf(d, "d@example.com"),
                ],
            }]
        );
    }
}

/// CONT-49 without A: B and C stay one conversation, siblings under a
/// placeholder for A.
#[test]
fn without_a_b_and_c_are_siblings_under_a_placeholder() {
    let mut bench = Bench::new();
    let b = bench.put(&mail("b@example.com", "Re: sujet").refs(&["a@example.com"]));
    let c = bench.put(
        &mail("c@example.com", "Re: sujet")
            .refs(&["a@example.com"])
            .at(T0 + 60),
    );
    bench.thread();
    assert_eq!(bench.conversations(&[b, c]), 1);
    assert_eq!(
        bench.tree_of(b),
        [Node {
            message: None,
            message_id: Some("a@example.com".to_owned()),
            children: vec![leaf(b, "b@example.com"), leaf(c, "c@example.com")],
        }]
    );
}

/// CONT-49's loop: X and Y referencing each other, and a chain naming
/// itself, are threaded and shown without a hang, and without a loop.
#[test]
fn a_loop_does_not_hang() {
    let mut bench = Bench::new();
    let x = bench.put(&mail("x@example.com", "boucle").refs(&["y@example.com"]));
    let y = bench.put(
        &mail("y@example.com", "Re: boucle")
            .refs(&["x@example.com"])
            .at(T0 + 60),
    );
    let z = bench.put(
        &mail("z@example.com", "Re: boucle")
            .refs(&[
                "x@example.com",
                "z@example.com",
                "y@example.com",
                "x@example.com",
            ])
            .at(T0 + 120),
    );
    bench.thread();
    assert_eq!(bench.conversations(&[x, y, z]), 1);
    let shown = bench.tree_of(x);
    let mut seen = Vec::new();
    fn walk(nodes: &[Node], seen: &mut Vec<LocalId>) {
        for n in nodes {
            seen.extend(n.message);
            walk(&n.children, seen);
        }
    }
    walk(&shown, &mut seen);
    seen.sort();
    assert_eq!(seen, [x, y, z], "each message shown once: {shown:?}");
}

/// CONT-50: localised prefixes and a list's tag give the same base
/// subject.
#[test]
fn base_subjects_drop_localised_prefixes_and_tags() {
    for subject in [
        "Devis 2024",
        "RE : Devis 2024",
        "TR: RE : Devis 2024",
        "AW: Devis 2024",
        "Réf. Devis 2024",
        "re[2]: Devis 2024",
        "回复：Devis 2024",
        "Fwd:Re: DEVIS 2024",
    ] {
        let expected = if subject.starts_with("Réf.") {
            // Not a prefix without its colon.
            "ref devis 2024"
        } else {
            "devis 2024"
        };
        assert_eq!(base_subject(subject), expected, "{subject:?}");
    }
    assert_eq!(base_subject("[liste-dev] Re: Bug"), "bug");
    assert_eq!(base_subject("Re: [liste-dev] Bug"), "bug");
    assert_eq!(base_subject("[liste-dev]"), "liste dev");
    assert_eq!(
        base_subject("Réunion : ordre du jour"),
        "reunion ordre du jour"
    );
}

/// CONT-50's first case: four messages without references, the same base
/// subject and people: one conversation.
#[test]
fn the_same_subject_and_people_join() {
    let mut bench = Bench::new();
    let ids: Vec<LocalId> = [
        "Devis 2024",
        "RE : Devis 2024",
        "TR: RE : Devis 2024",
        "AW: Devis 2024",
    ]
    .iter()
    .enumerate()
    .map(|(i, subject)| {
        let id = [
            "1@example.com",
            "2@example.com",
            "3@example.com",
            "4@example.com",
        ][i];
        bench.put(&mail(id, subject).at(T0 + i as i64 * DAY))
    })
    .collect();
    bench.thread();
    assert_eq!(bench.conversations(&ids), 1);
}

/// CONT-50's second case, and the fallback's other limits: a generic
/// subject, other people, too far apart, too short, or references on one
/// side keep conversations apart.
#[test]
fn a_subject_alone_does_not_join_unrelated_mail() {
    let mut bench = Bench::new();
    let pairs = [
        // Two "Facture" from different senders, two years apart.
        (
            mail("f1@example.com", "Facture"),
            Mail {
                to: "dave@example.com",
                ..mail("f2@example.com", "Facture")
                    .from("shop@example.com")
                    .at(T0 + 730 * DAY)
            },
        ),
        // Generic, even between the same people on the same day.
        (
            mail("h1@example.com", "Bonjour"),
            mail("h2@example.com", "Re: Bonjour").at(T0 + 60),
        ),
        // No one in common.
        (
            mail("p1@example.com", "Projet jardin"),
            Mail {
                to: "erin@example.com",
                ..mail("p2@example.com", "Projet jardin").from("frank@example.com")
            },
        ),
        // 31 days apart.
        (
            mail("l1@example.com", "Location vacances"),
            mail("l2@example.com", "Location vacances").at(T0 + 31 * DAY),
        ),
        // Three characters.
        (
            mail("s1@example.com", "Bug"),
            mail("s2@example.com", "Re: Bug").at(T0 + 60),
        ),
        // One has references (to a message not here).
        (
            mail("r1@example.com", "Compte rendu"),
            mail("r2@example.com", "Re: Compte rendu")
                .refs(&["elsewhere@example.com"])
                .at(T0 + 60),
        ),
    ];
    for (first, second) in &pairs {
        let one = bench.put(first);
        let two = bench.put(second);
        bench.thread();
        assert_eq!(
            bench.conversations(&[one, two]),
            2,
            "{:?} and {:?} joined",
            first.subject,
            second.subject
        );
    }
}

/// A reply that arrives before what it answers, and a third message that
/// links both: the conversations merge, nothing is left behind.
#[test]
fn conversations_merge_when_a_message_links_them() {
    let mut bench = Bench::new();
    let b = bench.put(&mail("b@example.com", "Re: Un").refs(&["a@example.com"]));
    let y = bench.put(&mail("y@example.com", "Re: Deux").refs(&["x@example.com"]));
    bench.thread();
    assert_eq!(bench.conversations(&[b, y]), 2);
    let z = bench.put(
        &mail("z@example.com", "Re: Un et deux")
            .refs(&["a@example.com", "x@example.com"])
            .at(T0 + 60),
    );
    bench.thread();
    assert_eq!(bench.conversations(&[b, y, z]), 1);
    let members = bench.store.conversation(bench.thread_of(b)).unwrap();
    assert_eq!(members.len(), 3);
}
