//! Sprint 4's search (ticket 4.2, search-mcp.md sections 2, 3 and 6): an
//! `owl-query` query on a seeded store, for the user and for an agent.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::time::Instant;

use owl_query::{Clock, Day, Query};
use owl_store::{
    Address, AddressRole, Apart, Audience, ByHand, Content, ConversationId, Cursor, DateSource,
    Listed, MessageState, NewAttachment, NewMessage, Pace, Results, Rights, Store, Who,
};
use owl_types::{
    Actor, AgentsDo, AgentsRead, Gesture, GestureKind, GmMsgId, LocalId, Origin, Uid, UidValidity,
};
use unicode_normalization::UnicodeNormalization;

use crate::common::Bench;

const ME: &str = "alex@example.com";
const ALL_MAIL: &str = "[Gmail]/All Mail";
const TRASH: &str = "[Gmail]/Trash";
const SPAM: &str = "[Gmail]/Spam";

/// 21 November 2026: the clock relative dates are read against.
fn clock() -> Clock {
    Clock::new(Day::new(2026, 11, 21).unwrap())
}

/// 10:00 UTC on a day (the tests run under `TZ=UTC`).
fn at(year: i64, month: i64, day: i64) -> i64 {
    // Howard Hinnant's days_from_civil.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400 + 10 * 3_600
}

/// A mail as the copy would store it, on Gmail.
#[derive(Clone)]
struct Mail<'a> {
    /// Its Gmail id, and its row's id when stored in order.
    n: u64,
    /// Its Gmail conversation; `n` when 0.
    thread: u64,
    date: i64,
    subject: &'a str,
    from: (&'a str, &'a str),
    to: &'a [&'a str],
    text: String,
    files: &'a [&'a str],
    labels: &'a [&'a str],
    seen: bool,
    mailbox: &'a str,
    /// Its verdict, as the writer commits it.
    apart: Apart,
    /// Its facts say a person wrote to the account directly.
    direct: bool,
}

impl Default for Mail<'_> {
    fn default() -> Self {
        Mail {
            n: 0,
            thread: 0,
            date: at(2020, 1, 1),
            subject: "",
            from: ("Alex", ME),
            to: &[],
            text: String::new(),
            files: &[],
            labels: &[],
            seen: true,
            mailbox: ALL_MAIL,
            apart: Apart::default(),
            direct: false,
        }
    }
}

fn put(store: &mut Store, mail: &Mail<'_>) -> LocalId {
    let raw = format!("invented mail {}", mail.n).into_bytes();
    let mut addresses = vec![Address {
        role: AddressRole::From,
        name: Some(mail.from.0.to_owned()),
        address: mail.from.1.to_owned(),
    }];
    addresses.extend(mail.to.iter().map(|to| Address {
        role: AddressRole::To,
        name: None,
        address: (*to).to_owned(),
    }));
    let id = store
        .put(&NewMessage {
            content: Content::Full(&raw),
            gm_msgid: Some(GmMsgId(mail.n)),
            gm_thrid: Some(if mail.thread == 0 {
                mail.n
            } else {
                mail.thread
            }),
            internal_date: mail.date,
            date: Some(mail.date),
            date_source: DateSource::Header,
            subject: mail.subject.to_owned(),
            sender: mail.from.0.to_owned(),
            flags: if mail.seen {
                vec!["\\Seen".to_owned()]
            } else {
                Vec::new()
            },
            locations: vec![Uid {
                mailbox: mail.mailbox.to_owned(),
                validity: UidValidity(NonZeroU32::new(7).unwrap()),
                uid: NonZeroU32::new(mail.n as u32).unwrap(),
            }],
            labels: mail.labels.iter().map(|l| (*l).to_owned()).collect(),
            addresses,
            attachments: mail
                .files
                .iter()
                .enumerate()
                .map(|(i, name)| NewAttachment {
                    part: (i + 2).to_string(),
                    name: Some((*name).to_owned()),
                    mime_type: "application/pdf".to_owned(),
                    size: 12_000,
                })
                .collect(),
            visible_text: mail.text.clone(),
            apart: mail.apart,
            facts: mail.direct.then(|| owl_facts::Facts {
                direct: true,
                ..owl_facts::Facts::default()
            }),
            ..NewMessage::default()
        })
        .unwrap()
        .id();
    assert_eq!(
        id,
        LocalId(mail.n as i64),
        "mail {} stored out of order",
        mail.n
    );
    id
}

/// Gmail's mailboxes, by their special use.
fn gmail_mailboxes(store: &mut Store) {
    store
        .mailboxes_listed(&[
            Listed {
                name: ALL_MAIL,
                special_use: Some("\\All"),
                synced: true,
            },
            Listed {
                name: TRASH,
                special_use: Some("\\Trash"),
                synced: true,
            },
            Listed {
                name: SPAM,
                special_use: Some("\\Junk"),
                synced: true,
            },
        ])
        .unwrap();
    // As the copy records each one's UIDVALIDITY when it selects it.
    for name in [ALL_MAIL, TRASH, SPAM] {
        store
            .mailbox_validity(name, UidValidity(NonZeroU32::new(7).unwrap()))
            .unwrap();
    }
}

