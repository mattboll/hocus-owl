//! Who a reply goes to (CONT-02, CONT-03, CONT-04), its subject and its
//! threading headers (CONT-32, CONT-50): writing.md, section 3.

use owl_compose::{Answer, Draft, Heading, Mailbox, Me, Original, Replied, reply};
use owl_types::ReplyWhy;
use owl_words::Lang;

use crate::common::{addresses, ana, build, fixture, header_block, me};

fn answer(raw: &[u8], answer: Answer, me: &Me) -> Draft {
    replied(raw, answer, me, ana()).draft
}

fn replied(raw: &[u8], answer: Answer, me: &Me, account: Mailbox) -> Replied {
    let original = Original {
        raw,
        internal_date: 0,
    };
    reply(&original, answer, me, account, Lang::French).unwrap()
}

/// The lines that say why, for a reply and a reply-all to a fixture.
fn why(raw: &[u8]) -> [Vec<ReplyWhy>; 2] {
    [Answer::Reply, Answer::ReplyAll].map(|a| replied(raw, a, &me(), ana()).why)
}

/// To and Cc of a reply and of a reply-all to a fixture.
fn both(name: &str) -> [(Vec<String>, Vec<String>); 2] {
    let raw = fixture(name);
    [Answer::Reply, Answer::ReplyAll].map(|a| {
        let d = answer(&raw, a, &me());
        let own = |l: &[owl_compose::Mailbox]| addresses(l).iter().map(|s| s.to_string()).collect();
        (own(&d.to), own(&d.cc))
    })
}

/// The catalogue's CONT-03 fixture, written here rather than in a file:
/// the dots rule needs gmail.com addresses, and fixture files hold
/// `.example` ones only.
const CONT_03: &str = "From: a@x.example\r\n\
    To: _me.perso+news@gmail.com, ME@work.example, b@y.example\r\n\
    Cc: _mepersO@gmail.com\r\n\
    Subject: Point\r\n\
    Date: Thu, 26 Nov 2026 08:31:00 +0100\r\n\
    Message-ID: <point-1@x.example>\r\n\
    \r\n\
    Bonjour.\r\n";

#[test]
fn cont_03_reply_all_leaves_out_every_address_of_mine() {
    let me = Me::new(["me@work.example", "_meperso@gmail.com"]);
    let d = answer(CONT_03.as_bytes(), Answer::ReplyAll, &me);
    assert_eq!(addresses(&d.to), ["a@x.example", "b@y.example"]);
    assert!(d.cc.is_empty(), "{:?}", d.cc);

    // Case and `+tag` everywhere; dots on gmail.com only.
    assert!(me.contains("_Me.Perso+x@GMAIL.com"));
    assert!(me.contains("me+anything@Work.Example"));
    assert!(!me.contains("m.e@work.example"));
    assert!(!me.contains("meperso@perso.example"));
}

#[test]
fn cont_03_the_other_accounts_address_is_left_out_too() {
    // Ana's own sent mail, Cc'd to her personal address with a tag.
    let [reply, all] = both("sent.eml");
    assert_eq!(reply, (vec!["gerard@client.example".to_owned()], vec![]));
    assert_eq!(
        all,
        (
            vec!["gerard@client.example".to_owned()],
            vec!["paul@client.example".to_owned()]
        )
    );
    // Names kept, decoded.
    let d = answer(&fixture("sent.eml"), Answer::Reply, &me());
    assert_eq!(d.to[0].name.as_deref(), Some("Gérard Lenoir"));
}

#[test]
fn cont_02_reply_all_when_bcc_d_is_a_reply() {
    let [reply, all] = both("bcc.eml");
    let author = (vec!["gerard@client.example".to_owned()], vec![]);
    assert_eq!(reply, author);
    assert_eq!(all, author);
}

#[test]
fn cont_04_reply_to_the_list_itself_goes_to_from() {
    let [reply, all] = both("list.eml");
    assert_eq!(reply, (vec!["alice@x.example".to_owned()], vec![]));
    // Through a list the user is in neither To nor Cc without being
    // Bcc'd: the list stays.
    assert_eq!(
        all,
        (
            vec!["alice@x.example".to_owned(), "dev@lists.example".to_owned()],
            vec![]
        )
    );
}

#[test]
fn cont_04_reply_to_wins_over_my_own_from() {
    let [reply, _] = both("reply-to-client.eml");
    assert_eq!(reply, (vec!["client@c.example".to_owned()], vec![]));
}

#[test]
fn cont_04_mail_reply_to_and_mail_followup_to() {
    let [reply, all] = both("followup.eml");
    assert_eq!(reply, (vec!["bob.prive@x.example".to_owned()], vec![]));
    // Mail-Followup-To replaces To and Cc, without Ana.
    assert_eq!(all, (vec!["dev@lists.example".to_owned()], vec![]));
}

#[test]
fn cont_03_the_other_accounts_address_left_out_is_said_once() {
    let me = Me::new(["me@work.example", "_meperso@gmail.com"]);
    let work = Mailbox::new(None, "me@work.example");
    let all = replied(CONT_03.as_bytes(), Answer::ReplyAll, &me, work.clone());
    // The account's own address goes silently; the personal one is said
    // once, as To first wrote it, though Cc has it too.
    assert_eq!(
        all.why,
        [ReplyWhy::Removed {
            address: "_me.perso+news@gmail.com".to_owned()
        }]
    );
    assert!(
        replied(CONT_03.as_bytes(), Answer::Reply, &me, work)
            .why
            .is_empty()
    );
    let [reply, all] = why(&fixture("sent.eml"));
    assert!(reply.is_empty(), "{reply:?}");
    assert_eq!(
        all,
        [ReplyWhy::Removed {
            address: "ana+devis@perso.example".to_owned()
        }]
    );
}

