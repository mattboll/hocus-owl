//! The sender (triage.md sections 2, 3 and 14; ticket 6.4), on the bench's
//! Dovecot, plain or through the proxy's Gmail layer: the deltas each
//! gesture sends and nothing else (SYNC-03); a move without MOVE cut after
//! its copy, finished without a second copy (SYNC-04); outcomes per target,
//! moot and refused beside done (SYNC-05); a kill at each step and between
//! two chunks of 500 (SYNC-06, S30); a command cut after its answer, read
//! back and never sent twice (SYNC-14); a conversation archived whole, and
//! a new reply bringing it back (SYNC-34); the phone's changes standing
//! beside ours, and an undo deciding from the server again on `[MODIFIED]`
//! (SYNC-40, S29); gestures chained offline sent with the UIDs of the moment
//! (SYNC-41); ten archived and put back (S27, S28); a non-ASCII label in its
//! wire form; and, over the runner, a gesture at the server within 3 s while
//! the copy runs, and a form the guard refuses putting the account in
//! `error`.
//!
//! The bench's Gmail layer gives a message moved in or out of INBOX by "the
//! phone" a new All Mail UID (#86): such tests catch up before sending, as
//! the store then knows the message at its new UID; messages are found by
//! `X-GM-MSGID`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use owl_bench::{Command, DovecotSetup, Helper, Locale, PASSWORD, Proxy, Sandbox, USER};
use owl_imap::{Credentials, GestureSession, Item, Owned, ReadSession, Server, Wire};
use owl_store::{Audience, Pace, RecordId, RecordState, Rights, TargetState, Who};
use owl_sync::{CatchUp, Copy, CopyError, Outbox, Sender, Sent, Storage, StoreThread, Which};
use owl_types::{AgentsDo, ConversationId, Gesture, GestureKind, LocalId};

use crate::bench::{BUDGET, Bench, PATIENCE, T0, account, db, eventually, mail, settings};

/// What a test's server is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Gmail,
    Plain,
    /// A plain server without MOVE: a move is a copy, then `UID EXPUNGE`.
    NoMove,
    /// A plain server without CONDSTORE: no MODSEQ.
    NoCondstore,
    /// A plain server without QRESYNC: what left is found by enumeration.
    NoQresync,
}

/// A bench, its store on a thread the test shares with the sender.
pub(crate) struct Lot<'s> {
    pub(crate) bench: Bench<'s>,
    pub(crate) storage: Arc<StoreThread>,
    pub(crate) kind: Kind,
}

/// The rights the user's own gestures are recorded under.
pub(crate) fn user_rights() -> Rights<'static> {
    const USER_AUDIENCE: Audience = Audience::User;
    Rights {
        account: "Travail",
        agents_on: false,
        agents_do: AgentsDo::Read,
        agents_read: &USER_AUDIENCE,
    }
}

pub(crate) fn server(addr: std::net::SocketAddr) -> Server {
    let mut server = Server::loopback(addr).expect("a loopback address");
    server.timeouts.connect = PATIENCE;
    server.timeouts.answer = PATIENCE;
    server
}

pub(crate) fn credentials() -> Credentials<'static> {
    Credentials::Password {
        user: USER,
        password: PASSWORD,
    }
}

