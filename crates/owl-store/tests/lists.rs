//! The window's lists (window-reading.md, section 5): folds by source from
//! two conversations on, never an important mail, every mail of a fold;
//! the rows a page reads.

use owl_facts::{Facts, Fold};
use owl_store::{AgentsApart, Apart, ConversationId, EntryKind, List, Reader, RowRead, Store};
use owl_types::LocalId;

use crate::common::{Bench, Mail};

/// Invented mail number `n` in conversation `thread`, `minutes` after the
/// first, automated from `source` when one is given.
fn put(
    store: &mut Store,
    n: u64,
    thread: u64,
    source: Option<&str>,
    direct: bool,
    labels: &[&str],
) -> LocalId {
    let mail = Mail::new(n);
    let mut message = mail.message();
    message.gm_thrid = Some(thread);
    message.labels = labels.iter().map(|l| (*l).to_owned()).collect();
    message.flags = if n.is_multiple_of(2) {
        vec!["\\Seen".to_owned()]
    } else {
        Vec::new()
    };
    message.apart = Apart {
        reasons: 0,
        version: 1,
    };
    message.facts = Some(Facts {
        automated: source.is_some(),
        direct,
        fold: source.map(|s| Fold {
            source: s.to_owned(),
            title: format!("Title of {s}"),
        }),
        ..Facts::default()
    });
    store.put(&message).unwrap().id()
}

/// Source `a.example` in three conversations (one of two mails, one with
/// an important mail), `b.example` in one, a person in one.
fn seeded(bench: &Bench) -> Vec<LocalId> {
    let mut store = bench.open();
    store.set_apart_version(1).unwrap();
    let inbox = &["\\Inbox"][..];
    vec![
        put(&mut store, 1, 10, Some("a.example"), false, inbox),
        put(&mut store, 2, 10, Some("a.example"), false, inbox),
        put(&mut store, 3, 20, Some("a.example"), false, inbox),
        // Automated and important: never so by the facts' rules, but the
        // list must not fold it whatever says it is.
        put(&mut store, 4, 30, Some("a.example"), true, inbox),
        put(&mut store, 5, 40, Some("b.example"), false, inbox),
        put(&mut store, 6, 50, None, true, inbox),
        put(&mut store, 7, 60, None, false, &["\\Sent"]),
    ]
}

fn reader(bench: &Bench) -> Reader {
    Reader::open(&bench.dir, &bench.account).unwrap()
}

/// The conversation `id` is the newest message of.
fn thread_of(reader: &Reader, id: LocalId) -> ConversationId {
    let all = reader.list(List::AllMail, None).unwrap();
    all.entries
        .iter()
        .find_map(|e| match e.kind {
            EntryKind::Conversation { id: c, newest, .. } if newest == id => Some(c),
            _ => None,
        })
        .unwrap()
}

#[test]
fn folds_by_source_from_two_conversations_and_never_an_important_mail() {
    let bench = Bench::new();
    let ids = seeded(&bench);
    let reader = reader(&bench);
    let inbox = reader.list(List::Inbox, None).unwrap();

    // Newest first: the person's mail (6), b's lone conversation (5), the
    // important one of a (4), then a's fold at its newest mail (3).
    let kinds: Vec<EntryKind> = inbox.entries.iter().map(|e| e.kind).collect();
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    let newest = |k: &EntryKind| match k {
        EntryKind::Conversation { newest, .. } => Some(*newest),
        EntryKind::Fold(_) => None,
    };
    assert_eq!(newest(&kinds[0]), Some(ids[5]));
    assert_eq!(newest(&kinds[1]), Some(ids[4]), "one alone stays a row");
    assert_eq!(
        newest(&kinds[2]),
        Some(ids[3]),
        "an important mail is never folded"
    );
    assert_eq!(kinds[3], EntryKind::Fold(0));

    let fold = &inbox.folds[0];
    assert_eq!(fold.source, "a.example");
    assert_eq!(fold.title, "Title of a.example");
    assert_eq!(fold.subject, "Message 3");
    // Every mail, newest first: both of the first conversation's.
    let mails: Vec<LocalId> = fold.mails.iter().map(|m| m.message).collect();
    assert_eq!(mails, vec![ids[2], ids[1], ids[0]]);
    assert_eq!(fold.mails[1].conversation, fold.mails[2].conversation);
    assert_eq!(fold.date, inbox.entries[3].date);
}