fn parse(input: &str) -> Query {
    owl_query::parse(input, clock()).unwrap_or_else(|e| panic!("{input:?}: {e}"))
}

fn search(store: &Store, input: &str, audience: &Audience) -> Results {
    store.query(&parse(input), audience, 200, None).unwrap()
}

/// The newest matching message of each conversation found, by its `n`.
fn found(store: &Store, input: &str) -> BTreeSet<i64> {
    let results = search(store, input, &Audience::User);
    assert_eq!(results.next, None, "{input}: one page");
    results.page.iter().map(|c| c.newest.0).collect()
}

/// Eight mails, each its own conversation: one or two per operator.
fn seed_operators(store: &mut Store) {
    gmail_mailboxes(store);
    let mails = [
        Mail {
            n: 1,
            date: at(2018, 3, 2),
            subject: "Devis portail v2",
            from: ("Hélène Vauquois", "helene@ateliers-vauquois.example"),
            to: &[ME],
            text: "Bonjour, voici le devis.".to_owned(),
            files: &["devis-portail-v2.pdf"],
            labels: &["\\Inbox", "Clients"],
            seen: false,
            ..Mail::default()
        },
        Mail {
            n: 2,
            date: at(2018, 3, 3),
            subject: "Re: Devis portail v2",
            to: &["helene@ateliers-vauquois.example"],
            text: "Merci, je regarde.".to_owned(),
            labels: &["\\Sent"],
            ..Mail::default()
        },
        Mail {
            n: 3,
            date: at(2024, 3, 5),
            subject: "Relevé de compte",
            from: ("Banque", "noreply@banque.example"),
            to: &[ME],
            text: "Votre relevé de mars est disponible.".to_owned(),
            labels: &["Banque", "Projets/Été"],
            ..Mail::default()
        },
        Mail {
            n: 4,
            date: at(2019, 6, 10),
            subject: "Facture FA-2019-00123",
            from: ("Jean Dupont", "jean.dupont@acme.example"),
            to: &[ME],
            text: "Ci-joint la facture FA-2019-00123.".to_owned(),
            files: &["facture.pdf"],
            labels: &["\\Inbox"],
            seen: false,
            ..Mail::default()
        },
        Mail {
            n: 5,
            date: at(2026, 11, 20),
            subject: "Planning",
            from: ("Claire", "claire@example.com"),
            to: &[ME],
            // CONT-52's sentence, decomposed as macOS writes it.
            text: "Réunion à l’été chez Œuvre & Cie, jusqu’à lundi"
                .nfd()
                .collect(),
            labels: &["\\Inbox"],
            ..Mail::default()
        },
        Mail {
            n: 6,
            date: at(2020, 1, 1),
            subject: "Ancien devis",
            from: ("Claire", "claire@example.com"),
            text: "Un devis obsolète.".to_owned(),
            mailbox: TRASH,
            ..Mail::default()
        },
        Mail {
            n: 7,
            date: at(2021, 1, 1),
            subject: "Gagnez un devis",
            from: ("Promo", "promo@spam.example"),
            mailbox: SPAM,
            ..Mail::default()
        },
        Mail {
            n: 8,
            date: at(2026, 11, 21),
            subject: "Brouillon devis",
            labels: &["\\Draft"],
            ..Mail::default()
        },
    ];
    for mail in &mails {
        put(store, mail);
    }
}

fn set(ns: &[i64]) -> BTreeSet<i64> {
    ns.iter().copied().collect()
}

