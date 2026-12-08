//! Gestures on the Gmail test account (triage.md section 14, ticket 6.13),
//! run on purpose only, as the rest of `gmail::`: each gesture sent by the
//! sender, then read back from a second connection; a whole conversation;
//! Non lu's mark on the newest message (its look in Gmail's web page is the
//! maintainer's, docs/acceptance/sprint-6.md); Plus tard and its return two
//! minutes later, then its past, empty day's label removed; the mark; the
//! Trash and back; `UNCHANGEDSINCE` and `[MODIFIED]`; the phone archiving
//! while we mark read; and the runner sending on its watch connection.
//! Each ends with the wire's counts free of `EXPUNGE` and `CLOSE`, nothing
//! refused.
//!
//! Gestures touch only the mails each test appends through "the phone";
//! the copy before them is of the headers (a small budget), enough for the
//! store to know the account. Nothing here prints the address or a token.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{Sandbox, TEST_LABEL};
use owl_imap::{Delta, Flag, GestureSession, Item, Owned, ReadSession, Role, Wire};
use owl_store::{Pace, RecordId, RecordState, UndoneHow, Who};
use owl_sync::{
    CatchUp, Copy, Outbox, Outcome, RunSettings, Runner, Schedule, Sender, Sent, State, Storage,
    StoreThread, SystemClock, Which,
};
use owl_types::{ConversationId, Gesture, GestureKind, IMPORTANT_LABELS, LATER_LABELS, LocalId};
use tokio::sync::{mpsc, watch};

use super::{PATIENCE, address, open, open_store, opener, phone, start, wire_of};
use crate::bench::{count, db, eventually, settings};
use crate::sending::user_rights;

/// The copy's budget before the gestures: the account's headers and a few
/// bodies (as `a_session_outlives_its_token` found), then the budget is
/// spent; new mail still comes, by its headers at least.
pub(super) const HEADERS_BUDGET: u64 = 10_000_000;
const MARK: &str = IMPORTANT_LABELS[0];

/// What hocus-owl owns on the French test account: Plus tard's roots and
/// the mark's label, as the background process names them at first use.
pub(super) fn owned() -> Owned {
    Owned {
        later: LATER_LABELS.iter().map(|r| (*r).to_owned()).collect(),
        important: Some(MARK.to_owned()),
        ..Owned::default()
    }
}

/// A message as a second connection reads it: where it is, its flags and
/// labels, sorted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OnGmail {
    pub(super) trash: bool,
    /// In Spam (`\Junk`).
    pub(super) spam: bool,
    flags: Vec<String>,
    labels: Vec<String>,
}

impl OnGmail {
    pub(super) fn seen(&self) -> bool {
        self.flags.iter().any(|f| f == "\\Seen")
    }

    pub(super) fn labelled(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
    }

    pub(super) fn inbox(&self) -> bool {
        self.labelled("\\Inbox")
    }
}

/// A Message-ID as the store keeps it: without its angle brackets.
pub(super) fn bare(id: &str) -> &str {
    id.trim_start_matches('<').trim_end_matches('>')
}

/// A conversation of `n` mails of our own, each replying to the one before:
/// the mails, oldest first, with their Message-IDs, and their subject.
pub(super) fn conversation_mails(what: &str, n: usize) -> (Vec<Vec<u8>>, Vec<String>, String) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let subject = format!("hocus-owl test {what} {nanos}");
    let ids: Vec<String> = (1..=n)
        .map(|i| format!("<hocus-owl-{nanos}-{i}@example.com>"))
        .collect();
    let now = chrono::Utc::now();
    let mails = (0..n)
        .map(|i| {
            let date = (now - chrono::Duration::minutes((n - i) as i64)).to_rfc2822();
            let (re, threading) = if i == 0 {
                ("", String::new())
            } else {
                (
                    "Re: ",
                    format!(
                        "In-Reply-To: {}\r\nReferences: {}\r\n",
                        ids[i - 1],
                        ids[..i].join(" ")
                    ),
                )
            };
            format!(
                "From: Hocus Owl test <test@example.com>\r\nTo: Hocus Owl test \
                 <test@example.com>\r\nSubject: {re}{subject}\r\nDate: {date}\r\n\
                 Message-ID: {}\r\n{threading}Content-Type: text/plain; charset=utf-8\r\n\r\n\
                 A mail of hocus-owl's Gmail tests (triage.md section 14), {} of {n}.\r\n",
                ids[i],
                i + 1
            )
            .into_bytes()
        })
        .collect();
    (mails, ids, subject)
}

