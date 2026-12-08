//! Spam (spam.md, sections 4 and 7), on the bench's Dovecot, plain or
//! through the proxy's Gmail layer: a conversation reported then undone,
//! by moves only, the user's own sent mail left where it is; "Pas un spam"
//! and its undo; no Spam where the server announces no `\Junk`; and mail
//! the user reported here, which Gmail then purged, erased from the copy,
//! spam Gmail filed by itself kept. A kill at each step: `trash::`'s.

use owl_bench::Sandbox;
use owl_store::{GestureError, Pace, RecordState, Refusal, TargetState, UndoneHow, Who};
use owl_sync::Storage;
use owl_types::{Gesture, GestureKind, LocalId};

use crate::bench::{count, found};
use crate::sending::{Kind, Lot, changing, targets, user_rights};
use crate::trash::{gmail_sorted, nothing_deleted, state_of, view};

/// A conversation of three on Gmail, one labelled, one read, one the
/// user's own (in Sent): reported, one `UID MOVE` from All Mail to Spam of
/// the two others, the sent one untouched; in Spam only, no tombstone
/// after a catch-up (SYNC-03). Undone: back in the inbox, the read one
/// read and the others unread, the label on: the server as it was.
#[tokio::test]
async fn a_conversation_reported_then_undone_on_gmail() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(80, 3);
    lot.thread(&uids);
    let phone = lot.bench.dovecot.phone();
    phone.label("INBOX", uids[0], "Travail");
    phone.flag("INBOX", uids[1], "\\Seen");
    phone.move_to("INBOX", uids[2], "Sent");
    lot.copy().await;
    let before = gmail_sorted(&lot).await;
    assert_eq!(before.len(), 3);
    let messages: Vec<LocalId> = (1..=3).map(|n| lot.local(80, n)).collect();

    let from = lot.bench.proxy.commands().len();
    let id = lot
        .record(Gesture::on(
            GestureKind::Spam,
            vec![lot.conversation(80, 1)],
        ))
        .await;
    // Shown at once.
    for m in &messages[..2] {
        let v = view(&lot, *m).await;
        assert!(v.spam && !v.inbox, "{v:?}");
    }
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].starts_with("UID MOVE ") && sent[0].ends_with(" \"[Gmail]/Spam\""),
        "{sent:?}"
    );
    let record = lot.record_of(id).await;
    assert_eq!(record.state, RecordState::Done);
    assert_eq!(targets(&record, TargetState::Done), 2);
    assert_eq!(lot.bench.dovecot.uids("Junk").len(), 2);
    assert_eq!(
        lot.bench.dovecot.uids("Sent").len(),
        1,
        "the sent one stays"
    );
    lot.catch_up().await;
    for m in &messages[..2] {
        let v = view(&lot, *m).await;
        assert!(v.spam && !v.inbox && v.pending.is_none(), "{v:?}");
    }
    assert!(!view(&lot, messages[2]).await.spam);
    let gone = "SELECT count(*) FROM messages WHERE state = 'deleted_on_server'";
    assert_eq!(count(&lot.bench.store, gone), 0, "no tombstone");

    let from = lot.bench.proxy.commands().len();
    let UndoneHow::Reversed(undo) = lot.undo().await else {
        panic!("not reversed");
    };
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert!(
        sent.iter()
            .any(|c| c.starts_with("UID MOVE ") && c.ends_with(" \"INBOX\"")),
        "{sent:?}"
    );
    assert_eq!(lot.record_of(undo).await.state, RecordState::Done);
    assert_eq!(lot.record_of(id).await.state, RecordState::Undone);
    assert_eq!(gmail_sorted(&lot).await, before, "as it was");
    assert!(lot.bench.dovecot.uids("Junk").is_empty());
    for m in &messages[..2] {
        let v = view(&lot, *m).await;
        assert!(!v.spam && v.inbox && v.pending.is_none(), "{v:?}");
    }
    assert!(!view(&lot, messages[0]).await.seen, "unread stays unread");
    nothing_deleted(&lot.bench.proxy.commands());
}