#[test]
fn each_operator_and_its_negation() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_operators(&mut store);
    // Trash and spam left out unless asked for; drafts unless `in:drafts`
    // asks (writing.md, section 4).
    let everything = store
        .query(&Query::all(Vec::new()), &Audience::User, 200, None)
        .unwrap();
    let universe: BTreeSet<i64> = everything.page.iter().map(|c| c.newest.0).collect();
    assert_eq!(universe, set(&[1, 2, 3, 4, 5]));

    let table: &[(&str, &[i64])] = &[
        ("devis", &[1, 2]),
        ("\"portail v2\"", &[1, 2]),
        ("fact*", &[4]),
        ("from:ateliers-vauquois.example", &[1]),
        ("from:helene", &[1]),
        ("from:\"Hélène Vauquois\"", &[1]),
        ("from:helene@ateliers-vauquois.example", &[1]),
        ("to:helene", &[2]),
        ("subject:\"relevé de compte\"", &[3]),
        ("subject:devis", &[1, 2]),
        ("filename:pdf", &[1, 4]),
        ("filename:facture", &[4]),
        ("has:attachment", &[1, 4]),
        ("is:unread", &[1, 4]),
        ("is:read", &[2, 3, 5]),
        ("in:inbox", &[1, 4, 5]),
        ("in:sent", &[2]),
        ("in:drafts", &[8]),
        ("in:trash", &[6]),
        ("in:spam", &[7]),
        ("in:anywhere", &[1, 2, 3, 4, 5, 6, 7]),
        ("label:clients", &[1]),
        ("label:projets/ete", &[3]),
        ("label:\"PROJETS/été\"", &[3]),
        ("label:projets", &[]),
        ("before:2019", &[1, 2]),
        ("after:2024", &[3, 5]),
        ("older_than:1y", &[1, 2, 3, 4]),
        ("newer_than:2d", &[5]),
        ("after:hier", &[5]),
        ("after:aujourd'hui", &[]),
    ];
    for (input, expected) in table {
        assert_eq!(found(&store, input), set(expected), "{input}");
        // Its negation: what is left of the default scope.
        let negated = format!("-{input}");
        let left: BTreeSet<i64> = universe.difference(&set(expected)).copied().collect();
        assert_eq!(found(&store, &negated), left, "{negated}");
    }
    assert_eq!(found(&store, "after:2024 before:2026-11"), set(&[3]));
    assert_eq!(found(&store, "after:2024 -before:2026-11"), set(&[5]));
    // Asking for the bins with a word.
    assert_eq!(found(&store, "devis in:anywhere"), set(&[1, 2, 6, 7]));
    assert_eq!(found(&store, "devis in:drafts"), set(&[8]));
    assert_eq!(found(&store, "devis in:trash"), set(&[6]));
}

#[test]
fn every_part_must_match_the_same_message() {
    let bench = Bench::new();
    let mut store = bench.open();
    // One conversation: Hélène asks, Alex answers.
    put(
        &mut store,
        &Mail {
            n: 1,
            thread: 100,
            date: at(2018, 3, 2),
            subject: "Devis portail",
            from: ("Hélène Vauquois", "helene@ateliers-vauquois.example"),
            to: &[ME],
            text: "Voici le devis.".to_owned(),
            files: &["devis.pdf"],
            ..Mail::default()
        },
    );
    put(
        &mut store,
        &Mail {
            n: 2,
            thread: 100,
            date: at(2018, 3, 3),
            subject: "Re: Devis portail",
            to: &["helene@ateliers-vauquois.example"],
            text: "Merci beaucoup.".to_owned(),
            ..Mail::default()
        },
    );
    // Each holds in the conversation, never on one message.
    assert_eq!(found(&store, "from:helene merci"), set(&[]));
    assert_eq!(found(&store, "has:attachment merci"), set(&[]));
    assert_eq!(found(&store, "from:alex filename:pdf"), set(&[]));
    assert_eq!(found(&store, "merci -from:alex"), set(&[]));
    // On one message, the conversation by that message.
    assert_eq!(found(&store, "from:helene devis"), set(&[1]));
    let results = search(&store, "portail", &Audience::User);
    assert_eq!((results.conversations, results.messages), (1, 2));
    let conversation = &results.page[0];
    assert_eq!(
        (
            conversation.newest,
            conversation.messages,
            conversation.matching
        ),
        (LocalId(2), 2, 2)
    );
    let results = search(&store, "merci", &Audience::User);
    assert_eq!((results.page[0].messages, results.page[0].matching), (2, 1));
}

/// The mails of `owl-sync`'s `gmail::search::`, each its own
/// conversation: `t1` and `t2` (7, 8) in the Trash.
fn seed_groups(store: &mut Store) {
    gmail_mailboxes(store);
    let mails = [
        (1, "alpha bravo", ALL_MAIL, true),
        (2, "alpha charlie", ALL_MAIL, true),
        (3, "charlie", ALL_MAIL, false),
        (4, "bravo", ALL_MAIL, true),
        (5, "alpha", ALL_MAIL, false),
        (6, "yankee", ALL_MAIL, true),
        (7, "xray yankee", TRASH, true),
        (8, "yankee", TRASH, true),
    ];
    for (n, text, mailbox, seen) in mails {
        put(
            store,
            &Mail {
                n,
                text: text.to_owned(),
                mailbox,
                seen,
                ..Mail::default()
            },
        );
    }
}