impl<'s> Lot<'s> {
    pub(crate) fn new(sandbox: &'s Sandbox, kind: Kind) -> Lot<'s> {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_test_writer()
            .try_init();
        let bench = match kind {
            Kind::Gmail => Bench::new(sandbox, true),
            Kind::Plain => Bench::new(sandbox, false),
            Kind::NoMove | Kind::NoCondstore | Kind::NoQresync => {
                let dovecot = sandbox.dovecot_with(DovecotSetup {
                    hide_move: kind == Kind::NoMove,
                    hide_condstore: kind == Kind::NoCondstore,
                    hide_qresync: kind == Kind::NoQresync,
                    ..DovecotSetup::default()
                });
                let proxy = Proxy::start(dovecot.addr());
                Bench::with(sandbox, dovecot, proxy)
            }
        };
        bench.start();
        let storage = Arc::new(StoreThread::spawn(bench.open()));
        Lot {
            bench,
            storage,
            kind,
        }
    }

    pub(crate) fn gmail(&self) -> bool {
        self.kind == Kind::Gmail
    }

    /// `n` mails of `seed` in INBOX, unread; their UIDs there.
    pub(crate) fn seed(&self, seed: u32, n: u32) -> Vec<u32> {
        let mails: Vec<(Vec<u8>, i64)> = (1..=n)
            .map(|i| (mail(seed, i, 600, None), T0 - i64::from(i) * 60))
            .collect();
        self.bench.seed("INBOX", &mails)
    }

    /// The mails of `uids` in INBOX made one Gmail conversation.
    pub(crate) fn thread(&self, uids: &[u32]) -> u64 {
        let msgids: Vec<u64> = uids
            .iter()
            .map(|uid| self.bench.dovecot.msgid("INBOX", *uid))
            .collect();
        for msgid in &msgids {
            self.bench.proxy.gmail_layer().thread(*msgid, msgids[0]);
        }
        msgids[0]
    }

    pub(crate) async fn reading(&self) -> ReadSession {
        owl_imap::connect(
            &server(self.bench.proxy.addr()),
            &credentials(),
            &Wire::default(),
        )
        .await
        .expect("signed in")
    }

    pub(crate) async fn gestures(&self) -> GestureSession {
        owl_imap::connect_gestures(
            &server(self.bench.proxy.addr()),
            &credentials(),
            &Wire::default(),
            &Owned::default(),
        )
        .await
        .expect("a gesture session")
    }

    /// The copy, until done, then conversations.
    pub(crate) async fn copy(&self) {
        let clock = self.bench.clock();
        let copy = Copy::new(&*self.storage, &clock, settings(BUDGET));
        let mut session = self.reading().await;
        let outcome = copy.run(&mut session).await.expect("the copy runs");
        assert_eq!(outcome, owl_sync::Outcome::Done);
        let _ = session.logout().await;
        self.threads().await;
    }

    pub(crate) async fn threads(&self) {
        self.storage
            .run(owl_sync::threads::thread_new)
            .await
            .unwrap()
            .unwrap();
    }

    /// Every mailbox caught up, then conversations.
    pub(crate) async fn catch_up(&self) {
        let clock = self.bench.clock();
        let catch = CatchUp::new(&*self.storage, &clock, settings(BUDGET));
        let mut session = self.reading().await;
        catch
            .run(&mut session, Which::All, true)
            .await
            .expect("caught up");
        let _ = session.logout().await;
        self.threads().await;
    }

    pub(crate) async fn record(&self, gesture: Gesture) -> RecordId {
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

    pub(crate) async fn undo(&self) -> owl_store::UndoneHow {
        self.storage
            .run(|s| s.undo(&Who::user(), &user_rights()))
            .await
            .unwrap()
            .unwrap_or_else(|e| panic!("undone: {e}"))
            .how
    }

    /// Sends what waits over a new gesture session.
    pub(crate) async fn send(&self) -> Result<Sent, CopyError> {
        let mut session = self.gestures().await;
        let sent = Sender::new(&*self.storage).send(&mut session).await;
        if sent.is_ok() {
            let _ = session.logout().await;
        }
        sent
    }

    pub(crate) async fn sent(&self) {
        assert_eq!(self.send().await.expect("sent"), Sent::All);
    }

    pub(crate) async fn record_of(&self, id: RecordId) -> owl_store::Record {
        self.storage
            .run(move |s| s.record_of(id))
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    }

    /// The conversation of the mail `n` of `seed`.
    pub(crate) fn conversation(&self, seed: u32, n: u32) -> ConversationId {
        let key: i64 = db(&self.bench.store)
            .query_row(
                "SELECT coalesce(thread, -id) FROM messages WHERE message_id LIKE ?1",
                [format!("%m{n}.s{seed}@example.com%")],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("mail {n} of {seed} is not stored: {e}"));
        ConversationId::from_key(key)
    }

    pub(crate) fn local(&self, seed: u32, n: u32) -> LocalId {
        db(&self.bench.store)
            .query_row(
                "SELECT id FROM messages WHERE message_id LIKE ?1",
                [format!("%m{n}.s{seed}@example.com%")],
                |r| r.get(0).map(LocalId),
            )
            .unwrap()
    }

    /// Gmail: each message of All Mail by its `X-GM-MSGID`, with its flags
    /// and labels, read through the layer.
    pub(crate) async fn gmail_state(&self) -> HashMap<u64, (Vec<String>, Vec<String>)> {
        let mut session = self.reading().await;
        session
            .examine(Locale::French.all_mail())
            .await
            .expect("All Mail");
        let fetched = session
            .uid_fetch("1:*", &[Item::Flags, Item::GmLabels, Item::GmMsgId], None)
            .await
            .expect("All Mail read");
        let _ = session.logout().await;
        fetched
            .into_iter()
            .map(|f| {
                (
                    f.gm_msgid.unwrap(),
                    (f.flags.unwrap_or_default(), f.gm_labels.unwrap_or_default()),
                )
            })
            .collect()
    }

    /// A plain server's mail by Message-ID's number: the mailbox it is in,
    /// its flags.
    pub(crate) fn plain_state(
        &self,
        seed: u32,
        mailboxes: &[&str],
    ) -> BTreeMap<u32, Vec<(String, Vec<String>)>> {
        let mut out: BTreeMap<u32, Vec<(String, Vec<String>)>> = BTreeMap::new();
        for mailbox in mailboxes {
            for uid in self.bench.dovecot.uids(mailbox) {
                let id = self.bench.dovecot.message_id(mailbox, uid);
                let Some(n) = id.strip_prefix("<m").and_then(|rest| {
                    let (n, rest) = rest.split_once(".s")?;
                    let (s, _) = rest.split_once('@')?;
                    (s.parse::<u32>().ok()? == seed).then(|| n.parse::<u32>().ok())?
                }) else {
                    continue;
                };
                let flags = self.bench.dovecot.flags(mailbox, uid).unwrap_or_default();
                out.entry(n)
                    .or_default()
                    .push(((*mailbox).to_owned(), flags));
            }
        }
        out
    }

    pub(crate) fn commands_since(&self, from: usize) -> Vec<Command> {
        self.bench.proxy.commands().split_off(from)
    }
}

pub(crate) fn changing(commands: &[Command]) -> Vec<String> {
    commands
        .iter()
        .filter(|c| {
            matches!(
                c.verb.as_str(),
                "UID STORE"
                    | "UID MOVE"
                    | "UID COPY"
                    | "UID EXPUNGE"
                    | "EXPUNGE"
                    | "CLOSE"
                    | "CREATE"
                    | "DELETE"
                    | "APPEND"
                    | "STORE"
                    | "MOVE"
                    | "COPY"
            )
        })
        .map(|c| {
            c.line
                .split_once(' ')
                .map_or(c.line.clone(), |(_, l)| l.to_owned())
        })
        .collect()
}

pub(crate) fn targets(record: &owl_store::Record, state: TargetState) -> usize {
    record.targets.iter().filter(|t| t.state == state).count()
}

// --- SYNC-03 ---

/// Lire et ranger on Gmail: only `+FLAGS (\Seen)` and `-X-GM-LABELS
/// (\Inbox)`, in All Mail; the other labels stay; its undo puts `\Inbox`
/// back and takes `\Seen` only where it was unread.
#[tokio::test]
async fn sync_03_archive_on_gmail_is_two_deltas_and_its_undo_restores() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(1, 3);
    lot.thread(&uids);
    lot.bench.dovecot.phone().label("INBOX", uids[0], "Travail");
    lot.bench.dovecot.phone().flag("INBOX", uids[1], "\\Seen");
    lot.copy().await;
    let msgids: Vec<u64> = uids
        .iter()
        .map(|u| lot.bench.dovecot.msgid("INBOX", *u))
        .collect();

    let from = lot.bench.proxy.commands().len();
    let id = lot
        .record(Gesture::on(
            GestureKind::Archive,
            vec![lot.conversation(1, 1)],
        ))
        .await;
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(
        sent[0].starts_with("UID STORE ") && sent[0].ends_with(" +FLAGS (\\Seen)"),
        "{sent:?}"
    );
    assert!(sent[1].ends_with(" -X-GM-LABELS (\\Inbox)"), "{sent:?}");
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    let state = lot.gmail_state().await;
    for msgid in &msgids {
        let (flags, labels) = &state[msgid];
        assert!(flags.contains(&"\\Seen".to_owned()), "{flags:?}");
        assert!(!labels.contains(&"\\Inbox".to_owned()), "{labels:?}");
    }
    assert!(state[&msgids[0]].1.contains(&"Travail".to_owned()));
    // The store has the server's word at once.
    let inbox: i64 = db(&lot.bench.store)
        .query_row(
            "SELECT count(*) FROM labels WHERE label = '\\Inbox'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inbox, 0);

    let from = lot.bench.proxy.commands().len();
    assert!(matches!(
        lot.undo().await,
        owl_store::UndoneHow::Reversed(_)
    ));
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(
        sent[0].contains("UNCHANGEDSINCE") && sent[0].ends_with(" +X-GM-LABELS (\\Inbox)"),
        "{sent:?}"
    );
    assert!(
        sent[1].contains("UNCHANGEDSINCE") && sent[1].ends_with(" -FLAGS (\\Seen)"),
        "{sent:?}"
    );
    let state = lot.gmail_state().await;
    for (i, msgid) in msgids.iter().enumerate() {
        let (flags, labels) = &state[msgid];
        assert!(labels.contains(&"\\Inbox".to_owned()), "{labels:?}");
        assert_eq!(
            flags.contains(&"\\Seen".to_owned()),
            i == 1,
            "{i}: {flags:?}"
        );
    }
    assert!(state[&msgids[0]].1.contains(&"Travail".to_owned()));
    assert!(
        lot.bench
            .proxy
            .commands()
            .iter()
            .all(|c| !matches!(c.verb.as_str(), "EXPUNGE" | "CLOSE" | "UID EXPUNGE")),
    );
}

// --- SYNC-04 ---

/// A plain server without MOVE: five archived, the copy answered, the
/// connection cut before its `\Deleted`: the next session checks the
/// copies and ends the move, without copying again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_04_a_move_without_move_resumes_at_checking_the_copies() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::NoMove);
    lot.seed(4, 5);
    lot.copy().await;
    let messages: Vec<LocalId> = (1..=5).map(|n| lot.local(4, n)).collect();
    let id = lot
        .record(Gesture::on_messages(GestureKind::Archive, messages))
        .await;
    let from = lot.bench.proxy.commands().len();
    lot.bench.proxy.hold("UID STORE", "\\DELETED");
    let sending = {
        let storage = Arc::clone(&lot.storage);
        let addr = lot.bench.proxy.addr();
        tokio::spawn(async move {
            let mut session = owl_imap::connect_gestures(
                &server(addr),
                &credentials(),
                &Wire::default(),
                &Owned::default(),
            )
            .await
            .unwrap();
            Sender::new(&*storage).send(&mut session).await.map(drop)
        })
    };
    let held = tokio::task::block_in_place(|| lot.bench.proxy.held());
    assert!(held.line.contains("\\Deleted"), "{}", held.line);
    lot.bench.proxy.cut();
    lot.bench.proxy.release();
    assert!(sending.await.unwrap().is_err(), "the cut ends the session");
    assert_eq!(lot.record_of(id).await.state, RecordState::Checking);
    assert_eq!(lot.bench.dovecot.uids("Archive").len(), 5, "copied once");

    let resumed = lot.bench.proxy.commands().len();
    lot.sent().await;
    let after = changing(&lot.commands_since(resumed));
    assert!(
        after.iter().all(|c| !c.starts_with("UID COPY")),
        "{after:?}"
    );
    assert!(
        after.iter().any(|c| c.starts_with("UID EXPUNGE")),
        "{after:?}"
    );
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    assert!(lot.bench.dovecot.uids("INBOX").is_empty());
    let archived = lot.plain_state(4, &["Archive"]);
    assert_eq!(archived.len(), 5);
    assert!(
        archived
            .values()
            .all(|at| at.len() == 1 && at[0].1.contains(&"\\Seen".to_owned()))
    );
    assert!(
        changing(&lot.commands_since(from))
            .iter()
            .all(|c| !c.starts_with("UID MOVE"))
    );
}

// --- SYNC-05 ---

/// The UID a message is sent to: All Mail's on Gmail, INBOX's elsewhere.
fn sent_uid(lot: &Lot<'_>, message: LocalId) -> u32 {
    let sql = if lot.gmail() {
        "SELECT l.uid FROM locations l JOIN mailboxes b ON b.id = l.mailbox
         WHERE l.message = ?1 AND b.special_use = '\\All'"
    } else {
        "SELECT l.uid FROM locations l JOIN mailboxes b ON b.id = l.mailbox
         WHERE l.message = ?1 AND b.name = 'INBOX'"
    };
    db(&lot.bench.store)
        .query_row(sql, [message.0], |r| r.get(0))
        .unwrap()
}

/// Ten archived offline; meanwhile the phone expunges two, and the server
/// refuses the seventh: seven done, two moot, one refused in its words.
async fn ten_archived_two_gone_one_refused(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let uids = lot.seed(5, 10);
    lot.copy().await;
    let messages: Vec<LocalId> = (1..=10).map(|n| lot.local(5, n)).collect();
    let id = lot
        .record(Gesture::on_messages(GestureKind::Archive, messages.clone()))
        .await;
    lot.bench.dovecot.phone().expunge("INBOX", uids[1]);
    lot.bench.dovecot.phone().expunge("INBOX", uids[4]);
    let seventh = sent_uid(&lot, messages[6]);
    const NO: &str = "[CANNOT] Not now, this one (Failure)";
    // The chunk is refused, then the seventh alone.
    lot.bench.proxy.answer_no("UID STORE", NO, 1);
    lot.bench
        .proxy
        .answer_no_where("UID STORE", &format!("UID STORE {seventh} "), NO, 1);
    lot.sent().await;
    let record = lot.record_of(id).await;
    assert_eq!(record.state, RecordState::Refused);
    assert_eq!(
        targets(&record, TargetState::Done),
        7,
        "{:?}",
        record.targets
    );
    assert_eq!(targets(&record, TargetState::Moot), 2);
    assert_eq!(targets(&record, TargetState::Refused), 1);
    let refused = record
        .targets
        .iter()
        .find(|t| t.state == TargetState::Refused)
        .unwrap();
    assert_eq!(refused.message, messages[6]);
    assert!(
        refused
            .words
            .as_deref()
            .unwrap_or("")
            .contains("Not now, this one")
    );
    assert!(
        record
            .words
            .as_deref()
            .unwrap_or("")
            .contains("Not now, this one")
    );
    // On the server: seven out of the inbox, the seventh still in it.
    if lot.gmail() {
        let state = lot.gmail_state().await;
        let inbox = state
            .values()
            .filter(|(_, labels)| labels.contains(&"\\Inbox".to_owned()))
            .count();
        assert_eq!(inbox, 1);
        assert_eq!(state.len(), 8);
    } else {
        assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 1);
        assert_eq!(lot.bench.dovecot.uids("Archive").len(), 7);
    }
}