/// The test account, its headers copied into a store of the test's sandbox,
/// with one wire counting every session the product opens.
pub(super) struct Account {
    pub(super) address: String,
    pub(super) wire: Wire,
    pub(super) store: PathBuf,
    pub(super) storage: Arc<StoreThread>,
    pub(super) all_mail: String,
    /// The sandbox the store is in, when this value made it.
    _sandbox: Option<Sandbox>,
}

impl Account {
    pub(super) async fn copied() -> Account {
        let address = address();
        let sandbox = Sandbox::new();
        let store = sandbox.root().join("store");
        let wire = Wire::default();
        let mut session = open(&mut opener(&address, &wire)).await;
        let all_mail = wire_of(&mut session, Role::All).await;
        start(&store);
        let storage = Arc::new(StoreThread::spawn(open_store(&store)));
        let started = Instant::now();
        let copy = Copy::new(&*storage, &SystemClock, settings(HEADERS_BUDGET));
        let outcome = copy.run(&mut session).await.expect("the copy runs");
        assert!(
            matches!(outcome, Outcome::Done | Outcome::Limited { .. }),
            "{outcome:?}"
        );
        let _ = session.logout().await;
        storage
            .run(owl_sync::threads::thread_new)
            .await
            .unwrap()
            .unwrap();
        println!(
            "the test account's headers copied in {:?}: {} messages",
            started.elapsed(),
            count(&store, "SELECT count(*) FROM messages")
        );
        Account {
            address,
            wire,
            store,
            storage,
            all_mail,
            _sandbox: Some(sandbox),
        }
    }

