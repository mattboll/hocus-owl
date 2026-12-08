//! The Trash (triage.md sections 11, 12 and 14; ticket 6.6), on the bench's
//! Dovecot, plain or through the proxy's Gmail layer: a conversation
//! trashed then undone has its labels and its inbox back, by moves only,
//! with no `\Deleted`, `EXPUNGE` nor `CLOSE` anywhere in the proxy's record;
//! a kill at each step ends done once; "Remettre"; and section 12's
//! "Safety", case 2: mail the user trashed here and the server purged is
//! erased from the copy, every other absence kept, `deleted_on_server`,
//! found by search.

use std::collections::BTreeMap;
use std::time::Instant;

use owl_bench::{Command, Helper, Locale, Sandbox};
use owl_imap::{Owned, Wire};
use owl_store::{Pace, RecordId, RecordState, TargetState, UndoneHow, Who};
use owl_sync::{CatchUp, Sender, Sent, Storage, StoreThread, Which};
use owl_types::{Gesture, GestureKind, LocalId};

use crate::bench::{BUDGET, Bench, count, db, found, settings};
use crate::sending::{Kind, Lot, changing, credentials, server, targets, user_rights, with_store};

/// No `\Deleted`, no `EXPUNGE` of any kind, no `CLOSE`, in everything the
/// proxy received.
pub(crate) fn nothing_deleted(commands: &[Command]) {
    for c in commands {
        assert!(
            !matches!(c.verb.as_str(), "EXPUNGE" | "UID EXPUNGE" | "CLOSE"),
            "{}",
            c.line
        );
        assert!(
            !c.line.to_ascii_uppercase().contains("\\DELETED"),
            "{}",
            c.line
        );
    }
}

/// Gmail's state of the bench's messages by Gmail id, flags and labels
/// each sorted, `\Recent` left out.
pub(crate) async fn gmail_sorted(lot: &Lot<'_>) -> BTreeMap<u64, (Vec<String>, Vec<String>)> {
    lot.gmail_state()
        .await
        .into_iter()
        .map(|(id, (mut flags, mut labels))| {
            flags.retain(|f| f != "\\Recent");
            flags.sort();
            labels.sort();
            (id, (flags, labels))
        })
        .collect()
}

pub(crate) async fn view(lot: &Lot<'_>, id: LocalId) -> owl_store::View {
    lot.storage
        .run(move |s| s.view(id))
        .await
        .unwrap()
        .unwrap()
        .unwrap_or_else(|| panic!("no message {id:?}"))
}