#[tokio::test]
async fn sync_05_ten_archived_two_gone_one_refused_on_gmail() {
    ten_archived_two_gone_one_refused(Kind::Gmail).await;
}

#[tokio::test]
async fn sync_05_ten_archived_two_gone_one_refused_on_a_plain_server() {
    ten_archived_two_gone_one_refused(Kind::Plain).await;
}

// --- SYNC-14 ---

/// Gmail: the first `UID STORE` of Lire et ranger done by the server, its
/// answer lost with the connection: the record is checked, the server read,
/// and only the second step sent.
#[tokio::test]
async fn sync_14_a_store_cut_after_its_answer_is_read_back_not_sent_again() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(14, 1);
    lot.copy().await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    let id = lot
        .record(Gesture::on(
            GestureKind::Archive,
            vec![lot.conversation(14, 1)],
        ))
        .await;
    lot.bench.proxy.cut_after_answer("UID STORE");
    assert!(lot.send().await.is_err());
    assert_eq!(lot.record_of(id).await.state, RecordState::Checking);
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    let after = changing(&lot.commands_since(from));
    assert_eq!(after.len(), 1, "{after:?}");
    assert!(after[0].ends_with(" -X-GM-LABELS (\\Inbox)"), "{after:?}");
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    let (flags, labels) = &lot.gmail_state().await[&msgid];
    assert!(flags.contains(&"\\Seen".to_owned()));
    assert!(!labels.contains(&"\\Inbox".to_owned()));
}