    /// The phone appends `mails`, oldest first, a second and more apart:
    /// Gmail's INTERNALDATE counts seconds, and Non lu's newest message is
    /// the newest received.
    pub(super) async fn append(&self, mails: &[Vec<u8>]) {
        let mut phone = phone(&self.address, &self.all_mail).await;
        for (i, mail) in mails.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(1_500)).await;
            }
            phone.append(mail).await;
        }
        phone.logout().await;
    }

    /// Every mailbox caught up, every flag and label read again, then
    /// conversations.
    pub(super) async fn catch_up(&self) {
        let mut session = self.reading().await;
        let catch = CatchUp::new(&*self.storage, &SystemClock, settings(HEADERS_BUDGET));
        catch
            .run(&mut session, Which::All, true)
            .await
            .expect("caught up");
        let _ = session.logout().await;
        self.storage
            .run(owl_sync::threads::thread_new)
            .await
            .unwrap()
            .unwrap();
    }

    /// A read-only session, the test account's label checked.
    pub(super) async fn reading(&self) -> ReadSession {
        open(&mut opener(&self.address, &self.wire)).await
    }

    /// The sender's session, its guard's rules from [`owned`], the test
    /// account's label checked first.
    pub(super) async fn gestures(&self) -> GestureSession {
        let opened = opener(&self.address, &self.wire)
            .open_gestures(&owned())
            .await
            .unwrap_or_else(|stopped| panic!("not signed in: {stopped:?}"));
        let mut session = opened.session;
        super::gate(session.read()).await;
        session
    }

    pub(super) async fn record(&self, gesture: Gesture) -> RecordId {
        self.storage
            .run(move |s| {
                s.record(
                    &Who::user(),
                    &gesture,
                    &user_rights(),
                    &mut Pace::new(),
                    Instant::now(),
                )
            })
            .await
            .unwrap()
            .unwrap_or_else(|e| panic!("recorded: {e}"))
            .id
    }

    /// The window opened `conversation` (from Spam: `spam`).
    pub(super) async fn opened(&self, conversation: ConversationId, spam: bool) -> RecordId {
        self.storage
            .run(move |s| s.record_opening(conversation, spam))
            .await
            .unwrap()
            .unwrap_or_else(|e| panic!("recorded: {e}"))
            .id
    }

    pub(super) async fn undo(&self) -> UndoneHow {
        self.storage
            .run(|s| s.undo(&Who::user(), &user_rights()))
            .await
            .unwrap()
            .unwrap_or_else(|e| panic!("undone: {e}"))
            .how
    }

    /// A notification's Annuler: `record` undone, whatever came after it.
    pub(super) async fn undo_record(&self, record: RecordId) -> UndoneHow {
        self.storage
            .run(move |s| s.undo_record(&Who::user(), &user_rights(), record))
            .await
            .unwrap()
            .unwrap_or_else(|e| panic!("undone: {e}"))
            .how
    }

    /// What waits sent over a new gesture session; with `today`, the past
    /// days' Plus tard labels tidied once nothing waits.
    pub(super) async fn send(&self, today: Option<String>) {
        let mut session = self.gestures().await;
        let sent = Sender::new(&*self.storage)
            .tidying(today)
            .send(&mut session)
            .await
            .expect("sent");
        assert_eq!(sent, Sent::All);
        let _ = session.logout().await;
    }

    pub(super) async fn state_of(&self, id: RecordId) -> RecordState {
        self.storage
            .run(move |s| s.record_of(id))
            .await
            .unwrap()
            .unwrap()
            .expect("the record")
            .state
    }

    /// Records `gesture`, sends it, and checks it done.
    pub(super) async fn gesture(&self, gesture: Gesture) {
        let kind = gesture.kind;
        let id = self.record(gesture).await;
        self.send(None).await;
        assert_eq!(self.state_of(id).await, RecordState::Done, "{kind:?}");
    }

    /// The store's conversation of the message `message_id`.
    pub(super) fn conversation(&self, message_id: &str) -> ConversationId {
        let key: i64 = db(&self.store)
            .query_row(
                "SELECT coalesce(thread, -id) FROM messages WHERE message_id = ?1",
                [bare(message_id)],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("{message_id} is not stored: {e}"));
        ConversationId::from_key(key)
    }

    /// The Gmail ids the store knows for `message_ids`, in their order.
    pub(super) fn msgids(&self, message_ids: &[String]) -> Vec<u64> {
        let db = db(&self.store);
        message_ids
            .iter()
            .map(|id| {
                db.query_row(
                    "SELECT gm_msgid FROM messages WHERE message_id = ?1",
                    [bare(id)],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap_or_else(|e| panic!("{id} is not stored: {e}")) as u64
            })
            .collect()
    }

    /// The store's ids of `message_ids`, in their order: what a
    /// notification's buttons name (daily-use.md, section 1.4).
    pub(super) fn local_ids(&self, message_ids: &[String]) -> Vec<LocalId> {
        let db = db(&self.store);
        message_ids
            .iter()
            .map(|id| {
                LocalId(
                    db.query_row(
                        "SELECT id FROM messages WHERE message_id = ?1",
                        [bare(id)],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap_or_else(|e| panic!("{id} is not stored: {e}")),
                )
            })
            .collect()
    }

    /// `msgids` as a second connection reads them: in All Mail, else in
    /// the Trash, else in Spam; each must be in one of them.
    pub(super) async fn read_back(&self, msgids: &[u64]) -> Vec<OnGmail> {
        let mut session = self.reading().await;
        let mut found: BTreeMap<u64, OnGmail> = BTreeMap::new();
        for role in [Role::All, Role::Trash, Role::Junk] {
            let wire = wire_of(&mut session, role).await;
            session.examine(&wire).await.expect("EXAMINE");
            let missing: Vec<u64> = msgids
                .iter()
                .copied()
                .filter(|m| !found.contains_key(m))
                .collect();
            for msgid in missing {
                let uids = session
                    .uid_search(&format!("X-GM-MSGID {msgid}"))
                    .await
                    .expect("SEARCH");
                let Some(uid) = uids.first() else { continue };
                let fetched = session
                    .uid_fetch(&uid.to_string(), &[Item::Flags, Item::GmLabels], None)
                    .await
                    .expect("FETCH");
                let f = fetched.into_iter().next().expect("the message");
                let mut flags = f.flags.unwrap_or_default();
                flags.sort();
                let mut labels = f.gm_labels.unwrap_or_default();
                labels.sort();
                found.insert(
                    msgid,
                    OnGmail {
                        trash: role == Role::Trash,
                        spam: role == Role::Junk,
                        flags,
                        labels,
                    },
                );
            }
        }
        session.unselect().await.expect("UNSELECT");
        let _ = session.logout().await;
        msgids
            .iter()
            .map(|m| {
                found.remove(m).unwrap_or_else(|| {
                    panic!("message {m} is in neither All Mail, the Trash nor Spam")
                })
            })
            .collect()
    }

    /// Whether the server lists a mailbox (a label) named `name`.
    pub(super) async fn lists(&self, name: &str) -> bool {
        let mut session = self.reading().await;
        let listed = session
            .list()
            .await
            .expect("LIST")
            .iter()
            .any(|m| m.name == name);
        let _ = session.logout().await;
        listed
    }

    /// What `status --wire` says of the product's sessions: no `EXPUNGE`
    /// in any form, no `CLOSE`, nothing the guard refused.
    pub(super) fn assert_wire_clean(&self) {
        let counts = self.wire.counts();
        println!("the wire: sent {:?}", counts.sent);
        assert!(
            counts
                .sent
                .keys()
                .all(|verb| !verb.contains("EXPUNGE") && verb != "CLOSE"),
            "{:?}",
            counts.sent
        );
        assert!(counts.refused.is_empty(), "{:?}", counts.refused);
    }
}

/// Each gesture on a conversation of three, each read back from a second
/// connection: Lu, Non lu (the newest message unread, the others read),
/// Lire et ranger (all three out of the inbox) and its undo (with
/// `UNCHANGEDSINCE`), Remettre dans la boîte, a label added and removed,
/// the mark and Pas important.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn each_gesture_on_a_whole_conversation_read_back() {
    let account = Account::copied().await;
    let (mails, ids, _) = conversation_mails("gestures", 3);
    account.append(&mails).await;
    account.catch_up().await;
    let conversation = account.conversation(&ids[0]);
    for id in &ids[1..] {
        assert_eq!(
            account.conversation(id),
            conversation,
            "Gmail made one conversation of the three"
        );
    }
    let msgids = account.msgids(&ids);
    let on = |kind| Gesture::on(kind, vec![conversation]);
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.inbox() && !m.seen()), "{back:?}");

    // Lu.
    account.gesture(on(GestureKind::MarkRead)).await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.inbox() && m.seen()), "{back:?}");

    // Non lu: the newest message, the last appended, unread.
    account.gesture(on(GestureKind::MarkUnread)).await;
    let back = account.read_back(&msgids).await;
    assert!(!back[2].seen(), "{back:?}");
    assert!(back[0].seen() && back[1].seen(), "{back:?}");

    // Lire et ranger: all three read and out of the inbox.
    account.gesture(on(GestureKind::Archive)).await;
    let back = account.read_back(&msgids).await;
    assert!(
        back.iter().all(|m| !m.inbox() && m.seen() && !m.trash),
        "{back:?}"
    );

    // Its undo, `UNCHANGEDSINCE` on each delta: back in the inbox, the
    // newest unread again.
    let UndoneHow::Reversed(undo) = account.undo().await else {
        panic!("the archive was sent: its undo is a record");
    };
    account.send(None).await;
    assert_eq!(account.state_of(undo).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(OnGmail::inbox), "{back:?}");
    assert!(!back[2].seen() && back[0].seen(), "{back:?}");

    // Lire et ranger again, then Remettre dans la boîte.
    account.gesture(on(GestureKind::Archive)).await;
    account.gesture(on(GestureKind::MoveToInbox)).await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(OnGmail::inbox), "{back:?}");

    // A label, added then removed: the test account's own.
    account
        .gesture(on(GestureKind::AddLabel).with_label(TEST_LABEL))
        .await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.labelled(TEST_LABEL)), "{back:?}");
    account
        .gesture(on(GestureKind::RemoveLabel).with_label(TEST_LABEL))
        .await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| !m.labelled(TEST_LABEL)), "{back:?}");

    // The mark, under its French name, then Pas important.
    account
        .gesture(on(GestureKind::MarkImportant).with_label(MARK))
        .await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.labelled(MARK)), "{back:?}");
    assert!(account.lists(MARK).await, "the mark's label on Gmail");
    account
        .gesture(on(GestureKind::UnmarkImportant).with_label(MARK))
        .await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| !m.labelled(MARK)), "{back:?}");

    // Left as it came, but read: archived.
    account.gesture(on(GestureKind::Archive)).await;
    account.assert_wire_clean();
}