/// `a b OR c` is `a (b OR c)`, as Gmail answered `X-GM-RAW` on the test
/// account on 2026-12-29 (`owl-sync`'s `gmail::search::`), with the same
/// mails: these are its answers.
#[test]
fn or_binds_as_gmail_answered() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_groups(&mut store);
    let measured: &[(&str, &[i64])] = &[
        ("alpha bravo OR charlie", &[1, 2]),
        ("alpha (bravo OR charlie)", &[1, 2]),
        ("(alpha bravo) OR charlie", &[1, 2, 3]),
        ("bravo OR charlie alpha", &[1, 2]),
        ("alpha AND bravo OR charlie", &[1, 2]),
        ("alpha bravo or charlie", &[]),
        ("alpha -(bravo OR charlie)", &[5]),
        ("yankee", &[6]),
    ];
    for (input, expected) in measured {
        assert_eq!(found(&store, input), set(expected), "{input}");
    }
    // Braces, negated groups, and an OR across FTS5 and the rest.
    let ours: &[(&str, &[i64])] = &[
        ("{bravo charlie}", &[1, 2, 3, 4]),
        ("{bravo charlie} alpha", &[1, 2]),
        ("alpha -{bravo charlie}", &[5]),
        ("alpha -(alpha bravo)", &[2, 5]),
        ("alpha (is:unread OR bravo)", &[1, 5]),
        ("is:unread OR bravo", &[1, 3, 4, 5]),
        ("-(is:unread OR bravo) {alpha charlie}", &[2]),
        ("(alpha OR bravo) (bravo OR charlie)", &[1, 2, 4]),
        ("alpha OR (bravo -alpha)", &[1, 2, 4, 5]),
    ];
    for (input, expected) in ours {
        assert_eq!(found(&store, input), set(expected), "{input}");
    }
}

/// The Trash comes in when any branch asks for it, under no `-`, and then
/// for the whole query: Gmail's reading of one branch cannot be told over
/// IMAP (gmail-misses.md section 2.1).
#[test]
fn in_trash_in_one_branch_brings_the_trash_in() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_groups(&mut store);
    assert_eq!(found(&store, "(in:trash xray) OR yankee"), set(&[6, 7, 8]));
    assert_eq!(found(&store, "{in:trash alpha} yankee"), set(&[7, 8]));
    assert_eq!(found(&store, "-(in:trash) yankee"), set(&[6]));
    assert_eq!(found(&store, "-(-in:trash) yankee"), set(&[7, 8]));
}

#[test]
fn cont_52_s_sentence_and_cont_54_s_identifiers() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_operators(&mut store);
    for input in [
        "ete",
        "été",
        "oeuvre",
        "œuvre",
        "reunion",
        "l'été",
        "l’été",
        "lundi",
    ] {
        assert_eq!(found(&store, input), set(&[5]), "{input}");
        let typed: String = input.nfd().collect();
        assert_eq!(found(&store, &typed), set(&[5]), "{input} in NFD");
    }
    // Identifiers fold into phrases: each finds what it names.
    for input in [
        "FA-2019-00123",
        "fa-2019-00123",
        "00123",
        "jean.dupont@acme.example",
        "from:jean.dupont@acme.example",
        "subject:FA-2019-00123",
    ] {
        assert_eq!(found(&store, input), set(&[4]), "{input}");
    }
    assert_eq!(found(&store, "FA-2019-00124"), set(&[]));
}

#[test]
fn deleted_on_server_is_found_and_marked() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_operators(&mut store);
    let gone = store
        .mark_gone(&Uid {
            mailbox: ALL_MAIL.to_owned(),
            validity: UidValidity(NonZeroU32::new(7).unwrap()),
            uid: NonZeroU32::new(4).unwrap(),
        })
        .unwrap();
    assert_eq!(gone, Some(LocalId(4)));
    let results = search(&store, "facture", &Audience::User);
    assert_eq!(results.page.len(), 1);
    assert_eq!(results.page[0].state, MessageState::DeletedOnServer);
    let results = search(&store, "devis", &Audience::User);
    assert!(
        results
            .page
            .iter()
            .all(|c| c.state == MessageState::Present)
    );
}

#[test]
fn unread_is_the_view_with_waiting_gestures() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_operators(&mut store);
    assert_eq!(found(&store, "is:unread"), set(&[1, 4]));
    let user = Who {
        actor: Actor::User,
        origin: Origin::Window,
    };
    let rights = Rights {
        account: "Travail",
        agents_on: true,
        agents_do: AgentsDo::Tidy,
        agents_read: &Audience::User,
    };
    let mut record = |kind, messages: &[i64]| {
        store
            .record(
                &user,
                &Gesture::on_messages(kind, messages.iter().map(|m| LocalId(*m)).collect()),
                &rights,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap();
    };
    // Read here, not yet on the server; then 3 marked unread; 5 archived.
    record(GestureKind::MarkRead, &[1]);
    record(GestureKind::MarkUnread, &[3]);
    record(GestureKind::Archive, &[5]);
    assert_eq!(found(&store, "is:unread"), set(&[3, 4]));
    assert_eq!(found(&store, "is:read"), set(&[1, 2, 5]));
    assert_eq!(found(&store, "in:inbox"), set(&[1, 4]));
    assert_eq!(found(&store, "-in:inbox"), set(&[2, 3, 5]));
}