#[test]
fn sent_and_all_mail_are_not_folded() {
    let bench = Bench::new();
    let ids = seeded(&bench);
    let reader = reader(&bench);
    let sent = reader.list(List::Sent, None).unwrap();
    assert_eq!(sent.entries.len(), 1);
    assert!(sent.folds.is_empty());
    let all = reader.list(List::AllMail, None).unwrap();
    assert!(all.folds.is_empty());
    // Six conversations: 1 and 2 are one.
    assert_eq!(all.entries.len(), 6);
    assert!(matches!(
        all.entries[0].kind,
        EntryKind::Conversation { newest, .. } if newest == ids[6]
    ));
}

#[test]
fn rows_say_what_a_row_shows() {
    let bench = Bench::new();
    let ids = seeded(&bench);
    let reader = reader(&bench);
    let first = thread_of(&reader, ids[1]);
    let rows: Vec<RowRead> = reader
        .rows(
            &[(first, ids[1]), (thread_of(&reader, ids[5]), ids[5])],
            None,
        )
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].messages, 2);
    // Mail 1 is unread (odd), 2 read: the conversation is unread.
    assert!(rows[0].unread);
    assert!(rows[0].automated);
    assert!(!rows[0].important);
    assert_eq!(rows[0].subject, "Message 2");
    assert_eq!(rows[0].who, "Ada Lovelace");
    assert_eq!(rows[0].to.as_deref(), Some("bob@example.org"));
    assert!(rows[1].important);
    assert!(!rows[1].unread);
    assert!(rows[1].apart.is_empty());
}

#[test]
fn what_agents_do_not_read_is_its_own_list() {
    let bench = Bench::new();
    let ids = seeded(&bench);
    {
        let mut store = bench.open();
        store.add_apart(ids[5], owl_types::apart::SECRET).unwrap();
    }
    let reader = reader(&bench);
    let secrets = AgentsApart {
        mask: owl_types::apart::SECRET,
        senders: Vec::new(),
    };
    let listed = reader.list(List::SetApart, Some(&secrets)).unwrap();
    assert_eq!(listed.entries.len(), 1);
    let EntryKind::Conversation {
        id, newest, chips, ..
    } = listed.entries[0].kind
    else {
        panic!("a fold among what is set apart");
    };
    assert_eq!(newest, ids[5]);
    assert!(chips);
    let row = &reader.rows(&[(id, newest)], Some(&secrets)).unwrap()[0];
    assert_eq!(row.apart, vec![owl_store::ApartReason::Secret]);
    // Not counted by the account: nothing is set apart.
    let none = AgentsApart::default();
    assert!(
        reader
            .list(List::SetApart, Some(&none))
            .unwrap()
            .entries
            .is_empty()
    );
    assert!(
        reader
            .list(List::SetApart, None)
            .unwrap()
            .entries
            .is_empty()
    );
    // By a sender the account names.
    let sender = AgentsApart {
        mask: 0,
        senders: vec!["@example.com".to_owned()],
    };
    assert_eq!(
        reader
            .list(List::SetApart, Some(&sender))
            .unwrap()
            .entries
            .len(),
        6
    );
}

#[test]
fn the_places_count_what_their_lists_show() {
    let bench = Bench::new();
    let ids = seeded(&bench);
    {
        let mut store = bench.open();
        store.add_apart(ids[5], owl_types::apart::SECRET).unwrap();
    }
    let reader = reader(&bench);
    let secrets = AgentsApart {
        mask: owl_types::apart::SECRET,
        senders: Vec::new(),
    };
    let places = reader.places(Some(&secrets)).unwrap();
    assert_eq!(places.inbox, reader.inbox_unread().unwrap());
    assert_eq!(
        places.all_mail,
        reader.list(List::AllMail, None).unwrap().entries.len() as u64
    );
    assert_eq!(
        places.set_apart,
        reader
            .list(List::SetApart, Some(&secrets))
            .unwrap()
            .entries
            .len() as u64
    );
    assert_eq!(places.set_apart, 1);
    // Agents read everything: nothing is set apart.
    assert_eq!(reader.places(None).unwrap().set_apart, 0);
}