/// Plus tard two minutes ahead: the day's label first, then out of the
/// inbox; two minutes later the Plus tard clock's return: back in the
/// inbox, the newest unread, the label off; then, the next day for the
/// sender, the day's label, empty and hocus-owl's, removed from Gmail.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn later_comes_back_in_two_minutes_then_its_label_goes() {
    let account = Account::copied().await;
    let (mails, ids, _) = conversation_mails("plus tard", 2);
    account.append(&mails).await;
    account.catch_up().await;
    let conversation = account.conversation(&ids[0]);
    let msgids = account.msgids(&ids);
    account
        .gesture(Gesture::on(GestureKind::MarkRead, vec![conversation]))
        .await;

    let now = chrono::Utc::now().timestamp();
    let until = now + 120;
    let day_of = |at: i64| {
        chrono::DateTime::from_timestamp(at, 0)
            .unwrap()
            .format("%Y-%m-%d")
            .to_string()
    };
    let day = day_of(until);
    let label = format!("{}/{day}", LATER_LABELS[0]);
    assert!(
        !account.lists(&label).await,
        "{label} is on Gmail already: a run cut short left it; remove it by hand"
    );
    account
        .gesture(
            Gesture::on(GestureKind::Later, vec![conversation])
                .until(until)
                .with_label(&label),
        )
        .await;
    let back = account.read_back(&msgids).await;
    assert!(
        back.iter().all(|m| m.labelled(&label) && !m.inbox()),
        "{back:?}"
    );
    assert!(account.lists(&label).await, "the day's label made by Gmail");

    // The clock looks every minute: before the time, nothing.
    let nine = |day: &str| {
        let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
        Some(date.and_hms_opt(9, 0, 0)?.and_utc().timestamp())
    };
    let tick = |at: i64, last: i64| {
        account
            .storage
            .run(move |s| s.later_tick(at, None, Some(last), &nine))
    };
    let early = tick(chrono::Utc::now().timestamp(), now)
        .await
        .unwrap()
        .unwrap();
    assert!(early.returned.is_empty());
    let wait = until + 2 - chrono::Utc::now().timestamp();
    tokio::time::sleep(Duration::from_secs(wait.max(0) as u64)).await;
    let due = tick(chrono::Utc::now().timestamp(), until - 30)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((due.returned.len(), due.late), (1, 0));
    account.send(None).await;
    assert_eq!(account.state_of(due.returned[0]).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(
        back.iter().all(|m| m.inbox() && !m.labelled(&label)),
        "{back:?}"
    );
    assert!(
        !back[1].seen() && back[0].seen(),
        "the newest unread: {back:?}"
    );

    // The next day, for the sender: the past, empty label hocus-owl
    // created is removed, after `STATUS` said 0.
    let deletes = || self::sent(&account.wire, "DELETE");
    assert_eq!(deletes(), 0);
    account.send(Some(day_of(until + 24 * 3600))).await;
    assert_eq!(deletes(), 1);
    assert!(!account.lists(&label).await, "{label} still on Gmail");

    account
        .gesture(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    account.assert_wire_clean();
}

/// How many command lines of `verb` the product wrote.
pub(super) fn sent(wire: &Wire, verb: &str) -> u64 {
    wire.counts().sent.get(verb).copied().unwrap_or(0)
}

/// Corbeille, then its undo: the conversation in the Trash, out of All
/// Mail and the inbox; then back in the inbox with the label the phone had
/// set, and its Gmail ids kept.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn the_trash_and_back() {
    let account = Account::copied().await;
    let (mails, ids, _) = conversation_mails("corbeille", 2);
    account.append(&mails).await;
    let mut phone = phone(&account.address, &account.all_mail).await;
    phone.label(&ids[0]).await;
    phone.logout().await;
    account.catch_up().await;
    let conversation = account.conversation(&ids[0]);
    let msgids = account.msgids(&ids);
    let before = account.read_back(&msgids).await;
    assert!(before[0].labelled(TEST_LABEL) && before.iter().all(OnGmail::inbox));

    account
        .gesture(Gesture::on(GestureKind::Trash, vec![conversation]))
        .await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.trash), "{back:?}");
    assert!(back.iter().all(|m| !m.inbox()), "{back:?}");
    // What Gmail keeps of the labels in the Trash (all but `\Inbox`, spike
    // 6; the bench's layer too): said; the undo puts back what the record
    // kept and Gmail lacks.
    println!(
        "labels in the Trash: {:?}",
        back.iter().map(|m| &m.labels).collect::<Vec<_>>()
    );
    assert_eq!(sent(&account.wire, "UID MOVE"), 1);

    let UndoneHow::Reversed(undo) = account.undo().await else {
        panic!("the trash was sent: its undo is a record");
    };
    account.send(None).await;
    assert_eq!(account.state_of(undo).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| !m.trash && m.inbox()), "{back:?}");
    assert!(back[0].labelled(TEST_LABEL), "the label back: {back:?}");
    assert_eq!(
        back.iter().map(|m| (&m.flags, m.trash)).collect::<Vec<_>>(),
        before
            .iter()
            .map(|m| (&m.flags, m.trash))
            .collect::<Vec<_>>(),
    );
    // Gmail keeps a message's id through the Trash; the store has it.
    assert_eq!(account.msgids(&ids), msgids);

    account
        .gesture(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    account.assert_wire_clean();
}