/// The Trash is the view too (triage.md section 4): a mail trashed here and
/// not yet sent is found by `in:trash` and by no other search; one put back
/// here, though still in the server's Trash, is found as any other.
#[test]
fn the_trash_is_the_view_with_waiting_gestures() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_operators(&mut store);
    assert_eq!(found(&store, "in:trash"), set(&[6]));
    assert_eq!(found(&store, "facture"), set(&[4]));
    let user = Who {
        actor: Actor::User,
        origin: Origin::Window,
    };
    let rights = Rights {
        account: "Travail",
        agents_on: true,
        agents_do: AgentsDo::Tidy,
        agents_read: &Audience::User,
    };
    let mut record = |kind, messages: &[i64]| {
        store
            .record(
                &user,
                &Gesture::on_messages(kind, messages.iter().map(|m| LocalId(*m)).collect()),
                &rights,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap();
    };
    record(GestureKind::Trash, &[4]);
    record(GestureKind::Untrash, &[6]);
    assert_eq!(found(&store, "in:trash"), set(&[4]));
    assert_eq!(found(&store, "facture"), set(&[]));
    assert_eq!(found(&store, "facture in:trash"), set(&[4]));
    // 8 is a draft: out of every search but `in:drafts` (writing.md, section 4).
    assert_eq!(found(&store, "-in:trash devis"), set(&[1, 2, 6]));
    assert_eq!(found(&store, "devis"), set(&[1, 2, 6]));
    assert_eq!(found(&store, "in:anywhere facture"), set(&[4]));
}

#[test]
fn mail_added_between_two_pages_neither_repeats_nor_hides_a_result() {
    let bench = Bench::new();
    let mut store = bench.open();
    // 120 conversations of two mails about a report, a day apart each.
    for i in 0..120u64 {
        for j in 0..2u64 {
            put(
                &mut store,
                &Mail {
                    n: i * 2 + j + 1,
                    thread: 1_000 + i,
                    date: at(2020, 1, 1) + (i as i64) * 86_400 + j as i64 * 60,
                    subject: "Rapport hebdomadaire",
                    text: format!("Le rapport numéro {i}."),
                    ..Mail::default()
                },
            );
        }
    }
    let query = parse("rapport");
    let first = store.query(&query, &Audience::User, 50, None).unwrap();
    assert_eq!((first.conversations, first.messages), (120, 240));
    assert_eq!(first.page.len(), 50);
    // Newest first: the conversation of day 119, then 118…
    assert_eq!(
        first.page[0].id,
        ConversationId::Thread(threadid(&store, 239))
    );
    let cursor = first.next.unwrap();
    // Through the link and back.
    assert_eq!(Cursor::decode(&cursor.encode()), Some(cursor));
    assert_eq!(Cursor::decode("1.2"), None);

    // Before the next page: an answer in a conversation already shown, one
    // in a conversation not shown yet (newer than all: it would jump
    // ahead), and a new conversation.
    let mut n = 241;
    for thread in [1_000 + 119, 1_000 + 10] {
        put(
            &mut store,
            &Mail {
                n,
                thread,
                date: at(2026, 1, 1),
                subject: "Re: Rapport hebdomadaire",
                text: "Un rapport de plus.".to_owned(),
                ..Mail::default()
            },
        );
        n += 1;
    }
    put(
        &mut store,
        &Mail {
            n,
            date: at(2026, 1, 2),
            subject: "Rapport annuel",
            text: "Le rapport de l'année.".to_owned(),
            ..Mail::default()
        },
    );

    let mut seen: Vec<ConversationId> = first.page.iter().map(|c| c.id).collect();
    let mut next = first.next;
    while let Some(cursor) = next {
        let page = store
            .query(&query, &Audience::User, 50, Some(cursor))
            .unwrap();
        // The counts are the first page's.
        assert_eq!((page.conversations, page.messages), (120, 240));
        seen.extend(page.page.iter().map(|c| c.id));
        next = page.next;
    }
    let unique: BTreeSet<_> = seen.iter().collect();
    assert_eq!(seen.len(), 120, "a result repeated or hidden");
    assert_eq!(unique.len(), 120, "a result repeated");
    // A new search sees the new mail.
    let again = store.query(&query, &Audience::User, 50, None).unwrap();
    assert_eq!((again.conversations, again.messages), (121, 243));
}

fn threadid(store: &Store, n: i64) -> owl_store::ThreadId {
    store.thread_of(LocalId(n)).unwrap().unwrap()
}