/// A plain server: the `UID MOVE` done, its answer lost: the message is
/// found in the archive by its Message-ID, and nothing is sent again.
#[tokio::test]
async fn sync_14_a_move_cut_after_its_answer_is_found_not_moved_again() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.seed(15, 1);
    lot.copy().await;
    let id = lot
        .record(Gesture::on(
            GestureKind::Archive,
            vec![lot.conversation(15, 1)],
        ))
        .await;
    lot.bench.proxy.cut_after_answer("UID MOVE");
    assert!(lot.send().await.is_err());
    assert_eq!(lot.record_of(id).await.state, RecordState::Checking);
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    assert!(changing(&lot.commands_since(from)).is_empty());
    let record = lot.record_of(id).await;
    assert_eq!(record.state, RecordState::Done);
    assert_eq!(targets(&record, TargetState::Done), 1);
    assert!(lot.bench.dovecot.uids("INBOX").is_empty());
    let archived = lot.plain_state(15, &["Archive"]);
    assert_eq!(archived.len(), 1);
    // The store knows it at its new place.
    let place: String = db(&lot.bench.store)
        .query_row(
            "SELECT b.name FROM locations l JOIN mailboxes b ON b.id = l.mailbox
             WHERE l.message = ?1",
            [lot.local(15, 1).0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(place, "Archive");
}

// --- SYNC-34 ---

/// A conversation of three archived: all three lose `\Inbox`; a fourth
/// arrives in it: the conversation is back, only the fourth in the inbox.
#[tokio::test]
async fn sync_34_a_conversation_archived_whole_comes_back_with_a_reply() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(34, 3);
    let thread = lot.thread(&uids);
    lot.copy().await;
    let conversation = lot.conversation(34, 1);
    assert_eq!(lot.conversation(34, 3), conversation);
    let id = lot
        .record(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    lot.sent().await;
    assert_eq!(targets(&lot.record_of(id).await, TargetState::Done), 3);
    let state = lot.gmail_state().await;
    assert!(
        state
            .values()
            .all(|(_, l)| !l.contains(&"\\Inbox".to_owned()))
    );

    let fourth = lot.bench.seed("INBOX", &[(mail(34, 4, 600, None), T0)]);
    let msgid = lot.bench.dovecot.msgid("INBOX", fourth[0]);
    lot.bench.proxy.gmail_layer().thread(msgid, thread);
    lot.catch_up().await;
    assert_eq!(lot.conversation(34, 4), conversation);
    let in_inbox: Vec<i64> = {
        let db = db(&lot.bench.store);
        let mut statement = db
            .prepare("SELECT message FROM labels WHERE label = '\\Inbox' ORDER BY message")
            .unwrap();
        statement
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(in_inbox, [lot.local(34, 4).0]);
}

// --- SYNC-40, S29 ---

/// Our "Lu" waiting while the phone archives, stars and labels: all stand.
#[tokio::test]
async fn sync_40_our_read_and_the_phone_s_changes_all_stand() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(40, 1);
    lot.copy().await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    lot.record(Gesture::on(
        GestureKind::MarkRead,
        vec![lot.conversation(40, 1)],
    ))
    .await;
    let phone = lot.bench.dovecot.phone();
    phone.flag("INBOX", uids[0], "\\Flagged");
    phone.label("INBOX", uids[0], "Travail");
    phone.move_to("INBOX", uids[0], "Archive");
    // The bench's All Mail gave it a new UID (#86): the store learns it.
    lot.catch_up().await;
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].ends_with(" +FLAGS (\\Seen)"), "{sent:?}");
    let (flags, labels) = &lot.gmail_state().await[&msgid];
    assert!(flags.contains(&"\\Seen".to_owned()) && flags.contains(&"\\Flagged".to_owned()));
    assert!(labels.contains(&"Travail".to_owned()));
    assert!(!labels.contains(&"\\Inbox".to_owned()));
}

/// An undo after the phone put the mail back in the inbox: the phone's
/// `\Inbox` stays, only our `\Seen` is taken back.
#[tokio::test]
async fn sync_40_an_undo_takes_nothing_the_phone_did() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(41, 1);
    lot.copy().await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    lot.record(Gesture::on(
        GestureKind::Archive,
        vec![lot.conversation(41, 1)],
    ))
    .await;
    lot.sent().await;
    let archived = lot.bench.dovecot.uids("Archive");
    assert_eq!(archived.len(), 1);
    lot.bench
        .dovecot
        .phone()
        .move_to("Archive", archived[0], "INBOX");
    lot.catch_up().await;
    let from = lot.bench.proxy.commands().len();
    assert!(matches!(
        lot.undo().await,
        owl_store::UndoneHow::Reversed(_)
    ));
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].ends_with(" -FLAGS (\\Seen)"), "{sent:?}");
    let (flags, labels) = &lot.gmail_state().await[&msgid];
    assert!(!flags.contains(&"\\Seen".to_owned()));
    assert!(labels.contains(&"\\Inbox".to_owned()));
}

/// An undo's `STORE` meets `[MODIFIED]`: the phone changed the message
/// after it was read. Read again, the read flag still ours: sent again,
/// and the phone's star kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_40_an_undo_modified_meanwhile_is_decided_again() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let uids = lot.seed(42, 1);
    lot.copy().await;
    lot.record(Gesture::on(
        GestureKind::MarkRead,
        vec![lot.conversation(42, 1)],
    ))
    .await;
    lot.sent().await;
    assert!(matches!(
        lot.undo().await,
        owl_store::UndoneHow::Reversed(_)
    ));
    lot.bench.proxy.hold("UID STORE", "UNCHANGEDSINCE");
    let sending = {
        let storage = Arc::clone(&lot.storage);
        let addr = lot.bench.proxy.addr();
        tokio::spawn(async move {
            let mut session = owl_imap::connect_gestures(
                &server(addr),
                &credentials(),
                &Wire::default(),
                &Owned::default(),
            )
            .await
            .unwrap();
            Sender::new(&*storage).send(&mut session).await.map(drop)
        })
    };
    let from = tokio::task::block_in_place(|| {
        lot.bench.proxy.held();
        lot.bench.proxy.commands().len() - 1
    });
    lot.bench
        .dovecot
        .phone()
        .flag("INBOX", uids[0], "\\Flagged");
    lot.bench.proxy.release();
    sending.await.unwrap().expect("sent");
    let stores: Vec<String> = changing(&lot.commands_since(from));
    assert_eq!(stores.len(), 2, "{stores:?}");
    assert!(
        stores
            .iter()
            .all(|s| s.contains("UNCHANGEDSINCE") && s.ends_with(" -FLAGS (\\Seen)"))
    );
    let flags = lot.bench.dovecot.flags("INBOX", uids[0]).unwrap();
    assert!(!flags.contains(&"\\Seen".to_owned()), "{flags:?}");
    assert!(flags.contains(&"\\Flagged".to_owned()), "{flags:?}");
}

// --- SYNC-41 ---