/// Spam (spam.md, section 9): "Signaler comme spam" moves the conversation
/// out of All Mail and the inbox into Spam (the labels Gmail keeps there
/// said); opened from Spam, it is marked read there; undone, back in the
/// inbox with the phone's label; "Pas un spam" and its undo; Gmail's ids
/// the same all along, read back from a second connection.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn spam_and_back() {
    let account = Account::copied().await;
    let (mails, ids, _) = conversation_mails("spam", 2);
    account.append(&mails).await;
    let mut phone = phone(&account.address, &account.all_mail).await;
    phone.label(&ids[0]).await;
    phone.logout().await;
    account.catch_up().await;
    let conversation = account.conversation(&ids[0]);
    let msgids = account.msgids(&ids);
    let before = account.read_back(&msgids).await;
    assert!(before[0].labelled(TEST_LABEL) && before.iter().all(OnGmail::inbox));
    assert!(before.iter().all(|m| !m.seen()), "{before:?}");

    account
        .gesture(Gesture::on(GestureKind::Spam, vec![conversation]))
        .await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.spam && !m.inbox()), "{back:?}");
    println!(
        "labels in Spam: {:?}",
        back.iter().map(|m| &m.labels).collect::<Vec<_>>()
    );
    assert_eq!(sent(&account.wire, "UID MOVE"), 1);
    assert_eq!(account.msgids(&ids), msgids, "X-GM-MSGID in Spam");

    // Opened from Spam: read there, still in Spam.
    let opened = account.opened(conversation, true).await;
    account.send(None).await;
    assert_eq!(account.state_of(opened).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.spam && m.seen()), "{back:?}");

    let UndoneHow::Reversed(undo) = account.undo().await else {
        panic!("the report was sent: its undo is a record");
    };
    account.send(None).await;
    assert_eq!(account.state_of(undo).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| !m.spam && m.inbox()), "{back:?}");
    assert!(back[0].labelled(TEST_LABEL), "the label back: {back:?}");
    assert_eq!(account.msgids(&ids), msgids, "X-GM-MSGID back from Spam");

    // Pas un spam, on mail in Spam: to the inbox; undone, back in Spam.
    account
        .gesture(Gesture::on(GestureKind::Spam, vec![conversation]))
        .await;
    account
        .gesture(Gesture::on(GestureKind::NotSpam, vec![conversation]))
        .await;
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| !m.spam && m.inbox()), "{back:?}");
    let UndoneHow::Reversed(undo) = account.undo().await else {
        panic!("not spam was sent: its undo is a record");
    };
    account.send(None).await;
    assert_eq!(account.state_of(undo).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.spam), "{back:?}");
    account
        .gesture(Gesture::on(GestureKind::NotSpam, vec![conversation]))
        .await;
    assert_eq!(account.msgids(&ids), msgids);
    account
        .gesture(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    account.assert_wire_clean();
}