/// A search's list (window-reading.md, section 7): every matching
/// conversation newest first with the messages counted, and a row's third
/// line when a word was found only in an attachment's text, which names
/// it.
#[test]
fn a_search_s_list_and_where_its_words_were_found() {
    use owl_query::{Clock, Day};
    use owl_store::{NewAttachment, NewMessage, TextStatus};

    let bench = Bench::new();
    let mut store = bench.open();
    let mut put = |date: i64, subject: &str, visible: &str, attachment: Option<&str>| {
        store
            .put(&NewMessage {
                content: owl_store::Content::Full(b"raw"),
                internal_date: date,
                subject: subject.to_owned(),
                visible_text: visible.to_owned(),
                attachments: attachment
                    .map(|name| NewAttachment {
                        part: "2".to_owned(),
                        name: Some(name.to_owned()),
                        mime_type: "application/pdf".to_owned(),
                        size: 1_000,
                    })
                    .into_iter()
                    .collect(),
                ..NewMessage::default()
            })
            .unwrap()
            .id()
    };
    let in_text = put(100, "Le diagnostic", "classe énergétique D", None);
    let in_pdf = put(
        200,
        "Votre dossier",
        "le rapport ci-joint",
        Some("rapport.pdf"),
    );
    let neither = put(300, "Autre chose", "rien à voir", Some("autre.pdf"));
    let (attachment, _) = store.attachments_of(in_pdf).unwrap().remove(0);
    store
        .set_attachment_text(
            attachment,
            TextStatus::Text,
            Some("Diagnostic de performance énergétique"),
            Apart::default(),
        )
        .unwrap();
    drop(store);

    let reader = reader(&bench);
    let clock = Clock::new(Day::new(2026, 11, 26).unwrap());
    let query = owl_query::parse("energetique", clock).unwrap();
    let searched = reader.searched(&query, None).unwrap();
    assert_eq!(searched.messages, 2);
    let entries: Vec<(LocalId, bool)> = searched
        .entries
        .iter()
        .map(|e| match e.kind {
            EntryKind::Conversation { newest, chips, .. } => (newest, chips),
            EntryKind::Fold(_) => panic!("a search does not fold"),
        })
        .collect();
    assert_eq!(entries, [(in_pdf, true), (in_text, false)]);

    let found = reader
        .found_in(&query, &[in_pdf, in_text, neither])
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            found[0].message,
            found[0].attachment,
            found[0].name.as_deref()
        ),
        (in_pdf, attachment, Some("rapport.pdf"))
    );
    // A word the mail holds itself, beside one only its PDF holds: the PDF
    // is still where that one was found; excluded words say nothing.
    let both = owl_query::parse("rapport performance", clock).unwrap();
    assert_eq!(reader.found_in(&both, &[in_pdf]).unwrap().len(), 1);
    let not = owl_query::parse("rapport -performance", clock).unwrap();
    assert!(reader.found_in(&not, &[in_pdf]).unwrap().is_empty());
}

/// Travail's world, and Spam: mail 11 (unread) and 12 (read) alone, 13
/// (unread) in the conversation of mails 1 and 2, half in Spam.
fn spam_seeded(bench: &Bench) {
    bin_seeded(bench, "[Gmail]/Spam", "\\Junk");
}

/// The same three mails in `mailbox`, the account's `special_use` one.
fn bin_seeded(bench: &Bench, mailbox: &'static str, special_use: &'static str) {
    use std::num::NonZeroU32;

    use owl_store::Listed;
    use owl_types::{Uid, UidValidity};

    seeded(bench);
    let mut store = bench.open();
    store
        .mailboxes_listed(&[Listed {
            name: mailbox,
            special_use: Some(special_use),
            synced: true,
        }])
        .unwrap();
    for (n, thread) in [(11, 110), (12, 120), (13, 10)] {
        let mail = Mail::new(n);
        let mut message = mail.message();
        message.gm_thrid = Some(thread);
        message.labels = Vec::new();
        message.flags = if n == 12 {
            vec!["\\Seen".to_owned()]
        } else {
            Vec::new()
        };
        message.locations = vec![Uid {
            mailbox: mailbox.to_owned(),
            validity: UidValidity(NonZeroU32::new(7).unwrap()),
            uid: NonZeroU32::new(n as u32).unwrap(),
        }];
        store.put(&message).unwrap();
    }
}

/// Spam's list (spam.md, sections 2 and 3): the conversations with a
/// message in `\Junk`, one half in Spam among them; its count the unread
/// ones, as the list shows them; out of All Mail and the inbox.
#[test]
fn spam_lists_what_is_in_junk_and_counts_the_unread() {
    let bench = Bench::new();
    spam_seeded(&bench);
    let reader = reader(&bench);
    let spam = reader.list(List::Spam, None).unwrap();
    assert_eq!(spam.entries.len(), 3);
    let places = reader.places(None).unwrap();
    assert!(places.junk);
    assert_eq!(places.spam, 2);
    assert_eq!(
        places.all_mail,
        reader.list(List::AllMail, None).unwrap().entries.len() as u64
    );
    let all = reader.list(List::AllMail, None).unwrap();
    assert_eq!(all.entries.len(), 6, "spam stays out of All Mail");
}