/// S22: a client's whole history, eight years both ways, by name or
/// domain, by year, with its attachments.
#[test]
fn a_client_s_eight_years_are_found_whole_by_name_and_by_domain() {
    let bench = Bench::new();
    let mut store = bench.open();
    const CLIENT: &str = "helene@ateliers-vauquois.example";
    let client = ("Hélène Vauquois", CLIENT);
    let mut n = 0;
    let mut next = || {
        n += 1;
        n
    };
    let mut attachments = 0;
    for year in 2018..=2025i64 {
        // A question, the answer, a thank-you; then a request answered.
        let first = next();
        for (k, from_client) in [(0, true), (1, false), (2, true)] {
            let n = if k == 0 { first } else { next() };
            let files: &[&str] = if k == 0 && attachments < 6 {
                attachments += 1;
                &["devis.pdf"]
            } else {
                &[]
            };
            put(
                &mut store,
                &Mail {
                    n,
                    thread: 10_000 + year as u64 * 10,
                    date: at(year, 3, 1 + k),
                    subject: "Portail de l'atelier",
                    from: if from_client { client } else { ("Alex", ME) },
                    to: if from_client { &[ME] } else { &[CLIENT] },
                    text: format!("Point {k} sur le portail, année {year}."),
                    files,
                    ..Mail::default()
                },
            );
        }
        for (k, from_client) in [(0, false), (1, true)] {
            put(
                &mut store,
                &Mail {
                    n: next(),
                    thread: 10_000 + year as u64 * 10 + 1,
                    date: at(year, 9, 1 + k),
                    subject: "Maintenance",
                    from: if from_client { client } else { ("Alex", ME) },
                    to: if from_client { &[ME] } else { &[CLIENT] },
                    text: format!("Maintenance de {year}."),
                    ..Mail::default()
                },
            );
        }
        // Noise that year, from others.
        put(
            &mut store,
            &Mail {
                n: next(),
                date: at(year, 6, 1),
                subject: "Maintenance du serveur",
                from: ("Claire", "claire@example.com"),
                to: &[ME],
                text: "Rien à voir avec l'atelier.".to_owned(),
                files: &["planning.pdf"],
                ..Mail::default()
            },
        );
    }
    let by_year: Vec<(i32, u64)> = (2018..=2025).rev().map(|y| (y, 2)).collect();

    let whole = search(&store, "vauquois", &Audience::User);
    assert_eq!((whole.conversations, whole.messages), (16, 40));
    assert_eq!(whole.years, by_year);
    let theirs = search(&store, "from:ateliers-vauquois.example", &Audience::User);
    assert_eq!((theirs.conversations, theirs.messages), (16, 24));
    assert_eq!(theirs.years, by_year);
    let files = search(&store, "vauquois has:attachment", &Audience::User);
    assert_eq!(files.messages, 6);
    let one_year = search(&store, "vauquois after:2020 before:2021", &Audience::User);
    assert_eq!((one_year.conversations, one_year.messages), (2, 5));
    assert_eq!(one_year.years, [(2020, 2)]);
}

/// A verdict under the rules' version 2.
fn checked(reasons: u8) -> Apart {
    Apart {
        reasons,
        version: 2,
    }
}

/// Mails for the agents' view, with the verdicts the writer commits
/// under the rules' version 2: a plain one, one with a password, one never
/// checked, and a conversation set apart by one of its two messages
/// (confidential).
fn seed_apart(store: &mut Store) {
    store.set_apart_version(2).unwrap();
    let mails = [
        Mail {
            n: 1,
            subject: "Projet Kestrel",
            from: ("Claire", "claire@example.com"),
            text: "Le projet avance.".to_owned(),
            apart: checked(0),
            ..Mail::default()
        },
        Mail {
            n: 2,
            subject: "Accès Kestrel",
            from: ("Inès", "ines@example.com"),
            text: "Projet : mot de passe zanzibar42.".to_owned(),
            apart: checked(1),
            ..Mail::default()
        },
        Mail {
            n: 3,
            subject: "Nouveau",
            from: ("Paul", "paul@example.com"),
            text: "Projet pas encore vérifié, mot quetzal.".to_owned(),
            ..Mail::default()
        },
        Mail {
            n: 4,
            thread: 40,
            subject: "Budget",
            from: ("Léa", "lea@partenaire.example"),
            text: "Le budget du projet, mot pangolin.".to_owned(),
            apart: checked(0),
            ..Mail::default()
        },
        Mail {
            n: 5,
            thread: 40,
            subject: "Re: Budget",
            from: ("Léa", "lea@partenaire.example"),
            text: "Confidentiel.".to_owned(),
            apart: checked(2),
            ..Mail::default()
        },
    ];
    for mail in &mails {
        put(store, mail);
    }
}