/// "Pas un spam" on Gmail: from Spam to INBOX, unread kept; undone, back
/// in Spam from All Mail.
#[tokio::test]
async fn not_spam_then_undone_on_gmail() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(81, 1);
    lot.bench.dovecot.phone().move_to("INBOX", uids[0], "Junk");
    lot.copy().await;
    let m = lot.local(81, 1);
    assert!(view(&lot, m).await.spam);

    let from = lot.bench.proxy.commands().len();
    let id = lot
        .record(Gesture::on(
            GestureKind::NotSpam,
            vec![lot.conversation(81, 1)],
        ))
        .await;
    let v = view(&lot, m).await;
    assert!(!v.spam && v.inbox && !v.seen, "{v:?}");
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].ends_with(" \"INBOX\""), "{sent:?}");
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 1);
    assert!(lot.bench.dovecot.uids("Junk").is_empty());
    let v = view(&lot, m).await;
    assert!(
        !v.spam && v.inbox && !v.seen && v.pending.is_none(),
        "{v:?}"
    );

    let UndoneHow::Reversed(undo) = lot.undo().await else {
        panic!("not reversed");
    };
    lot.sent().await;
    assert_eq!(lot.record_of(undo).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Junk").len(), 1);
    assert!(lot.bench.dovecot.uids("INBOX").is_empty());
    let v = view(&lot, m).await;
    assert!(v.spam && !v.inbox, "{v:?}");
    nothing_deleted(&lot.bench.proxy.commands());
}

/// On a plain Dovecot with `\Junk`: reported from INBOX and from Archive,
/// each moved to Junk; undone, each back where it was. "Pas un spam" on
/// one the server filed: to INBOX; undone, back in Junk.
#[tokio::test]
async fn both_gestures_and_their_undo_on_a_plain_server() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let uids = lot.seed(82, 3);
    let phone = lot.bench.dovecot.phone();
    phone.move_to("INBOX", uids[1], "Archive");
    phone.move_to("INBOX", uids[2], "Junk");
    lot.copy().await;
    let (inbox, archived, filed) = (lot.local(82, 1), lot.local(82, 2), lot.local(82, 3));

    let id = lot
        .record(Gesture::on_messages(
            GestureKind::Spam,
            vec![inbox, archived],
        ))
        .await;
    lot.sent().await;
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Junk").len(), 3);
    assert!(lot.bench.dovecot.uids("INBOX").is_empty());
    assert!(lot.bench.dovecot.uids("Archive").is_empty());
    let UndoneHow::Reversed(undo) = lot.undo().await else {
        panic!("not reversed");
    };
    lot.sent().await;
    assert_eq!(lot.record_of(undo).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 1);
    assert_eq!(lot.bench.dovecot.uids("Archive").len(), 1);
    assert_eq!(lot.bench.dovecot.uids("Junk").len(), 1);

    lot.record(Gesture::on_messages(GestureKind::NotSpam, vec![filed]))
        .await;
    lot.sent().await;
    assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 2);
    assert!(lot.bench.dovecot.uids("Junk").is_empty());
    let UndoneHow::Reversed(undo) = lot.undo().await else {
        panic!("not reversed");
    };
    lot.sent().await;
    assert_eq!(lot.record_of(undo).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Junk").len(), 1);
    assert!(view(&lot, filed).await.spam);
    nothing_deleted(&lot.bench.proxy.commands());
}

/// A server that announces no `\Junk` (a folder merely named "Junk"):
/// no Spam entry, and the gesture refused before anything is recorded.
#[tokio::test]
async fn no_spam_without_junk() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.seed(83, 1);
    lot.bench.proxy.hide_in_answers("LIST", "\\Junk");
    lot.copy().await;
    let m = lot.local(83, 1);
    let refused = lot
        .storage
        .run(move |s| {
            s.record(
                &Who::user(),
                &Gesture::on_messages(GestureKind::Spam, vec![m]),
                &user_rights(),
                &mut Pace::new(),
                std::time::Instant::now(),
            )
        })
        .await
        .unwrap();
    assert!(
        matches!(refused, Err(GestureError::Refused(Refusal::NoJunk { .. }))),
        "{refused:?}"
    );
    let junk = "SELECT count(*) FROM mailboxes WHERE special_use = '\\Junk'";
    assert_eq!(count(&lot.bench.store, junk), 0, "no Spam entry");
    assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 1);
}