/// A conversation of three on Gmail, one labelled, one read, one archived
/// on the phone: trashed, one `UID MOVE` from All Mail to the Trash, which
/// takes `\Inbox` away and keeps the label, as Gmail does; undone, each
/// back where it was (INBOX, All Mail), its label still on it, so not
/// stored again: the server as it was.
#[tokio::test]
async fn a_conversation_trashed_then_undone_on_gmail() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(60, 3);
    lot.thread(&uids);
    let phone = lot.bench.dovecot.phone();
    phone.label("INBOX", uids[0], "Travail");
    phone.flag("INBOX", uids[1], "\\Seen");
    phone.move_to("INBOX", uids[2], "Archive");
    lot.copy().await;
    let before = gmail_sorted(&lot).await;
    assert_eq!(before.len(), 3);
    let messages: Vec<LocalId> = (1..=3).map(|n| lot.local(60, n)).collect();

    let from = lot.bench.proxy.commands().len();
    let id = lot
        .record(Gesture::on(
            GestureKind::Trash,
            vec![lot.conversation(60, 1)],
        ))
        .await;
    // Shown at once.
    for m in &messages {
        let v = view(&lot, *m).await;
        assert!(v.trashed && !v.inbox, "{v:?}");
    }
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].starts_with("UID MOVE ") && sent[0].ends_with(" \"[Gmail]/Corbeille\""),
        "{sent:?}"
    );
    let record = lot.record_of(id).await;
    assert_eq!(record.state, RecordState::Done);
    assert_eq!(targets(&record, TargetState::Done), 3);
    // Out of All Mail, in the Trash, Gmail's label kept.
    assert!(gmail_sorted(&lot).await.is_empty());
    let trash = lot.bench.dovecot.uids("Trash");
    assert_eq!(trash.len(), 3);
    let mut labels: Vec<String> = trash
        .iter()
        .flat_map(|uid| lot.bench.dovecot.flags("Trash", *uid).unwrap())
        .filter(|f| !f.starts_with('\\'))
        .collect();
    labels.sort();
    assert_eq!(labels, ["Travail"]);
    // The store: in the Trash, no label shown.
    for m in &messages {
        let v = view(&lot, *m).await;
        assert!(v.trashed && !v.inbox && v.pending.is_none(), "{v:?}");
    }
    let labels = count(
        &lot.bench.store,
        "SELECT count(*) FROM labels WHERE label IN ('\\Inbox', 'Travail')",
    );
    assert_eq!(labels, 0);

    let from = lot.bench.proxy.commands().len();
    let UndoneHow::Reversed(undo) = lot.undo().await else {
        panic!("not reversed");
    };
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    // Two moves, no label: Gmail kept it in the Trash.
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent.iter().all(|c| c.starts_with("UID MOVE ")), "{sent:?}");
    assert!(sent.iter().any(|c| c.ends_with(" \"INBOX\"")), "{sent:?}");
    assert!(
        sent.iter()
            .any(|c| c.ends_with(" \"[Gmail]/Tous les messages\"")),
        "{sent:?}"
    );
    assert_eq!(lot.record_of(undo).await.state, RecordState::Done);
    assert_eq!(lot.record_of(id).await.state, RecordState::Undone);
    // As it was: the same Gmail ids, labels, inbox and flags.
    assert_eq!(gmail_sorted(&lot).await, before);
    assert!(lot.bench.dovecot.uids("Trash").is_empty());
    for (m, inbox) in messages.iter().zip([true, true, false]) {
        let v = view(&lot, *m).await;
        assert!(
            !v.trashed && v.inbox == inbox && v.pending.is_none(),
            "{v:?}"
        );
    }
    nothing_deleted(&lot.bench.proxy.commands());
    // A catch-up finds the store as the server is.
    lot.catch_up().await;
    for (m, inbox) in messages.iter().zip([true, true, false]) {
        let v = view(&lot, *m).await;
        assert!(!v.trashed && v.inbox == inbox, "{v:?}");
    }
    assert_eq!(
        count(
            &lot.bench.store,
            "SELECT count(*) FROM messages WHERE state = 'present'"
        ),
        3
    );
}

/// On a plain Dovecot: two in INBOX, one in Archive, one in Sent; trashed,
/// each moved from where it is to Trash; undone, each moved back there,
/// its keywords with it.
#[tokio::test]
async fn trashed_then_undone_on_a_plain_server() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let uids = lot.seed(61, 3);
    let sent_uid = lot.bench.seed(
        "Sent",
        &[(crate::bench::mail(61, 4, 600, None), crate::bench::T0)],
    )[0];
    let phone = lot.bench.dovecot.phone();
    phone.flag("INBOX", uids[0], "Travail");
    phone.move_to("INBOX", uids[2], "Archive");
    lot.copy().await;
    let before = lot.plain_state(61, &["INBOX", "Archive", "Sent", "Trash"]);
    assert_eq!(before.len(), 4);
    let messages: Vec<LocalId> = (1..=4).map(|n| lot.local(61, n)).collect();
    assert!(sent_uid > 0);

    let from = lot.bench.proxy.commands().len();
    let id = lot
        .record(Gesture::on_messages(GestureKind::Trash, messages.clone()))
        .await;
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(
        sent.iter()
            .all(|c| c.starts_with("UID MOVE ") && c.ends_with(" \"Trash\"")),
        "{sent:?}"
    );
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    let trashed = lot.plain_state(61, &["INBOX", "Archive", "Sent", "Trash"]);
    assert!(
        trashed
            .values()
            .all(|at| at.len() == 1 && at[0].0 == "Trash")
    );
    assert!(
        trashed[&1]
            .iter()
            .all(|(_, f)| f.contains(&"Travail".to_owned()))
    );
    for m in &messages {
        assert!(view(&lot, *m).await.trashed);
    }

    let from = lot.bench.proxy.commands().len();
    assert!(matches!(lot.undo().await, UndoneHow::Reversed(_)));
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 3, "{sent:?}");
    for to in ["INBOX", "Archive", "Sent"] {
        assert!(
            sent.iter().any(|c| c.ends_with(&format!(" \"{to}\""))),
            "{to}: {sent:?}"
        );
    }
    let back = lot.plain_state(61, &["INBOX", "Archive", "Sent", "Trash"]);
    let places = |state: &BTreeMap<u32, Vec<(String, Vec<String>)>>| {
        state
            .iter()
            .map(|(n, at)| (*n, at.iter().map(|(m, _)| m.clone()).collect::<Vec<_>>()))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(places(&back), places(&before));
    assert!(back[&1][0].1.contains(&"Travail".to_owned()));
    for (m, inbox) in messages.iter().zip([true, true, false, false]) {
        let v = view(&lot, *m).await;
        assert!(!v.trashed && v.inbox == inbox, "{v:?}");
    }
    nothing_deleted(&lot.bench.proxy.commands());
}