fn agent(mask: u8, senders: &[&str]) -> Audience {
    Audience::Agent {
        read: AgentsRead::AllButSetApart,
        mask,
        senders: senders.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn counts(r: &Results) -> (u64, u64, &[(i32, u64)]) {
    (r.conversations, r.messages, &r.years)
}

#[test]
fn for_an_agent_a_word_only_set_apart_mail_holds_changes_no_count() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_apart(&mut store);
    let both = agent(0b11, &[]);
    // The user finds each word.
    for word in ["zanzibar42", "quetzal", "pangolin"] {
        assert_eq!(search(&store, word, &Audience::User).conversations, 1);
    }
    // For the agent, a word only set-apart mail holds counts as a word
    // nobody wrote: in the conversation with a password, the one never
    // checked, the one set apart by its other message.
    let nobody = search(&store, "xylophone", &both);
    assert_eq!(counts(&nobody), (0, 0, &[][..]));
    for input in [
        "zanzibar42",
        "quetzal",
        "pangolin",
        "zanzibar42 projet",
        "subject:accès",
        "to:alex quetzal",
        "-xylophone pangolin",
    ] {
        assert_eq!(
            counts(&search(&store, input, &both)),
            counts(&nobody),
            "{input}"
        );
    }
    // A word all hold: only the plain mail.
    let projet = search(&store, "projet", &both);
    assert_eq!(counts(&projet), (1, 1, &[(2020, 1)][..]));
    assert_eq!(counts(&search(&store, "-zanzibar42", &both)).0, 1);
    // `has:attachment`, `label:` and `-word` read content too.
    assert_eq!(search(&store, "-xylophone", &both).conversations, 1);

    // `from:`, dates, `is:` and `in:` find it, as a stub.
    let stub = search(&store, "from:ines", &both);
    assert_eq!(stub.conversations, 1);
    let c = &stub.page[0];
    assert!(c.set_apart);
    assert_eq!((c.subject.as_deref(), c.snippet.as_deref()), (None, None));
    assert_eq!((c.sender.as_str(), c.newest), ("Inès", LocalId(2)));
    let all = search(&store, "after:2019", &both);
    assert_eq!(all.conversations, 4);
    let apart: Vec<bool> = all.page.iter().map(|c| c.set_apart).collect();
    assert_eq!(apart.iter().filter(|a| **a).count(), 3);
    let shown = all.page.iter().find(|c| !c.set_apart).unwrap();
    assert_eq!(shown.subject.as_deref(), Some("Projet Kestrel"));
    assert_eq!(shown.snippet.as_deref(), Some("Le projet avance."));

    // Rights `all`, and the user: nothing set apart.
    let all_rights = Audience::Agent {
        read: AgentsRead::All,
        mask: 0b11,
        senders: Vec::new(),
    };
    assert_eq!(search(&store, "zanzibar42", &all_rights).conversations, 1);
    assert!(
        search(&store, "after:2019", &Audience::User)
            .page
            .iter()
            .all(|c| !c.set_apart && c.subject.is_some())
    );
    // `nothing`: nothing found.
    let closed = Audience::Agent {
        read: AgentsRead::Nothing,
        mask: 0,
        senders: Vec::new(),
    };
    assert_eq!(search(&store, "after:2019", &closed), Results::default());
}

#[test]
fn toggles_senders_and_by_hand_act_at_the_next_query() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed_apart(&mut store);
    // Confidential not counted: Léa's conversation is back; a secret is
    // not counted: Inès's too. Never checked stays apart whatever.
    assert_eq!(
        search(&store, "pangolin", &agent(0b01, &[])).conversations,
        1
    );
    assert_eq!(
        search(&store, "zanzibar42", &agent(0b10, &[])).conversations,
        1
    );
    assert_eq!(search(&store, "quetzal", &agent(0, &[])).conversations, 0);
    // A sender, by address or by domain.
    assert_eq!(search(&store, "projet", &agent(0, &[])).conversations, 3);
    let claire = agent(0, &["Claire@Example.com"]);
    assert_eq!(search(&store, "projet", &claire).conversations, 2);
    let partner = agent(0, &["@partenaire.example"]);
    assert_eq!(search(&store, "pangolin", &partner).conversations, 0);
    // Rules newer than a verdict: unsure until checked again.
    assert!(store.set_apart_version(3).unwrap());
    assert_eq!(search(&store, "projet", &agent(0, &[])).conversations, 0);
    assert!(store.set_apart_version(2).unwrap());
    assert!(!store.set_apart_version(2).unwrap());
    assert_eq!(search(&store, "projet", &agent(0, &[])).conversations, 3);
    // By hand: by Gmail's conversation id, then by a root's Message-ID.
    let claire = search(&store, "from:claire", &Audience::User).page[0].id;
    assert_eq!(store.set_apart_by_hand(claire, true).unwrap(), ByHand::Done);
    assert_eq!(search(&store, "projet", &agent(0, &[])).conversations, 2);
    assert_eq!(
        store.set_apart_by_hand(claire, false).unwrap(),
        ByHand::Done
    );
    assert_eq!(search(&store, "projet", &agent(0, &[])).conversations, 3);
    assert_eq!(store.set_apart_by_hand(claire, true).unwrap(), ByHand::Done);
    bench
        .sql()
        .execute_batch(
            "UPDATE messages SET message_id = '<root@example.com>' WHERE id = 4;
             INSERT INTO apart_by_hand (root, since) VALUES ('<root@example.com>', 1700000000);",
        )
        .unwrap();
    assert_eq!(search(&store, "projet", &agent(0, &[])).conversations, 1);
}