/// Opening a spam marks it read, as every opening does (spam.md, section
/// 3, decided 2026-12-08): from Spam, the conversation's mail in Spam and
/// only that, and Spam's count drops; opened from the inbox, the half in
/// Spam stays unread. "Non lu" on a conversation wholly in Spam takes it
/// back.
#[test]
fn opening_a_spam_marks_it_read_and_spam_s_count_drops() {
    use std::time::Instant;

    use owl_store::{Pace, Who};
    use owl_types::{Gesture, GestureKind};

    let bench = Bench::new();
    spam_seeded(&bench);
    let in_spam = |thread: u64| {
        let reader = reader(&bench);
        let spam = reader.list(List::Spam, None).unwrap();
        spam.entries
            .iter()
            .find_map(|e| match e.kind {
                EntryKind::Conversation { id: c, newest, .. }
                    if reader.gm_thrid(newest).unwrap() == Some(thread) =>
                {
                    Some(c)
                }
                _ => None,
            })
            .unwrap()
    };
    let (alone, half) = (in_spam(110), in_spam(10));
    let mut store = bench.open();
    store.record_opening(half, false).unwrap();
    assert_eq!(reader(&bench).places(None).unwrap().spam, 2);
    store.record_opening(alone, true).unwrap();
    assert_eq!(reader(&bench).places(None).unwrap().spam, 1);
    store.record_opening(half, true).unwrap();
    assert_eq!(reader(&bench).places(None).unwrap().spam, 0);
    let unread = store
        .record(
            &Who::user(),
            &Gesture::on(GestureKind::MarkUnread, vec![alone]),
            &crate::journal::TIDY,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    assert_eq!(unread.messages, 1);
    assert_eq!(reader(&bench).places(None).unwrap().spam, 1);
}

/// The Trash's list (triage.md, section 11): the conversations with a
/// message in `\\Trash`, one half in it among them, and the one a gesture
/// of the user's waits to move there; nothing else, no fold, and none of
/// it left in All Mail. "Remettre" takes it out again.
#[test]
fn the_trash_lists_what_is_in_it_and_nothing_else() {
    use std::time::Instant;

    use owl_store::{Pace, Who};
    use owl_types::{Gesture, GestureKind};

    let bench = Bench::new();
    bin_seeded(&bench, "[Gmail]/Trash", "\\Trash");
    let listed = |list: List| {
        let reader = reader(&bench);
        let asked: Vec<(ConversationId, LocalId)> = reader
            .list(list, None)
            .unwrap()
            .entries
            .iter()
            .map(|e| match e.kind {
                EntryKind::Conversation { id, newest, .. } => (id, newest),
                EntryKind::Fold(_) => panic!("a fold in {list:?}"),
            })
            .collect();
        reader.rows(&asked, None).unwrap()
    };
    let places = reader(&bench).places(None).unwrap();
    assert!(places.trash);
    let trash = listed(List::Trash);
    assert_eq!(trash.len(), 3);
    assert!(trash.iter().all(|r| r.trashed), "{trash:?}");
    let all = listed(List::AllMail);
    assert_eq!(all.len(), 6, "the Trash stays out of All Mail");
    assert_eq!(all.iter().filter(|r| r.trashed).count(), 1, "the half");

    // One of All Mail's goes to the Trash here: listed there at once.
    let one = all.iter().find(|r| !r.trashed).unwrap().conversation;
    let mut store = bench.open();
    let mut record = |kind| {
        store
            .record(
                &Who::user(),
                &Gesture::on(kind, vec![one]),
                &crate::journal::TIDY,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap()
    };
    assert!(record(GestureKind::Trash).messages > 0);
    let trash = listed(List::Trash);
    assert_eq!(trash.len(), 4);
    assert!(trash.iter().any(|r| r.conversation == one));
    assert_eq!(listed(List::AllMail).len(), 5);

    // "Remettre": out of the Trash's list, back in All Mail's.
    assert!(record(GestureKind::Untrash).messages > 0);
    let trash = listed(List::Trash);
    assert_eq!(trash.len(), 3);
    assert!(trash.iter().all(|r| r.conversation != one));
    assert_eq!(listed(List::AllMail).len(), 6);
}