/// Offline on Gmail: archive, undo, archive again, Plus tard: one final
/// state.
#[tokio::test]
async fn sync_41_chained_offline_on_gmail_end_in_one_state() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(43, 1);
    lot.copy().await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    let conversation = lot.conversation(43, 1);
    let first = lot
        .record(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    assert_eq!(lot.undo().await, owl_store::UndoneHow::Cancelled);
    lot.record(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    const DAY_LABEL: &str = "Plus tard/2030-12-03";
    lot.record(Gesture {
        until: Some(1_922_518_800),
        label: Some(DAY_LABEL.to_owned()),
        ..Gesture::on(GestureKind::Later, vec![conversation])
    })
    .await;
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    assert_eq!(lot.record_of(first).await.state, RecordState::Cancelled);
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 3, "{sent:?}");
    let (flags, labels) = &lot.gmail_state().await[&msgid];
    assert!(flags.contains(&"\\Seen".to_owned()));
    assert!(!labels.contains(&"\\Inbox".to_owned()));
    assert!(labels.contains(&DAY_LABEL.to_owned()), "{labels:?}");
}

/// Offline on a plain server: archive, then "Non lu": the second is sent
/// to the message's place in the archive, which the first's `COPYUID`
/// gave: the UIDs of the moment, never those of the recording.
#[tokio::test]
async fn sync_41_chained_offline_on_a_plain_server_use_the_uids_of_the_moment() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    // The second mail: its UID in INBOX is not the one it gets in the
    // archive.
    let uids = lot.seed(44, 2);
    lot.copy().await;
    let conversation = lot.conversation(44, 2);
    lot.record(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    lot.record(Gesture::on(GestureKind::MarkUnread, vec![conversation]))
        .await;
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    let archived = lot.bench.dovecot.uids("Archive");
    assert_eq!(archived.len(), 1);
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert_eq!(
        sent[2],
        format!("UID STORE {} -FLAGS (\\Seen)", archived[0])
    );
    assert_ne!(archived[0], uids[1]);
    let flags = lot.bench.dovecot.flags("Archive", archived[0]).unwrap();
    assert!(!flags.contains(&"\\Seen".to_owned()));
    assert_eq!(lot.bench.dovecot.uids("INBOX"), [uids[0]]);
}

// --- Labels and the mark ---

/// A label of non-ASCII letters goes quoted in the wire's form (UTF-8 once
/// enabled), never as a literal; the mark on a plain server is
/// `$Important`.
#[tokio::test]
async fn a_label_with_accents_is_quoted_never_a_literal() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(45, 1);
    lot.copy().await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    let from = lot.bench.proxy.commands().len();
    lot.record(Gesture {
        label: Some("Marqué important".to_owned()),
        ..Gesture::on(GestureKind::MarkImportant, vec![lot.conversation(45, 1)])
    })
    .await;
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].ends_with(" +X-GM-LABELS (\"Marqué important\")"),
        "{sent:?}"
    );
    assert!(!sent[0].contains('{'));
    let (_, labels) = &lot.gmail_state().await[&msgid];
    assert!(
        labels.contains(&"Marqué important".to_owned()),
        "{labels:?}"
    );
}

#[tokio::test]
async fn the_mark_on_a_plain_server_is_a_keyword() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let uids = lot.seed(46, 1);
    lot.copy().await;
    let from = lot.bench.proxy.commands().len();
    lot.record(Gesture {
        label: Some("$Important".to_owned()),
        ..Gesture::on(GestureKind::MarkImportant, vec![lot.conversation(46, 1)])
    })
    .await;
    lot.sent().await;
    let sent = changing(&lot.commands_since(from));
    assert_eq!(sent, [format!("UID STORE {} +FLAGS ($Important)", uids[0])]);
    let flags = lot.bench.dovecot.flags("INBOX", uids[0]).unwrap();
    assert!(flags.contains(&"$Important".to_owned()), "{flags:?}");
}

// --- S27, S28 ---

/// Ten archived at once, then two other gestures; three undos put back the
/// newest first, the ten back in the inbox, the unread ones unread.
async fn ten_archived_then_three_undos(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let uids = lot.seed(27, 12);
    for uid in &uids[..3] {
        lot.bench.dovecot.phone().flag("INBOX", *uid, "\\Seen");
    }
    lot.copy().await;
    let msgids: Vec<u64> = if lot.gmail() {
        uids.iter()
            .map(|u| lot.bench.dovecot.msgid("INBOX", *u))
            .collect()
    } else {
        Vec::new()
    };
    let ten: Vec<ConversationId> = (1..=10).map(|n| lot.conversation(27, n)).collect();
    let id = lot.record(Gesture::on(GestureKind::Archive, ten)).await;
    lot.sent().await;
    assert_eq!(targets(&lot.record_of(id).await, TargetState::Done), 10);
    lot.record(Gesture::on(
        GestureKind::MarkRead,
        vec![lot.conversation(27, 11)],
    ))
    .await;
    lot.record(Gesture::on(
        GestureKind::Archive,
        vec![lot.conversation(27, 12)],
    ))
    .await;
    lot.sent().await;
    for _ in 0..3 {
        assert!(matches!(
            lot.undo().await,
            owl_store::UndoneHow::Reversed(_)
        ));
        lot.sent().await;
    }
    if lot.gmail() {
        let state = lot.gmail_state().await;
        assert_eq!(state.len(), 12);
        for (i, msgid) in msgids.iter().enumerate() {
            let (flags, labels) = &state[msgid];
            assert!(labels.contains(&"\\Inbox".to_owned()), "{i}");
            assert_eq!(
                flags.contains(&"\\Seen".to_owned()),
                i < 3,
                "{i}: {flags:?}"
            );
        }
    } else {
        let state = lot.plain_state(27, &["INBOX", "Archive"]);
        assert_eq!(state.len(), 12);
        for (n, at) in &state {
            assert_eq!(at.len(), 1, "{n}: {at:?}");
            assert_eq!(at[0].0, "INBOX", "{n}");
            assert_eq!(
                at[0].1.contains(&"\\Seen".to_owned()),
                *n <= 3,
                "{n}: {at:?}"
            );
        }
    }
}

#[tokio::test]
async fn s27_s28_ten_archived_then_three_undos_on_gmail() {
    ten_archived_then_three_undos(Kind::Gmail).await;
}

#[tokio::test]
async fn s27_s28_ten_archived_then_three_undos_on_a_plain_server() {
    ten_archived_then_three_undos(Kind::Plain).await;
}