/// "Remettre" from a search in the Trash, long after: an `untrash` of its
/// own, which puts back what the user's trash found; on Gmail, its labels
/// already there, as Gmail keeps them in the Trash.
#[tokio::test]
async fn remettre_puts_back_what_the_trash_found() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(62, 1);
    lot.bench.dovecot.phone().label("INBOX", uids[0], "Projets");
    lot.copy().await;
    let before = gmail_sorted(&lot).await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    let message = lot.local(62, 1);
    lot.record(Gesture::on_messages(GestureKind::Trash, vec![message]))
        .await;
    lot.sent().await;
    // Another gesture since: Annuler would undo that one.
    let other = lot.seed(63, 1);
    lot.catch_up().await;
    let read = lot
        .record(Gesture::on_messages(
            GestureKind::MarkRead,
            vec![lot.local(63, 1)],
        ))
        .await;
    lot.sent().await;
    assert!(!other.is_empty());

    let from = lot.bench.proxy.commands().len();
    let id = lot
        .record(Gesture::on_messages(GestureKind::Untrash, vec![message]))
        .await;
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].ends_with(" \"INBOX\""), "{sent:?}");
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    let after = gmail_sorted(&lot).await;
    assert_eq!(after.get(&msgid), before.get(&msgid), "{after:?}");
    assert_eq!(lot.record_of(read).await.state, RecordState::Done);
    nothing_deleted(&lot.bench.proxy.commands());
}

/// Without a Trash on the server, no Corbeille: a record made while the
/// server listed one is refused by the sender, in words, and nothing is
/// sent. (The store refuses the gesture itself where it knows no Trash:
/// `owl-store`'s `erase::` tests.)
#[tokio::test]
async fn no_corbeille_without_a_trash() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.seed(64, 1);
    lot.copy().await;
    let id = lot
        .record(Gesture::on_messages(
            GestureKind::Trash,
            vec![lot.local(64, 1)],
        ))
        .await;
    // The server lists no Trash any more.
    lot.bench.proxy.hide_in_answers("LIST", "\\Trash");
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    assert!(changing(&lot.commands_since(from)).is_empty());
    let record = lot.record_of(id).await;
    assert_eq!(record.state, RecordState::Refused);
    assert!(
        record
            .words
            .as_deref()
            .is_some_and(|w| w.contains("has no Trash")),
        "{record:?}"
    );
    assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 1);
}

// --- SYNC-06, S30 ---

/// The bench's state as a Trash record changes it: Gmail's flags and labels
/// by Gmail id; a plain server's mailbox of each message.
async fn state(bench: &Bench<'_>, kind: Kind, seed: u32) -> BTreeMap<u64, Vec<String>> {
    if kind == Kind::Gmail {
        let mut session = crate::bench::connect(bench.proxy.addr()).await;
        session
            .examine(Locale::French.all_mail())
            .await
            .expect("All Mail");
        let fetched = session
            .uid_fetch(
                "1:*",
                &[
                    owl_imap::Item::Flags,
                    owl_imap::Item::GmLabels,
                    owl_imap::Item::GmMsgId,
                ],
                None,
            )
            .await
            .expect("All Mail read");
        let _ = session.logout().await;
        return fetched
            .into_iter()
            .map(|f| {
                let mut all: Vec<String> = f
                    .flags
                    .unwrap_or_default()
                    .into_iter()
                    .chain(f.gm_labels.unwrap_or_default())
                    .filter(|f| f != "\\Recent")
                    .collect();
                all.sort();
                (f.gm_msgid.unwrap(), all)
            })
            .collect();
    }
    let mut out: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for mailbox in ["INBOX", "Archive", "Trash", "Junk"] {
        for uid in bench.dovecot.uids(mailbox) {
            let id = bench.dovecot.message_id(mailbox, uid);
            let Some(n) = id
                .strip_prefix("<m")
                .and_then(|rest| rest.split_once(&format!(".s{seed}@")))
                .and_then(|(n, _)| n.parse::<u64>().ok())
            else {
                continue;
            };
            out.entry(n).or_default().push(mailbox.to_owned());
        }
    }
    out
}