/// `UNCHANGEDSINCE` on Gmail, through the gesture session itself: with the
/// message's MODSEQ, the change made; with an older one, nothing changes
/// and `[MODIFIED]` names it (by its sequence number, on Gmail).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn unchangedsince_is_honoured() {
    let address = address();
    let wire = Wire::default();
    let mut session = open(&mut opener(&address, &wire)).await;
    let all_mail = wire_of(&mut session, Role::All).await;
    let _ = session.logout().await;
    let (mails, ids, _) = conversation_mails("unchangedsince", 1);
    let mut phone = phone(&address, &all_mail).await;
    phone.append(&mails[0]).await;
    phone.logout().await;

    let opened = opener(&address, &wire)
        .open_gestures(&owned())
        .await
        .unwrap_or_else(|stopped| panic!("not signed in: {stopped:?}"));
    let mut session = opened.session;
    super::gate(session.read()).await;
    session.select(&all_mail).await.expect("SELECT");
    let uids = session
        .read()
        .uid_search(&format!("HEADER Message-ID \"{}\"", ids[0]))
        .await
        .expect("SEARCH");
    let uid = *uids.first().expect("the appended mail in All Mail");
    let (first, flags) = modseq_of(&mut session, uid).await;
    assert!(!flags.iter().any(|f| f == "\\Seen"), "{flags:?}");

    let stored = session
        .uid_store(&[uid], &Delta::AddFlags(vec![Flag::Seen]), Some(first))
        .await
        .expect("UID STORE");
    assert!(stored.modified.is_empty(), "{stored:?}");
    let (second, flags) = modseq_of(&mut session, uid).await;
    assert!(second > first, "{first} then {second}");
    assert!(flags.iter().any(|f| f == "\\Seen"), "{flags:?}");

    // Changed since `first`: left alone, and said in `[MODIFIED]`; Gmail's
    // own words to the same command, from a raw connection, printed.
    let stored = session
        .uid_store(&[uid], &Delta::RemoveFlags(vec![Flag::Seen]), Some(first))
        .await
        .expect("UID STORE");
    // Gmail's `[MODIFIED]` names the sequence number: read as the UID.
    assert_eq!(stored.modified, [uid], "{stored:?}");
    let (_, flags) = modseq_of(&mut session, uid).await;
    assert!(flags.iter().any(|f| f == "\\Seen"), "{flags:?}");
    session.unselect().await.expect("UNSELECT");
    session.logout().await.expect("LOGOUT");

    let (token, _) = super::token(&address).await;
    let mut raw = owl_bench::RawGmail::connect().await;
    let (_, done) = raw
        .command(&format!(
            "AUTHENTICATE XOAUTH2 {}",
            owl_bench::RawGmail::xoauth2(&address, token.expose())
        ))
        .await;
    assert!(done.starts_with("OK"), "the raw connection was refused");
    let (_, done) = raw.command(&format!("SELECT \"{all_mail}\"")).await;
    assert!(done.starts_with("OK"), "SELECT: {done}");
    let (untagged, done) = raw
        .command(&format!(
            "UID STORE {uid} (UNCHANGEDSINCE {first}) -FLAGS (\\Seen)"
        ))
        .await;
    println!("Gmail's answer to a stale UNCHANGEDSINCE: {untagged:?} then {done:?}");
    let _ = raw.command("UNSELECT").await;
    let _ = raw.command("LOGOUT").await;
    let mut session = open(&mut opener(&address, &wire)).await;
    session.examine(&all_mail).await.expect("EXAMINE");
    let after = session
        .uid_fetch(&uid.to_string(), &[Item::Flags], None)
        .await
        .expect("FETCH");
    let _ = session.logout().await;
    let flags = after[0].flags.clone().unwrap_or_default();
    assert!(flags.iter().any(|f| f == "\\Seen"), "{flags:?}");

    let counts = wire.counts();
    println!("the wire: sent {:?}", counts.sent);
    assert_eq!(counts.sent.get("UID STORE"), Some(&2));
    assert!(
        counts
            .sent
            .keys()
            .all(|verb| !verb.contains("EXPUNGE") && verb != "CLOSE")
    );
    assert!(counts.refused.is_empty(), "{:?}", counts.refused);
}