#[test]
fn snippets_are_written_with_each_message() {
    let bench = Bench::new();
    let mut store = bench.open();
    let long = format!("Bonjour,\n\n  {}", "mot ".repeat(100));
    put(
        &mut store,
        &Mail {
            n: 1,
            subject: "Long",
            text: long,
            ..Mail::default()
        },
    );
    let results = search(&store, "long", &Audience::User);
    let snippet = results.page[0].snippet.clone().unwrap();
    assert_eq!(snippet.chars().count(), owl_store::SNIPPET_CHARS);
    assert!(snippet.starts_with("Bonjour, mot mot"), "{snippet:?}");
    // A header-only message has none until it is whole.
    let headers = NewMessage {
        content: Content::Headers { size: 10 },
        gm_msgid: Some(GmMsgId(2)),
        gm_thrid: Some(2),
        internal_date: at(2020, 1, 2),
        subject: "Entête".to_owned(),
        ..NewMessage::default()
    };
    let id = store
        .put_headers(std::slice::from_ref(&headers), None)
        .unwrap()[0]
        .id();
    let results = search(&store, "entete", &Audience::User);
    assert_eq!(
        (
            results.page[0].snippet.as_deref(),
            results.page[0].headers_only
        ),
        (None, true)
    );
    store
        .complete(
            id,
            &NewMessage {
                content: Content::Full(b"whole now"),
                visible_text: "Le texte entier.".to_owned(),
                ..headers
            },
        )
        .unwrap();
    let results = search(&store, "entete", &Audience::User);
    assert_eq!(
        (
            results.page[0].snippet.as_deref(),
            results.page[0].headers_only
        ),
        (Some("Le texte entier."), false)
    );
}

#[test]
fn the_tray_counts_unread_conversations_in_the_inbox_as_the_user_sees_it() {
    let bench = Bench::new();
    let mut store = bench.open();
    gmail_mailboxes(&mut store);
    let inbox = &["\\Inbox"][..];
    let mails = [
        // One conversation, two unread mails in the inbox.
        Mail {
            n: 1,
            labels: inbox,
            seen: false,
            ..Mail::default()
        },
        Mail {
            n: 2,
            thread: 1,
            labels: inbox,
            seen: false,
            ..Mail::default()
        },
        // Read; unread but archived; unread but in the trash.
        Mail {
            n: 3,
            labels: inbox,
            ..Mail::default()
        },
        Mail {
            n: 4,
            seen: false,
            ..Mail::default()
        },
        Mail {
            n: 5,
            labels: inbox,
            seen: false,
            mailbox: TRASH,
            ..Mail::default()
        },
        Mail {
            n: 6,
            labels: inbox,
            seen: false,
            ..Mail::default()
        },
        // A person writes directly, in a conversation already unread; and
        // a direct mail already read.
        Mail {
            n: 7,
            thread: 1,
            labels: inbox,
            seen: false,
            direct: true,
            ..Mail::default()
        },
        Mail {
            n: 8,
            labels: inbox,
            direct: true,
            ..Mail::default()
        },
    ];
    for mail in &mails {
        put(&mut store, mail);
    }
    let reader = owl_store::Reader::open(&bench.dir, &bench.account).unwrap();
    let counts = || {
        let inbox = reader.inbox_unread().unwrap();
        (inbox.unread, inbox.important)
    };
    assert_eq!(counts(), (2, 1));

    let user = Who {
        actor: Actor::User,
        origin: Origin::Window,
    };
    let rights = Rights {
        account: "Travail",
        agents_on: true,
        agents_do: AgentsDo::Tidy,
        agents_read: &Audience::User,
    };
    let mut record = |kind, n: i64| {
        store
            .record(
                &user,
                &Gesture::on_messages(kind, vec![LocalId(n)]),
                &rights,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap();
    };
    // Gestures not sent yet count: the conversation stays while one of
    // its mails is unread.
    record(GestureKind::MarkRead, 1);
    assert_eq!(counts(), (2, 1));
    record(GestureKind::MarkRead, 2);
    assert_eq!(counts(), (2, 1));
    // The direct mail read: the conversation is no longer important, nor
    // unread.
    record(GestureKind::MarkRead, 7);
    assert_eq!(counts(), (1, 0));
    record(GestureKind::Archive, 6);
    assert_eq!(counts(), (0, 0));
    record(GestureKind::MarkUnread, 3);
    assert_eq!(counts(), (1, 0));
    // Unread again, the direct mail is important again.
    record(GestureKind::MarkUnread, 8);
    assert_eq!(counts(), (2, 1));
}