/// The sending, in a child killed right after its `kill`th step.
fn kill_after(bench: &Bench<'_>, kill: u32) {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["sending::child", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(bench.sandbox.vars())
        .env("OWL_SEND_STORE", &bench.store)
        .env("OWL_SEND_PROXY", bench.proxy.addr().to_string())
        .env("OWL_SEND_KILL", kill.to_string())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut child = Helper::spawn("sender", command);
    let status = child.child().wait().unwrap();
    assert!(!status.success(), "step {kill}: the sender was not killed");
}

/// Everything waiting sent, as the next start does; `record` as it ends.
async fn send_all(bench: &Bench<'_>, record: RecordId) -> owl_store::Record {
    let storage = StoreThread::spawn(bench.open());
    let mut session = owl_imap::connect_gestures(
        &server(bench.proxy.addr()),
        &credentials(),
        &Wire::default(),
        &Owned::default(),
    )
    .await
    .unwrap();
    let sent = Sender::new(&storage).send(&mut session).await.unwrap();
    assert_eq!(sent, Sent::All);
    let _ = session.logout().await;
    storage
        .run(move |s| s.record_of(record))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

fn trash(
    bench: &Bench<'_>,
    runtime: &tokio::runtime::Runtime,
    gesture: GestureKind,
    messages: &[LocalId],
) -> RecordId {
    let messages = messages.to_vec();
    runtime.block_on(with_store(bench, move |s| {
        s.record(
            &Who::user(),
            &Gesture::on_messages(gesture, messages),
            &user_rights(),
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .id
    }))
}

fn undo(bench: &Bench<'_>, runtime: &tokio::runtime::Runtime) -> RecordId {
    runtime.block_on(with_store(bench, |s| {
        match s.undo(&Who::user(), &user_rights()).unwrap().how {
            UndoneHow::Reversed(id) => id,
            other => panic!("{other:?}"),
        }
    }))
}

/// Three trashed (or reported as spam: spam.md, section 4), then put
/// back, the sending killed after each step of each in turn: at the next
/// start the record ends done once, no step sent twice, the server as the
/// record wants it; nothing ever deleted.
fn kills_at_each_step(kind: Kind, gesture: GestureKind) {
    let bin = if gesture == GestureKind::Spam {
        "Junk"
    } else {
        "Trash"
    };
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let uids = lot.seed(65, 3);
    let phone = lot.bench.dovecot.phone();
    // Gmail: the trash is one move, the label kept; its undo the move
    // back. Plain: from INBOX and from Archive, and back: two moves each
    // way.
    let (trash_steps, undo_steps) = if kind == Kind::Gmail {
        lot.thread(&uids);
        phone.label("INBOX", uids[0], "Travail");
        (1, 1)
    } else {
        phone.move_to("INBOX", uids[2], "Archive");
        (2, 2)
    };
    runtime.block_on(lot.copy());
    let messages: Vec<LocalId> = (1..=3).map(|n| lot.local(65, n)).collect();
    let Lot { bench, storage, .. } = lot;
    drop(storage);
    let before = runtime.block_on(state(&bench, kind, 65));
    assert_eq!(before.len(), 3);
    let steps = |commands: &[Command]| {
        commands
            .iter()
            .filter(|c| matches!(c.verb.as_str(), "UID STORE" | "UID MOVE"))
            .count()
    };
    let trashed = |now: &BTreeMap<u64, Vec<String>>| {
        if kind == Kind::Gmail {
            now.is_empty() && bench.dovecot.uids(bin).len() == 3
        } else {
            now.len() == 3 && now.values().all(|at| at == &[bin.to_owned()])
        }
    };
    for undoing in [false, true] {
        let total = if undoing { undo_steps } else { trash_steps };
        for kill in 1..=total {
            let id = if undoing {
                let done = trash(&bench, &runtime, gesture, &messages);
                assert_eq!(
                    runtime.block_on(send_all(&bench, done)).state,
                    RecordState::Done
                );
                undo(&bench, &runtime)
            } else {
                trash(&bench, &runtime, gesture, &messages)
            };
            let killed_at = bench.proxy.commands().len();
            kill_after(&bench, kill);
            let killed = steps(&bench.proxy.commands()[killed_at..]);
            assert_eq!(killed, kill as usize, "undo {undoing}");

            let resumed = bench.proxy.commands().len();
            let record = runtime.block_on(send_all(&bench, id));
            assert_eq!(
                record.state,
                RecordState::Done,
                "kill {kill}, undo {undoing}"
            );
            assert_eq!(
                targets(&record, TargetState::Done),
                3,
                "kill {kill}, undo {undoing}"
            );
            let after = steps(&bench.proxy.commands()[resumed..]);
            assert_eq!(
                after,
                (total - kill) as usize,
                "kill {kill}, undo {undoing}: a step sent twice"
            );
            let now = runtime.block_on(state(&bench, kind, 65));
            if undoing {
                assert_eq!(now, before, "kill {kill}");
            } else {
                assert!(trashed(&now), "kill {kill}: {now:?}");
                // Back as it was, for the next.
                let back = undo(&bench, &runtime);
                assert_eq!(
                    runtime.block_on(send_all(&bench, back)).state,
                    RecordState::Done
                );
                assert_eq!(runtime.block_on(state(&bench, kind, 65)), before);
            }
        }
    }
    nothing_deleted(&bench.proxy.commands());
}

#[test]
fn a_kill_at_each_step_ends_done_once_on_gmail() {
    kills_at_each_step(Kind::Gmail, GestureKind::Trash);
}

#[test]
fn a_kill_at_each_step_ends_done_once_on_a_plain_server() {
    kills_at_each_step(Kind::Plain, GestureKind::Trash);
}

/// SYNC-06, SYNC-14 for Spam's two gestures.
#[test]
fn a_kill_at_each_step_of_a_report_ends_done_once_on_gmail() {
    kills_at_each_step(Kind::Gmail, GestureKind::Spam);
}

#[test]
fn a_kill_at_each_step_of_a_report_ends_done_once_on_a_plain_server() {
    kills_at_each_step(Kind::Plain, GestureKind::Spam);
}

// --- Section 12, "Safety", case 2 ---

/// Files in the store's blob folder.
fn blob_files(bench: &Bench<'_>) -> usize {
    std::fs::read_dir(bench.store.join("blobs"))
        .unwrap()
        .map(|d| std::fs::read_dir(d.unwrap().path()).unwrap().count())
        .sum()
}

/// Gmail's Trash, Junk and Drafts caught up, not in full.
async fn others(lot: &Lot<'_>) -> Result<owl_sync::Caught, owl_sync::CopyError> {
    let clock = lot.bench.clock();
    let catch = CatchUp::new(&*lot.storage, &clock, settings(BUDGET));
    let mut session = lot.reading().await;
    let caught = catch.run(&mut session, Which::Others, false).await;
    if caught.is_ok() {
        let _ = session.logout().await;
    }
    caught
}

pub(crate) fn state_of(lot: &Lot<'_>, id: LocalId) -> Option<String> {
    db(&lot.bench.store)
        .query_row("SELECT state FROM messages WHERE id = ?1", [id.0], |r| {
            r.get(0)
        })
        .ok()
}

/// Through the Gmail layer: the user trashes two mails here and the
/// server purges them from the Trash: their rows, index entries and files
/// go. Kept, `deleted_on_server`, found by search: one expunged by the
/// phone, one trashed by the phone, one trashed here then "Remettre" then
/// deleted elsewhere. An enumeration of the Trash cut, then a search for
/// what it found gone cut, erase nothing.
#[tokio::test]
async fn safety_case_2_only_what_the_user_trashed_and_gmail_purged_is_erased() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(70, 5);
    lot.copy().await;
    let ids: Vec<LocalId> = (1..=5).map(|n| lot.local(70, n)).collect();
    let msgids: Vec<u64> = uids
        .iter()
        .map(|u| lot.bench.dovecot.msgid("INBOX", *u))
        .collect();
    let [purged, expunged, theirs, put_back, cut] = ids[..] else {
        unreachable!()
    };
    let phone = lot.bench.dovecot.phone();
    // Trashed here: the first and the last; the fourth too, then put back.
    lot.record(Gesture::on_messages(GestureKind::Trash, vec![purged, cut]))
        .await;
    lot.sent().await;
    lot.record(Gesture::on_messages(GestureKind::Trash, vec![put_back]))
        .await;
    lot.sent().await;
    lot.record(Gesture::on_messages(GestureKind::Untrash, vec![put_back]))
        .await;
    lot.sent().await;
    // The phone expunges the second and trashes the third.
    phone.expunge("INBOX", uids[1]);
    phone.move_to("INBOX", uids[2], "Trash");
    lot.catch_up().await;
    assert_eq!(
        state_of(&lot, expunged).as_deref(),
        Some("deleted_on_server")
    );
    // Gmail purges its Trash; the fourth is deleted elsewhere.
    for uid in lot.bench.dovecot.uids("Trash") {
        phone.expunge("Trash", uid);
    }
    let fourth = lot
        .bench
        .dovecot
        .uids("INBOX")
        .into_iter()
        .find(|u| lot.bench.dovecot.msgid("INBOX", *u) == msgids[3])
        .expect("the fourth back in the inbox");
    phone.expunge("INBOX", fourth);

    // The Trash's enumeration cut before its answer: nothing changes.
    lot.bench.proxy.cut_after_answer("UID SEARCH");
    assert!(others(&lot).await.is_err());
    for id in [purged, cut, theirs] {
        assert_eq!(state_of(&lot, id).as_deref(), Some("present"), "{id:?}");
    }
    // The enumeration whole, the search for what it found gone cut: kept,
    // gone from the server.
    lot.bench.proxy.answer_no_where(
        "UID SEARCH",
        "X-GM-MSGID",
        "[UNAVAILABLE] Temporary System Problem",
        1,
    );
    assert!(others(&lot).await.is_err());
    for id in [purged, cut, theirs] {
        assert_eq!(
            state_of(&lot, id).as_deref(),
            Some("deleted_on_server"),
            "{id:?}"
        );
    }
    assert_eq!(found(&lot.bench.store, "word1 \"message 1 of 70\""), 1);
    assert_eq!(found(&lot.bench.store, "word5 \"message 5 of 70\""), 1);

    // A full catch-up: the Trash enumerated whole, each looked for in
    // every mailbox, found nowhere: the two the user trashed are erased.
    let files = blob_files(&lot.bench);
    lot.catch_up().await;
    for (id, n) in [(purged, 1), (cut, 5)] {
        assert_eq!(state_of(&lot, id), None, "{id:?}");
        assert_eq!(
            found(&lot.bench.store, &format!("word{n} \"message {n} of 70\"")),
            0
        );
        let rows = count(
            &lot.bench.store,
            &format!(
                "SELECT (SELECT count(*) FROM locations WHERE message = {0})
                      + (SELECT count(*) FROM labels WHERE message = {0})
                      + (SELECT count(*) FROM addresses WHERE message = {0})
                      + (SELECT count(*) FROM fts_messages WHERE rowid = {0})",
                id.0
            ),
        );
        assert_eq!(rows, 0, "{id:?}");
    }
    assert_eq!(blob_files(&lot.bench), files - 2);
    // Every other absence kept, gone from the server, found by search.
    for (id, n) in [(expunged, 2), (theirs, 3), (put_back, 4)] {
        assert_eq!(
            state_of(&lot, id).as_deref(),
            Some("deleted_on_server"),
            "{id:?}"
        );
        assert_eq!(
            found(&lot.bench.store, &format!("word{n} \"message {n} of 70\"")),
            1,
            "{n}"
        );
    }
    nothing_deleted(&lot.bench.proxy.commands());
}

/// On a plain Dovecot, by the Message-ID: the mail the user trashed and the
/// server purged is erased at the next full catch-up; the one the phone
/// expunged is kept.
#[tokio::test]
async fn safety_case_2_on_a_plain_server() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let uids = lot.seed(71, 2);
    lot.copy().await;
    let (trashed, expunged) = (lot.local(71, 1), lot.local(71, 2));
    lot.record(Gesture::on_messages(GestureKind::Trash, vec![trashed]))
        .await;
    lot.sent().await;
    let phone = lot.bench.dovecot.phone();
    phone.expunge("INBOX", uids[1]);
    for uid in lot.bench.dovecot.uids("Trash") {
        phone.expunge("Trash", uid);
    }
    lot.catch_up().await;
    assert_eq!(state_of(&lot, trashed), None);
    assert_eq!(found(&lot.bench.store, "word1 \"message 1 of 71\""), 0);
    assert_eq!(
        state_of(&lot, expunged).as_deref(),
        Some("deleted_on_server")
    );
    assert_eq!(found(&lot.bench.store, "word2 \"message 2 of 71\""), 1);
    nothing_deleted(&lot.bench.proxy.commands());
}