#[test]
fn cont_02_a_bcc_said_on_reply_all_only() {
    let [reply, all] = why(&fixture("bcc.eml"));
    assert!(reply.is_empty(), "{reply:?}");
    assert_eq!(
        all,
        [ReplyWhy::Bcc {
            to: "Gérard Lenoir".to_owned()
        }]
    );
}

#[test]
fn cont_04_reply_to_said_when_it_chose_another_address() {
    // Mail-Reply-To chose Bob's own other address; Mail-Followup-To then
    // decides reply-all, without Reply-To.
    let [reply, all] = why(&fixture("followup.eml"));
    assert_eq!(
        reply,
        [ReplyWhy::ReplyTo {
            name: "Bob Durand".to_owned()
        }]
    );
    assert!(all.is_empty(), "{all:?}");
    // A list's Reply-To to itself chose nothing; the user's own message
    // asking Reply-To tells him nothing new.
    for name in ["list.eml", "reply-to-client.eml"] {
        assert_eq!(why(&fixture(name)), [vec![], vec![]], "{name}");
    }
}

#[test]
fn cont_04_a_reply_to_my_own_address_is_said() {
    let raw = "From: Carl <carl@z.example>\r\n\
        To: ana@work.example\r\n\
        Reply-To: Ana Perso <ana@perso.example>\r\n\
        Subject: Pour toi\r\n\
        Date: Thu, 26 Nov 2026 08:31:00 +0100\r\n\
        Message-ID: <toi-1@z.example>\r\n\
        \r\n\
        Bonjour.\r\n";
    let [reply, _] = why(raw.as_bytes());
    assert_eq!(
        reply,
        [
            ReplyWhy::ReplyTo {
                name: "Carl".to_owned()
            },
            ReplyWhy::ToMe {
                address: "ana@perso.example".to_owned()
            }
        ]
    );
}

#[test]
fn cont_32_threading_headers_and_subject() {
    let raw = fixture("references.eml");
    let d = answer(&raw, Answer::Reply, &me());
    assert_eq!(d.subject, "Re: Compte rendu");
    let parent = "parent.compte-rendu@mail.client.example";
    let id = |i: usize| format!("{i:02}.compte-rendu.rrrrrrrrrrrr@mail.client.example");
    assert_eq!(d.in_reply_to.as_deref(), Some(parent));
    assert_eq!(d.references.first(), Some(&id(0)));
    assert_eq!(
        d.references[d.references.len() - 2..],
        [id(39), parent.to_owned()]
    );
    assert!(d.references.len() < 41, "{}", d.references.len());
    // As many of the latest as fit: no hole but the trimmed run.
    let kept: Vec<String> = (40 - (d.references.len() - 2)..40).map(id).collect();
    assert_eq!(d.references[1..d.references.len() - 1], kept[..]);

    // The quote is the parent's, under an attribution.
    let quote = d.quote.as_ref().unwrap();
    assert_eq!(quote.heading, Heading::Reply);
    assert_eq!(quote.author.address, "gerard@client.example");
    assert!(
        quote.text.contains("Le compte rendu, encore."),
        "{}",
        quote.text
    );

    // As sent: both headers, the References line within 998.
    let mut d = d;
    d.text = "Reçu.\n".to_owned();
    let built = build(&d);
    let headers = header_block(&built.bytes);
    assert!(
        headers.contains(&format!("\r\nIn-Reply-To: <{parent}>\r\n")),
        "{headers}"
    );
    let line = headers
        .split("\r\n")
        .find(|l| l.starts_with("References: "))
        .unwrap();
    assert!(line.len() <= 998, "{}", line.len());
    assert!(line.len() > 900, "{}", line.len());
    assert!(
        line.starts_with(&format!("References: <{}>", id(0))),
        "{line}"
    );
    assert!(
        line.ends_with(&format!("<{}> <{parent}>", id(39))),
        "{line}"
    );
}

#[test]
fn cont_50_subjects_lose_their_prefixes_and_keep_their_tags() {
    for (subject, re, fwd) in [
        (
            "RE : TR : Compte rendu",
            "Re: Compte rendu",
            "Fwd: Compte rendu",
        ),
        ("Devis 2024", "Re: Devis 2024", "Fwd: Devis 2024"),
        ("AW: WG: Rechnung", "Re: Rechnung", "Fwd: Rechnung"),
        ("Réf. : x", "Re: Réf. : x", "Fwd: Réf. : x"),
        ("Réf : Commande", "Re: Commande", "Fwd: Commande"),
        ("Re[3]: Point", "Re: Point", "Fwd: Point"),
        ("[dev] Re: Bug", "Re: [dev] Bug", "Fwd: [dev] Bug"),
        ("Re: [dev] Bug", "Re: [dev] Bug", "Fwd: [dev] Bug"),
        ("回复：会议", "Re: 会议", "Fwd: 会议"),
        (
            "Rendez-vous: lundi",
            "Re: Rendez-vous: lundi",
            "Fwd: Rendez-vous: lundi",
        ),
    ] {
        assert_eq!(owl_types::subject::answer("Re: ", subject), re, "{subject}");
        assert_eq!(
            owl_types::subject::answer("Fwd: ", subject),
            fwd,
            "{subject}"
        );
    }
}