/// The selected message `uid`'s MODSEQ and flags.
async fn modseq_of(session: &mut GestureSession, uid: u32) -> (u64, Vec<String>) {
    let f = session
        .read()
        .uid_fetch(&uid.to_string(), &[Item::ModSeq, Item::Flags], None)
        .await
        .expect("FETCH");
    let f = f.into_iter().next().expect("the message");
    (f.modseq.expect("MODSEQ"), f.flags.unwrap_or_default())
}

/// SYNC-40 on Gmail: our Lu waits while the phone archives the mail; sent
/// after, both stand: read, and out of the inbox.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn the_phone_archives_while_we_mark_read() {
    let account = Account::copied().await;
    let (mails, ids, _) = conversation_mails("phone archives", 1);
    account.append(&mails).await;
    account.catch_up().await;
    let conversation = account.conversation(&ids[0]);
    let msgids = account.msgids(&ids);

    let id = account
        .record(Gesture::on(GestureKind::MarkRead, vec![conversation]))
        .await;
    let mut phone = phone(&account.address, &account.all_mail).await;
    phone.archive(&ids[0]).await;
    phone.logout().await;
    account.send(None).await;
    assert_eq!(account.state_of(id).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back[0].seen() && !back[0].inbox(), "{back:?}");
    account.assert_wire_clean();
}