/// Spam.md section 7: the user reports a mail here and Gmail purges its
/// Spam: its rows, index entry and file go. Spam Gmail filed by itself,
/// purged the same way, is kept, `deleted_on_server`, found by search.
#[tokio::test]
async fn what_the_user_reported_and_gmail_purged_is_erased() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(84, 2);
    lot.copy().await;
    let (reported, filed) = (lot.local(84, 1), lot.local(84, 2));
    lot.record(Gesture::on_messages(GestureKind::Spam, vec![reported]))
        .await;
    lot.sent().await;
    let phone = lot.bench.dovecot.phone();
    phone.move_to("INBOX", uids[1], "Junk");
    lot.catch_up().await;
    assert_eq!(lot.bench.dovecot.uids("Junk").len(), 2);
    for uid in lot.bench.dovecot.uids("Junk") {
        phone.expunge("Junk", uid);
    }
    lot.catch_up().await;
    assert_eq!(state_of(&lot, reported), None, "erased");
    assert_eq!(found(&lot.bench.store, "word1 \"message 1 of 84\""), 0);
    assert_eq!(
        state_of(&lot, filed).as_deref(),
        Some("deleted_on_server"),
        "kept"
    );
    assert_eq!(found(&lot.bench.store, "word2 \"message 2 of 84\""), 1);
    nothing_deleted(&lot.bench.proxy.commands());
}

/// Opening a spam marks it read (spam.md, section 3, decided 2026-12-08):
/// on Gmail and on a plain server, one `UID STORE +FLAGS (\Seen)` in
/// Spam, the one `STORE` sent there; "Non lu" takes it back the same way.
/// Nothing else is sent, nothing leaves Spam.
#[tokio::test]
async fn opening_a_spam_marks_it_read_in_junk() {
    for (kind, junk, n) in [
        (Kind::Gmail, "\"[Gmail]/Spam\"", 86),
        (Kind::Plain, "\"Junk\"", 87),
    ] {
        let sandbox = Sandbox::new();
        let lot = Lot::new(&sandbox, kind);
        let uids = lot.seed(n, 1);
        lot.bench.dovecot.phone().move_to("INBOX", uids[0], "Junk");
        lot.copy().await;
        let m = lot.local(n, 1);
        let conversation = lot.conversation(n, 1);
        assert!(view(&lot, m).await.spam);

        let from = lot.bench.proxy.commands().len();
        let opened = lot
            .storage
            .run(move |s| s.record_opening(conversation, true))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(opened.messages, 1);
        assert!(view(&lot, m).await.seen);
        lot.sent().await;
        let commands = lot.commands_since(from);
        assert!(
            commands
                .iter()
                .any(|c| c.line.contains(&format!("SELECT {junk}"))),
            "{commands:?}"
        );
        let sent = changing(&commands);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(
            sent[0].starts_with("UID STORE ") && sent[0].ends_with("+FLAGS (\\Seen)"),
            "{sent:?}"
        );
        let uid = lot.bench.dovecot.uids("Junk")[0];
        let flags = lot.bench.dovecot.flags("Junk", uid).unwrap();
        assert!(flags.iter().any(|f| f == "\\Seen"), "{flags:?}");

        let from = lot.bench.proxy.commands().len();
        lot.record(Gesture::on(GestureKind::MarkUnread, vec![conversation]))
            .await;
        lot.sent().await;
        let sent = changing(&lot.commands_since(from));
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].ends_with("-FLAGS (\\Seen)"), "{sent:?}");
        let flags = lot.bench.dovecot.flags("Junk", uid).unwrap();
        assert!(!flags.iter().any(|f| f == "\\Seen"), "{flags:?}");
        assert_eq!(lot.bench.dovecot.uids("Junk").len(), 1);
        nothing_deleted(&lot.bench.proxy.commands());
    }
}