/// The archive folder named in the account's settings, missing on the
/// server: created at the first Ranger, and kept as hocus-owl's own.
#[tokio::test]
async fn the_archive_folder_is_created_at_the_first_ranger() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.seed(47, 2);
    lot.copy().await;
    lot.record(Gesture::on(
        GestureKind::Archive,
        vec![lot.conversation(47, 1)],
    ))
    .await;
    lot.record(Gesture::on(
        GestureKind::Archive,
        vec![lot.conversation(47, 2)],
    ))
    .await;
    let owned = Owned {
        archive: Some("Rangées".to_owned()),
        ..Owned::default()
    };
    let from = lot.bench.proxy.commands().len();
    let mut session = owl_imap::connect_gestures(
        &server(lot.bench.proxy.addr()),
        &credentials(),
        &Wire::default(),
        &owned,
    )
    .await
    .unwrap();
    assert_eq!(
        Sender::new(&*lot.storage).send(&mut session).await.unwrap(),
        Sent::All
    );
    let creates: Vec<String> = changing(&lot.commands_since(from))
        .into_iter()
        .filter(|c| c.starts_with("CREATE"))
        .collect();
    assert_eq!(creates.len(), 1, "{creates:?}");
    assert_eq!(lot.bench.dovecot.uids("Rangées").len(), 2);
    let own: String = db(&lot.bench.store)
        .query_row("SELECT kind FROM own_labels", [], |r| r.get(0))
        .unwrap();
    assert_eq!(own, "archive");
}

/// Without UIDPLUS, a move is refused in words, never half done; flags
/// still go.
#[tokio::test]
async fn without_uidplus_ranger_is_refused_in_words() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot_with(DovecotSetup {
        hide_uidplus: true,
        ..DovecotSetup::default()
    });
    let proxy = Proxy::start(dovecot.addr());
    let bench = Bench::with(&sandbox, dovecot, proxy);
    bench.start();
    let lot = Lot {
        storage: Arc::new(StoreThread::spawn(bench.open())),
        bench,
        kind: Kind::Plain,
    };
    lot.seed(48, 1);
    lot.copy().await;
    let id = lot
        .record(Gesture::on(
            GestureKind::Archive,
            vec![lot.conversation(48, 1)],
        ))
        .await;
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    let record = lot.record_of(id).await;
    assert_eq!(record.state, RecordState::Refused);
    assert!(record.words.unwrap().contains("UIDPLUS"));
    let sent = changing(&lot.commands_since(from));
    assert!(
        sent.iter()
            .all(|c| !c.contains("MOVE") && !c.contains("COPY")),
        "{sent:?}"
    );
    assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 1);
}

// --- A catch-up's older read and the sender's answer (#99) ---

/// The flags the store holds as the server's word for `message`.
fn stored_flags(lot: &Lot<'_>, message: LocalId) -> String {
    db(&lot.bench.store)
        .query_row(
            "SELECT flags FROM messages WHERE id = ?1",
            [message.0],
            |r| r.get(0),
        )
        .unwrap()
}