/// The product's path: the account's runner keeps up on the default
/// schedule; a mail the phone appends comes by IDLE; Lire et ranger
/// recorded and rung reaches Gmail on the watch connection (`DONE`, the
/// gesture, IDLE again), then its undo. The delays are printed.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn the_runner_sends_on_its_watch_connection() {
    let address = address();
    let sandbox = Sandbox::new();
    let store = sandbox.root().join("store");
    let wire = Wire::default();
    let mut session = open(&mut opener(&address, &wire)).await;
    let all_mail = wire_of(&mut session, Role::All).await;
    let _ = session.logout().await;
    start(&store);
    let storage = Arc::new(StoreThread::spawn(open_store(&store)));
    let outbox = Outbox::default();
    let runner = Runner::new(
        opener(&address, &wire),
        Arc::clone(&storage),
        SystemClock,
        RunSettings {
            budget: HEADERS_BUDGET,
            schedule: Schedule::default(),
            account: crate::bench::facts_account(),
        },
    )
    .sending(outbox.clone())
    .owning(watch::channel(owned()).1);
    let (controls, receiver) = mpsc::unbounded_channel();
    let (sender, mut state) = watch::channel(State::Connecting);
    let task = tokio::spawn(async move { runner.run(receiver, &sender).await });
    let resting = tokio::time::timeout(
        Duration::from_secs(10 * 60),
        state.wait_for(|s| matches!(s, State::UpToDate | State::Limited { .. })),
    )
    .await
    .map(|waited| waited.map(|s| s.clone()));
    assert!(matches!(resting, Ok(Ok(_))), "{:?}", *state.borrow());
    eventually(PATIENCE, "the watch connection in IDLE", || {
        sent(&wire, "IDLE") > 0
    })
    .await;

    let (mails, ids, _) = conversation_mails("runner", 1);
    let mut phone = phone(&address, &all_mail).await;
    phone.append(&mails[0]).await;
    phone.logout().await;
    let stored = |store: &Path| {
        count(
            store,
            &format!(
                "SELECT count(*) FROM messages WHERE message_id = '{}' AND thread IS NOT NULL",
                bare(&ids[0])
            ),
        )
    };
    let took = eventually(
        Schedule::default().regular + PATIENCE,
        "the new mail stored",
        || stored(&store) > 0,
    )
    .await;
    println!("the new mail was stored {took:?} after its APPEND");
    let key: i64 = db(&store)
        .query_row(
            "SELECT coalesce(thread, -id) FROM messages WHERE message_id = ?1",
            [bare(&ids[0])],
            |r| r.get(0),
        )
        .unwrap();
    let conversation = ConversationId::from_key(key);

    let record = |gesture: Gesture| {
        let storage = Arc::clone(&storage);
        async move {
            storage
                .run(move |s| {
                    s.record(
                        &Who::user(),
                        &gesture,
                        &user_rights(),
                        &mut Pace::new(),
                        Instant::now(),
                    )
                })
                .await
                .unwrap()
                .unwrap_or_else(|e| panic!("recorded: {e}"))
                .id
        }
    };
    let done = |id: RecordId| {
        let storage = Arc::clone(&storage);
        async move {
            let start = Instant::now();
            loop {
                let state = storage
                    .run(move |s| s.record_of(id))
                    .await
                    .unwrap()
                    .unwrap()
                    .expect("the record")
                    .state;
                if state == RecordState::Done {
                    return start.elapsed();
                }
                assert!(start.elapsed() < PATIENCE, "record {} {state:?}", id.0);
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    };
    let id = record(Gesture::on(GestureKind::Archive, vec![conversation])).await;
    outbox.ring();
    println!("Lire et ranger done {:?} after it was rung", done(id).await);
    let check = Account {
        address: address.clone(),
        wire: Wire::default(),
        store: store.clone(),
        storage: Arc::clone(&storage),
        all_mail: all_mail.clone(),
        _sandbox: None,
    };
    let msgids = check.msgids(&ids);
    let back = check.read_back(&msgids).await;
    assert!(back[0].seen() && !back[0].inbox(), "{back:?}");

    let UndoneHow::Reversed(undo) = storage
        .run(|s| s.undo(&Who::user(), &user_rights()))
        .await
        .unwrap()
        .unwrap()
        .how
    else {
        panic!("the archive was sent: its undo is a record");
    };
    outbox.ring();
    println!("its undo done {:?} after it was rung", done(undo).await);
    let back = check.read_back(&msgids).await;
    assert!(back[0].inbox() && !back[0].seen(), "{back:?}");

    // Left as it came, but read: archived.
    let archive = record(Gesture::on(GestureKind::Archive, vec![conversation])).await;
    outbox.ring();
    done(archive).await;
    let _ = controls.send(owl_sync::Control::Stop);
    tokio::time::timeout(PATIENCE, task)
        .await
        .expect("the runner stops")
        .expect("the runner's task");
    let counts = wire.counts();
    println!("the wire: sent {:?}", counts.sent);
    assert!(counts.sent.get("UID STORE").is_some_and(|n| *n >= 4));
    assert!(
        counts
            .sent
            .keys()
            .all(|verb| !verb.contains("EXPUNGE") && verb != "CLOSE"),
        "{:?}",
        counts.sent
    );
    assert!(counts.refused.is_empty(), "{:?}", counts.refused);
}