/// A catch-up reads new mail by its headers, unread, then waits on its
/// body; meanwhile the user's "Lu" on it reaches the server and the
/// answer is written. The catch-up goes on and commits its older read:
/// the store keeps the answer.
async fn a_catch_up_read_before_a_gesture_keeps_its_answer(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    lot.seed(99, 1);
    lot.copy().await;
    lot.catch_up().await;
    lot.seed(98, 1);
    lot.bench.proxy.hold("UID FETCH", "BODY.PEEK[]");
    let catching = {
        let storage = Arc::clone(&lot.storage);
        let clock = lot.bench.clock();
        let addr = lot.bench.proxy.addr();
        tokio::spawn(async move {
            let mut session = owl_imap::connect(&server(addr), &credentials(), &Wire::default())
                .await
                .unwrap();
            let caught = CatchUp::new(&*storage, &clock, settings(BUDGET))
                .run(&mut session, Which::Inbox, false)
                .await;
            let _ = session.logout().await;
            caught.map(drop)
        })
    };
    tokio::task::block_in_place(|| lot.bench.proxy.held());
    let message = lot.local(98, 1);
    assert_eq!(
        stored_flags(&lot, message),
        "",
        "stored unread, by its headers"
    );
    lot.record(Gesture::on(
        GestureKind::MarkRead,
        vec![lot.conversation(98, 1)],
    ))
    .await;
    lot.sent().await;
    assert!(
        stored_flags(&lot, message).contains("\\Seen"),
        "the answer written"
    );
    lot.bench.proxy.release();
    catching.await.unwrap().expect("caught up");
    let flags = stored_flags(&lot, message);
    assert!(flags.contains("\\Seen"), "the answer kept: {flags:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_catch_up_read_before_a_gesture_keeps_its_answer_on_gmail() {
    a_catch_up_read_before_a_gesture_keeps_its_answer(Kind::Gmail).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_catch_up_read_before_a_gesture_keeps_its_answer_on_a_plain_server() {
    a_catch_up_read_before_a_gesture_keeps_its_answer(Kind::Plain).await;
}

/// Without MODSEQ, the message the sender settled meanwhile is left as
/// the answer said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_catch_up_read_before_a_gesture_keeps_its_answer_without_condstore() {
    a_catch_up_read_before_a_gesture_keeps_its_answer(Kind::NoCondstore).await;
}

/// #189: while a catch-up reads a mailbox's new mail, a mail of it gets a
/// new UID there (the phone moves it out and back; the bench's All Mail
/// does so on a label's move, #86). The session hears of it at that read's
/// end, too late for the read to return the new UID. Whatever finds the old
/// UID gone afterwards, the mail must be found at its new one: never left
/// with no place, taken for deleted on the server.
///
/// `enumerated`: another mail expunged first, so that a regular catch-up
/// without QRESYNC enumerates the mailbox after the read of new mail, as
/// on Gmail; otherwise a full catch-up reads every flag before it.
async fn a_mail_given_a_new_uid_while_caught_up_is_found(kind: Kind, enumerated: bool) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let uids = lot.seed(97, 2);
    lot.copy().await;
    lot.catch_up().await;
    let phone = lot.bench.dovecot.phone();
    if enumerated {
        phone.expunge("INBOX", uids[0]);
    }
    lot.seed(96, 1);
    // The read of new mail, alone in asking dates.
    lot.bench.proxy.hold("UID FETCH", "INTERNALDATE");
    let catching = {
        let storage = Arc::clone(&lot.storage);
        let clock = lot.bench.clock();
        let addr = lot.bench.proxy.addr();
        tokio::spawn(async move {
            let mut session = owl_imap::connect(&server(addr), &credentials(), &Wire::default())
                .await
                .unwrap();
            let caught = CatchUp::new(&*storage, &clock, settings(BUDGET))
                .run(&mut session, Which::All, !enumerated)
                .await;
            let _ = session.logout().await;
            caught.map(drop)
        })
    };
    tokio::task::block_in_place(|| lot.bench.proxy.held());
    phone.move_to("INBOX", uids[1], "Archive");
    phone.move_to("Archive", lot.bench.dovecot.uids("Archive")[0], "INBOX");
    lot.bench.proxy.release();
    catching.await.unwrap().expect("caught up");
    // A plain server's mail at a new UID may be stored anew: the mail is
    // found, in INBOX, present, once.
    let found: i64 = db(&lot.bench.store)
        .query_row(
            "SELECT count(*) FROM messages m WHERE m.message_id LIKE '%m2.s97@example.com%'
               AND m.state = 'present'
               AND EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                           WHERE l.message = m.id AND b.name = 'INBOX')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(found, 1, "the mail present in INBOX");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mail_given_a_new_uid_while_caught_up_is_found_by_a_full_read() {
    a_mail_given_a_new_uid_while_caught_up_is_found(Kind::Plain, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mail_given_a_new_uid_while_caught_up_is_found_after_an_enumeration() {
    a_mail_given_a_new_uid_while_caught_up_is_found(Kind::NoQresync, true).await;
}

// --- Over the runner: the watch connection sends ---

/// An account's runner over the lot's store, sending what `outbox` rings
/// for, under what `owned` names.
pub(crate) struct Running {
    controls: tokio::sync::mpsc::UnboundedSender<owl_sync::Control>,
    pub(crate) state: tokio::sync::watch::Receiver<owl_sync::State>,
    task: tokio::task::JoinHandle<()>,
}

pub(crate) fn run(
    lot: &Lot<'_>,
    presence: owl_config::Presence,
    outbox: &Outbox,
    owned: tokio::sync::watch::Receiver<Owned>,
) -> Running {
    let runner = owl_sync::Runner::new(
        crate::runner::password(lot.bench.proxy.addr(), presence, &Wire::default()),
        Arc::clone(&lot.storage),
        lot.bench.clock(),
        owl_sync::RunSettings {
            budget: BUDGET,
            schedule: crate::runner::fast(),
            account: crate::bench::facts_account(),
        },
    )
    .sending(outbox.clone())
    .owning(owned);
    let (controls, receiver) = tokio::sync::mpsc::unbounded_channel();
    let (sender, state) = tokio::sync::watch::channel(owl_sync::State::Connecting);
    let task = tokio::spawn(async move { runner.run(receiver, &sender).await });
    Running {
        controls,
        state,
        task,
    }
}

impl Running {
    pub(crate) async fn stop(self) {
        let _ = self.controls.send(owl_sync::Control::Stop);
        tokio::time::timeout(Duration::from_secs(30), self.task)
            .await
            .expect("the runner stops")
            .expect("the runner's task");
    }
}

fn no_owned() -> tokio::sync::watch::Receiver<Owned> {
    tokio::sync::watch::channel(Owned::default()).1
}

pub(crate) async fn until_state(lot: &Lot<'_>, id: RecordId, state: RecordState, within: Duration) {
    let start = Instant::now();
    loop {
        if lot.record_of(id).await.state == state {
            return;
        }
        assert!(
            start.elapsed() < within,
            "record {} not {state:?} within {within:?}",
            id.0
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// While the copy runs, a gesture reaches the server within 3 s of being
/// recorded: on the watch connection, `DONE`, the gesture, IDLE again.
#[tokio::test]
async fn a_gesture_reaches_the_server_within_3_s_while_the_copy_runs() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let mails: Vec<(Vec<u8>, i64)> = (1..=400)
        .map(|i| (mail(60, i, 30_000, None), T0 - i64::from(i) * 60))
        .collect();
    lot.bench.seed("INBOX", &mails);
    // Slow enough that the copy is still at work when the gesture comes.
    lot.bench
        .proxy
        .delay(owl_bench::Direction::ToClient, Duration::from_millis(1));
    let outbox = Outbox::default();
    let running = run(&lot, owl_config::Presence::Notify, &outbox, no_owned());
    let full = || {
        crate::bench::count(
            &lot.bench.store,
            "SELECT count(*) FROM messages WHERE content = 'full'",
        )
    };
    let stored = || crate::bench::count(&lot.bench.store, "SELECT count(*) FROM messages");
    eventually(PATIENCE, "the copy storing headers", || stored() >= 10).await;
    let message: i64 = db(&lot.bench.store)
        .query_row("SELECT id FROM messages ORDER BY id LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    let from = lot.bench.proxy.commands().len();
    lot.record(Gesture::on_messages(
        GestureKind::MarkRead,
        vec![LocalId(message)],
    ))
    .await;
    let recorded = Instant::now();
    outbox.ring();
    let took = eventually(Duration::from_secs(3), "the gesture at the server", || {
        changing(&lot.commands_since(from))
            .iter()
            .any(|c| c.ends_with("+FLAGS (\\Seen)"))
    })
    .await;
    assert!(full() < 400, "the copy was still running");
    assert_eq!(*running.state.borrow(), owl_sync::State::Copying);
    eprintln!(
        "the gesture reached the server {:?} after it was recorded",
        recorded.elapsed().min(took)
    );
    lot.bench
        .proxy
        .delay(owl_bench::Direction::ToClient, Duration::ZERO);
    running.stop().await;
}

/// A record whose form the gesture guard refuses (a label named as Gmail's
/// Trash, which no gesture may set): never written, the record refused,
/// the account in `error`.
#[tokio::test]
async fn a_form_the_guard_refuses_puts_the_account_in_error() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(61, 1);
    lot.copy().await;
    let trash = Locale::French.name("Trash").expect("Trash's name");
    let message = lot.local(61, 1);
    {
        // Past the store's own checks: as a bug of ours would write it.
        let db = rusqlite::Connection::open(lot.bench.store.join(owl_store::DATABASE)).unwrap();
        db.execute(
            "INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state, undoable)
             VALUES (?1, 'user', 'window', 'add_label', json_object('label', ?2), '[]', '{}',
                     'waiting', 1)",
            rusqlite::params![T0, trash],
        )
        .unwrap();
        let record = db.last_insert_rowid();
        db.execute(
            "INSERT INTO journal_targets (record, message, gm_msgid, before, state)
             SELECT ?1, id, gm_msgid, json_object('label:' || ?2, json('false')), 'waiting'
             FROM messages WHERE id = ?3",
            rusqlite::params![record, trash, message.0],
        )
        .unwrap();
    }
    let outbox = Outbox::default();
    let mut running = run(&lot, owl_config::Presence::Notify, &outbox, no_owned());
    outbox.ring();
    let waited = tokio::time::timeout(
        Duration::from_secs(10),
        running
            .state
            .wait_for(|s| matches!(s, owl_sync::State::Error { .. })),
    )
    .await;
    assert!(matches!(waited, Ok(Ok(_))), "the account in error");
    drop(waited);
    let record = lot.record_of(RecordId(1)).await;
    assert_eq!(record.state, RecordState::Refused);
    assert!(record.words.unwrap_or_default().contains("did not send"));
    assert!(
        lot.bench
            .proxy
            .commands()
            .iter()
            .all(|c| c.verb != "UID STORE" || !c.line.contains(trash)),
        "never written"
    );
    running.stop().await;
}

/// The settings name the archive folder anew without a restart: the next
/// Ranger goes there, the watch connection opened again under the new name.
#[tokio::test]
async fn the_archive_folder_named_anew_is_used_without_a_restart() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.seed(62, 2);
    lot.copy().await;
    let (owned, owning) = tokio::sync::watch::channel(Owned::default());
    let outbox = Outbox::default();
    let running = run(&lot, owl_config::Presence::Notify, &outbox, owning);
    let first = lot
        .record(Gesture::on(
            GestureKind::Archive,
            vec![lot.conversation(62, 1)],
        ))
        .await;
    outbox.ring();
    until_state(&lot, first, RecordState::Done, PATIENCE).await;
    owned.send_replace(Owned {
        archive: Some("Rangées".to_owned()),
        ..Owned::default()
    });
    let second = lot
        .record(Gesture::on(
            GestureKind::Archive,
            vec![lot.conversation(62, 2)],
        ))
        .await;
    outbox.ring();
    until_state(&lot, second, RecordState::Done, PATIENCE).await;
    assert_eq!(lot.bench.dovecot.uids("Archive").len(), 1);
    assert_eq!(lot.bench.dovecot.uids("Rangées").len(), 1);
    assert!(lot.bench.dovecot.uids("INBOX").is_empty());
    running.stop().await;
}

/// An account on demand sends on the one connection it opens, then rests.
#[tokio::test]
async fn an_account_on_demand_sends_on_its_one_connection() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let uids = lot.seed(63, 1);
    lot.copy().await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    let outbox = Outbox::default();
    let running = run(&lot, owl_config::Presence::OnDemand, &outbox, no_owned());
    let id = lot
        .record(Gesture::on(
            GestureKind::Archive,
            vec![lot.conversation(63, 1)],
        ))
        .await;
    outbox.ring();
    until_state(&lot, id, RecordState::Done, PATIENCE).await;
    let (_, labels) = &lot.gmail_state().await[&msgid];
    assert!(!labels.contains(&"\\Inbox".to_owned()));
    running.stop().await;
}

// --- SYNC-06, S30 ---

/// The sending of what waits in `bench`'s store, in a child ([`child`])
/// killed right after its `kill`th step is committed.
pub(crate) fn killed_after(bench: &Bench<'_>, kill: u64) {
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

/// The child the test below starts: sends what waits, its process killed
/// (SIGKILL) right after the `OWL_SEND_KILL`th step is committed.
#[test]
#[ignore = "started by the tests of this file"]
fn child() {
    let Some(store) = std::env::var_os("OWL_SEND_STORE") else {
        return;
    };
    let addr = std::env::var("OWL_SEND_PROXY").unwrap().parse().unwrap();
    let step: u64 = std::env::var("OWL_SEND_KILL").unwrap().parse().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = owl_store::Store::open(
            std::path::Path::new(&store),
            &account(),
            owl_store::Options { reserve: 1_000_000 },
        )
        .unwrap();
        let storage = StoreThread::spawn(store);
        owl_store::faults::arm(
            owl_store::Step::GestureStep,
            owl_store::faults::Fault::Kill,
            step,
        );
        let mut session = owl_imap::connect_gestures(
            &server(addr),
            &credentials(),
            &Wire::default(),
            &Owned::default(),
        )
        .await
        .unwrap();
        let _ = Sender::new(&storage).send(&mut session).await;
    });
    println!("not killed");
}

/// The gestures a test's process sends, its store on a thread for the
/// time of each.
pub(crate) async fn with_store<T: Send + 'static>(
    bench: &Bench<'_>,
    job: impl FnOnce(&mut owl_store::Store) -> T + Send + 'static,
) -> T {
    let storage = StoreThread::spawn(bench.open());
    storage.run(job).await.unwrap()
}

/// Lire et ranger on 600 messages (two chunks of 500 for each of its two
/// steps), then its undo, the sending killed after each step in turn: at
/// the next start every record ends done, once: only the steps left are
/// sent, and the server holds each message once, where it belongs.
fn kills_at_each_step(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    lot.seed(6, 600);
    runtime.block_on(lot.copy());
    let messages: Vec<LocalId> = (1..=600).map(|n| lot.local(6, n)).collect();
    let Lot { bench, storage, .. } = lot;
    drop(storage);
    let steps = |commands: &[Command]| {
        commands
            .iter()
            .filter(|c| matches!(c.verb.as_str(), "UID STORE" | "UID MOVE"))
            .count()
    };
    for kill in 1..=4u64 {
        for undo in [false, true] {
            let id = runtime.block_on(with_store(&bench, {
                let messages = messages.clone();
                move |s| {
                    if undo {
                        match s.undo(&Who::user(), &user_rights()).unwrap().how {
                            owl_store::UndoneHow::Reversed(id) => id,
                            other => panic!("{other:?}"),
                        }
                    } else {
                        s.record(
                            &Who::user(),
                            &Gesture::on_messages(GestureKind::Archive, messages),
                            &user_rights(),
                            &mut Pace::new(),
                            Instant::now(),
                        )
                        .unwrap()
                        .id
                    }
                }
            }));
            let before = bench.proxy.commands().len();
            killed_after(&bench, kill);
            let killed = steps(&bench.proxy.commands()[before..]);
            assert_eq!(killed as u64, kill, "undo {undo}");

            let resumed = bench.proxy.commands().len();
            runtime.block_on(async {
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
                let record = storage
                    .run(move |s| s.record_of(id))
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                assert_eq!(record.state, RecordState::Done, "kill {kill}, undo {undo}");
                assert_eq!(
                    targets(&record, TargetState::Done),
                    600,
                    "kill {kill}, undo {undo}"
                );
            });
            let after = steps(&bench.proxy.commands()[resumed..]);
            assert_eq!(
                after as u64,
                4 - kill,
                "kill {kill}, undo {undo}: a step sent twice"
            );
            // On the server: each message once, where the record put it.
            match kind {
                Kind::Gmail => {
                    let state = runtime.block_on(async {
                        let mut session = owl_imap::connect(
                            &server(bench.proxy.addr()),
                            &credentials(),
                            &Wire::default(),
                        )
                        .await
                        .unwrap();
                        session.examine(Locale::French.all_mail()).await.unwrap();
                        session
                            .uid_fetch("1:*", &[Item::Flags, Item::GmLabels], None)
                            .await
                            .unwrap()
                    });
                    assert_eq!(state.len(), 600);
                    for f in state {
                        let labels = f.gm_labels.unwrap_or_default();
                        let flags = f.flags.unwrap_or_default();
                        assert_eq!(labels.contains(&"\\Inbox".to_owned()), undo);
                        assert_eq!(flags.contains(&"\\Seen".to_owned()), !undo);
                    }
                }
                _ => {
                    let (inbox, archive) = (
                        bench.dovecot.uids("INBOX").len(),
                        bench.dovecot.uids("Archive").len(),
                    );
                    assert_eq!((inbox, archive), if undo { (600, 0) } else { (0, 600) });
                }
            }
        }
    }
}

#[test]
fn sync_06_a_kill_at_each_step_ends_done_once_on_gmail() {
    kills_at_each_step(Kind::Gmail);
}

#[test]
fn sync_06_a_kill_at_each_step_ends_done_once_on_a_plain_server() {
    kills_at_each_step(Kind::Plain);
}
