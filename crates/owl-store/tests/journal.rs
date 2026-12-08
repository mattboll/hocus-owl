//! The journal of gestures (foundations.md, section 6, "Tested by"): undo
//! exact, a change in between kept, a waiting record cancelled without
//! trace, a writer killed between record and apply resumed once, agents'
//! refusals in plain words naming the setting.

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use owl_bench::Helper;
use owl_store::faults::{Fault, arm};
use owl_store::{
    Audience, ChangeKind, GestureError, Outcome, Pace, Reader, RecordId, RecordState, Refusal,
    Rights, Step, Store, TargetResult, TargetState, UndoneHow, View, Who,
};
use owl_types::{Actor, AgentName, AgentsDo, AgentsRead, Gesture, GestureKind, LocalId, Origin};

use crate::common::{Bench, account};

fn user() -> Who {
    Who {
        actor: Actor::User,
        origin: Origin::Window,
    }
}

fn agent(name: &str) -> Who {
    Who {
        actor: Actor::Agent(AgentName::new(name).unwrap()),
        origin: Origin::Mcp,
    }
}

/// Agents read everything in the account.
pub const READ_ALL: Audience = Audience::Agent {
    read: AgentsRead::All,
    mask: 0,
    senders: Vec::new(),
};

pub const TIDY: Rights<'static> = Rights {
    account: "Travail",
    agents_on: true,
    agents_do: AgentsDo::Tidy,
    agents_read: &READ_ALL,
};

fn gesture(kind: GestureKind, messages: &[i64]) -> Gesture {
    Gesture::on_messages(kind, messages.iter().map(|m| LocalId(*m)).collect())
}

/// The sender's work, as the server took it: the record out, then every
/// target done.
pub fn send(store: &mut Store, id: RecordId) {
    let record = store.begin(id).unwrap().expect("the record is waiting");
    let outcomes: Vec<Outcome> = record
        .targets
        .iter()
        .filter(|t| t.state == TargetState::Waiting)
        .map(|t| Outcome {
            message: t.message,
            result: TargetResult::Done,
            sent_to: None,
            modseq: None,
        })
        .collect();
    store.settle(id, &outcomes).unwrap().unwrap();
}

/// Messages as the server would have said them, one conversation each:
/// rows only, as the journal reads no blob. Their ids are 1, 2, …
fn seed(bench: &Bench, states: &[View]) {
    let sql = bench.sql();
    for (i, view) in states.iter().enumerate() {
        let n = i as i64 + 1;
        sql.execute(
            "INSERT INTO messages (id, gm_msgid, gm_thrid, blob, size, internal_date, date_source, flags)
             VALUES (?1, ?2, ?2, 'none', 1, 1700000000, 'internal', ?3)",
            rusqlite::params![n, 1_000 + n, if view.seen { "\\Seen" } else { "" }],
        )
        .unwrap();
        if view.inbox {
            sql.execute(
                "INSERT INTO labels (message, label) VALUES (?1, '\\Inbox')",
                [n],
            )
            .unwrap();
        }
    }
}

/// "The phone" changes a message on the server, as the sync will write it.
fn phone(bench: &Bench, message: i64, view: View) {
    let sql = bench.sql();
    sql.execute(
        "UPDATE messages SET flags = ?2 WHERE id = ?1",
        rusqlite::params![message, if view.seen { "\\Seen" } else { "" }],
    )
    .unwrap();
    sql.execute(
        "DELETE FROM labels WHERE message = ?1 AND label = '\\Inbox'",
        [message],
    )
    .unwrap();
    if view.inbox {
        sql.execute(
            "INSERT INTO labels (message, label) VALUES (?1, '\\Inbox')",
            [message],
        )
        .unwrap();
    }
}

const INBOX_READ: View = View {
    seen: true,
    inbox: true,
    trashed: false,
    spam: false,
    pending: None,
};
const INBOX_UNREAD: View = View {
    seen: false,
    ..INBOX_READ
};
const ARCHIVED_READ: View = View {
    inbox: false,
    ..INBOX_READ
};

/// What readers show of messages 1 to `n`, where their gestures are
/// aside.
fn views(store: &Store, n: i64) -> Vec<View> {
    (1..=n)
        .map(|m| View {
            pending: None,
            ..store.view(LocalId(m)).unwrap().unwrap()
        })
        .collect()
}

fn record(
    store: &mut Store,
    who: &Who,
    kind: GestureKind,
    messages: &[i64],
) -> owl_store::RecordId {
    store
        .record(
            who,
            &gesture(kind, messages),
            &TIDY,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .id
}

#[test]
fn archive_then_undo_puts_back_exactly_what_it_changed() {
    let bench = Bench::new();
    let mut store = bench.open();
    // The third is archived already: archiving it again must not
    // unarchive it on undo.
    seed(&bench, &[INBOX_READ, INBOX_UNREAD, ARCHIVED_READ]);
    let before = views(&store, 3);

    let archive = record(
        &mut store,
        &agent("secretaire"),
        GestureKind::Archive,
        &[1, 2, 3],
    );
    assert!(views(&store, 3).iter().all(|v| !v.inbox));
    // Readers see it at once, before anything is sent.
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    assert!(!reader.view(LocalId(1)).unwrap().unwrap().inbox);
    send(&mut store, archive);
    assert!(store.waiting().unwrap().is_empty());

    let undone = store.undo(&user(), &TIDY).unwrap();
    assert_eq!(undone.record, archive);
    assert_eq!(
        undone.to_string(),
        "Undone: 3 conversations read and archived by secretaire"
    );
    let UndoneHow::Reversed(back) = undone.how else {
        panic!("a done record is undone by a new one: {:?}", undone.how);
    };
    assert_eq!(views(&store, 3), before);
    let back = store.record_of(back).unwrap().unwrap();
    assert_eq!(back.kind, GestureKind::MoveToInbox);
    assert_eq!(
        back.messages,
        [LocalId(1), LocalId(2)],
        "only where it changed"
    );
    assert_eq!(back.who, user());
    assert_eq!(back.undoes, Some(archive));
    assert_eq!(back.state, RecordState::Waiting);
    assert_eq!(
        store.record_of(archive).unwrap().unwrap().state,
        RecordState::Undone
    );
    // Once the server took the undo, its state is the one before.
    send(&mut store, back.id);
    assert_eq!(views(&store, 3), before);
    drop(store);
    let flags: Vec<String> = {
        let sql = bench.sql();
        let mut s = sql
            .prepare("SELECT flags FROM messages ORDER BY id")
            .unwrap();
        s.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(flags, ["\\Seen", "", "\\Seen"]);

    // The next Annuler goes further back; it never redoes.
    let mut store = bench.open();
    let refused = store.undo(&user(), &TIDY).unwrap_err();
    let GestureError::Refused(refusal) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(refusal.code(), "nothing_to_undo");
    assert_eq!(refusal.to_string(), "Nothing to undo in Travail.");
}

#[test]
fn a_change_in_between_survives_the_undo() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed(&bench, &[INBOX_READ, INBOX_READ]);
    let archive = record(&mut store, &user(), GestureKind::Archive, &[1, 2]);
    send(&mut store, archive);
    // The phone marks the first unread, and puts the second back in the
    // inbox itself.
    phone(
        &bench,
        1,
        View {
            seen: false,
            ..ARCHIVED_READ
        },
    );
    phone(&bench, 2, INBOX_READ);

    let undone = store.undo(&user(), &TIDY).unwrap();
    assert_eq!(
        undone.to_string(),
        "Undone: 2 conversations read and archived"
    );
    let UndoneHow::Reversed(back) = undone.how else {
        panic!("{:?}", undone.how);
    };
    assert_eq!(
        store.record_of(back).unwrap().unwrap().messages,
        [LocalId(1)],
        "the second is in the inbox already: nothing to send for it"
    );
    assert_eq!(views(&store, 2), [INBOX_UNREAD, INBOX_READ], "unread kept");
}

#[test]
fn an_undone_waiting_record_leaves_nothing_to_send() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed(&bench, &[INBOX_UNREAD, INBOX_UNREAD]);
    let before = views(&store, 2);
    let seq = store.last_seq().unwrap();

    let read = record(
        &mut store,
        &agent("secretaire"),
        GestureKind::MarkRead,
        &[1, 2],
    );
    assert_eq!(store.waiting().unwrap(), [read]);
    assert!(views(&store, 2).iter().all(|v| v.seen));

    let undone = store.undo(&user(), &TIDY).unwrap();
    assert_eq!(undone.how, UndoneHow::Cancelled);
    assert_eq!(
        undone.to_string(),
        "Undone: 2 conversations marked as read by secretaire"
    );
    assert!(store.waiting().unwrap().is_empty(), "nothing left to send");
    assert_eq!(views(&store, 2), before);
    assert_eq!(
        store.record_of(read).unwrap().unwrap().state,
        RecordState::Cancelled,
        "cancelled, not undone: nothing of it reached the server"
    );
    let journal: i64 = bench
        .sql()
        .query_row("SELECT count(*) FROM journal", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal, 1, "a cancel adds no record");
    // Readers are told twice: shown, then taken back.
    let feed: Vec<ChangeKind> = store
        .changes_since(seq, 100)
        .unwrap()
        .into_iter()
        .map(|c| c.what)
        .collect();
    assert_eq!(
        feed,
        [
            ChangeKind::Gesture,
            ChangeKind::Gesture,
            ChangeKind::Cancelled,
            ChangeKind::Cancelled
        ]
    );
}

/// A notification's Annuler (daily-use.md, section 1.4) undoes the record
/// it names, not the latest; once undone, nothing more.
#[test]
fn the_record_named_is_undone_not_the_latest() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed(&bench, &[INBOX_UNREAD, INBOX_UNREAD]);
    let archived = record(&mut store, &user(), GestureKind::Archive, &[1]);
    send(&mut store, archived);
    let read = record(&mut store, &user(), GestureKind::MarkRead, &[2]);

    let undone = store.undo_record(&user(), &TIDY, archived).unwrap();
    assert_eq!(undone.record, archived);
    assert!(matches!(undone.how, UndoneHow::Reversed(_)));
    assert_eq!(
        views(&store, 2),
        [INBOX_UNREAD, INBOX_READ],
        "the read kept"
    );
    let again = store.undo_record(&user(), &TIDY, archived).unwrap_err();
    assert!(
        matches!(again, GestureError::Refused(Refusal::NothingToUndo { .. })),
        "{again:?}"
    );
    // Annuler without a name still takes the latest.
    assert_eq!(store.undo(&user(), &TIDY).unwrap().record, read);
}

/// The child [`a_writer_killed_between_record_and_apply_resumes_once`]
/// starts and kills: records one gesture, killed right after its record's
/// commit.
#[test]
#[ignore = "started by the tests of this file"]
fn gesturer() {
    let Some(dir) = std::env::var_os("OWL_STORE_DIR") else {
        return;
    };
    let mut store = Store::open(
        std::path::Path::new(&dir),
        &account(&std::env::var("OWL_STORE_ACCOUNT").unwrap()),
        owl_store::Options::default(),
    )
    .unwrap();
    arm(Step::GestureRecorded, Fault::Kill, 1);
    record(
        &mut store,
        &agent("secretaire"),
        GestureKind::Archive,
        &[1, 2],
    );
}

#[test]
fn a_writer_killed_between_record_and_apply_resumes_once() {
    let bench = Bench::new();
    drop(bench.open());
    seed(&bench, &[INBOX_READ, INBOX_READ]);
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["journal::gesturer", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(bench.sandbox.vars())
        .env("OWL_STORE_DIR", &bench.dir)
        .env("OWL_STORE_ACCOUNT", bench.account.as_str())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = Helper::spawn("gesturer", command);
    let status = child.child().wait().unwrap();
    assert_eq!(status.signal(), Some(9), "the writer was not killed");

    let state: String = bench
        .sql()
        .query_row("SELECT state FROM journal", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        state, "recorded",
        "killed after the record, before the view"
    );

    let changes_of_record = || -> i64 {
        bench
            .sql()
            .query_row(
                "SELECT count(*) FROM changes WHERE journal IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(changes_of_record(), 0);
    let store = bench.open();
    assert_eq!(store.recovered().records_resumed, 1);
    let id = store.waiting().unwrap();
    assert_eq!(id.len(), 1);
    assert_eq!(
        store.record_of(id[0]).unwrap().unwrap().state,
        RecordState::Waiting
    );
    assert!(views(&store, 2).iter().all(|v| !v.inbox));
    assert_eq!(changes_of_record(), 2, "one change a message");
    drop(store);

    let store = bench.open();
    assert_eq!(store.recovered().records_resumed, 0, "resumed once");
    assert_eq!(changes_of_record(), 2, "nothing applied twice");
    assert_eq!(store.waiting().unwrap().len(), 1);
}

fn refusal(result: Result<owl_store::Recorded, GestureError>) -> Refusal {
    match result {
        Err(GestureError::Refused(r)) => r,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn agents_are_refused_in_plain_words_naming_the_setting() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed(&bench, &[INBOX_READ; 201]);
    let all: Vec<i64> = (1..=201).collect();
    let secretaire = agent("secretaire");
    let now = Instant::now();
    let mut pace = Pace::new();

    let read_only = Rights {
        account: "Perso",
        agents_do: AgentsDo::Read,
        ..TIDY
    };
    let r = refusal(store.record(
        &secretaire,
        &gesture(GestureKind::Archive, &[1]),
        &read_only,
        &mut pace,
        now,
    ));
    assert_eq!(r.code(), "not_allowed");
    assert_eq!(
        r.to_string(),
        "In \"Perso\", the user allows agents to read only; tidying needs \"Aussi ranger…\" in \
         the account's settings."
    );
    let drafts = Rights {
        agents_do: AgentsDo::Drafts,
        ..read_only
    };
    let r = refusal(store.record(
        &secretaire,
        &gesture(GestureKind::MarkRead, &[1]),
        &drafts,
        &mut pace,
        now,
    ));
    assert!(
        r.to_string()
            .contains("read and prepare drafts only; tidying needs \"Aussi ranger…\""),
        "{r}"
    );
    let off = Rights {
        agents_on: false,
        ..TIDY
    };
    let r = refusal(store.record(
        &secretaire,
        &gesture(GestureKind::Archive, &[1]),
        &off,
        &mut pace,
        now,
    ));
    assert_eq!(r.code(), "agents_off");
    assert!(r.to_string().contains("\"Les agents (MCP)\""), "{r}");

    let r = refusal(store.record(
        &secretaire,
        &gesture(GestureKind::Archive, &all),
        &TIDY,
        &mut pace,
        now,
    ));
    assert_eq!(r.code(), "too_many");
    assert_eq!(
        r.to_string(),
        "Too many at once: at most 200 conversations a gesture; this one has 201."
    );
    // Nothing refused was recorded.
    assert!(store.waiting().unwrap().is_empty());
    // The user has no such limit.
    store
        .record(
            &user(),
            &gesture(GestureKind::Archive, &all),
            &off,
            &mut pace,
            now,
        )
        .unwrap();
}

#[test]
fn an_agent_acts_on_at_most_600_conversations_a_minute() {
    let bench = Bench::new();
    let mut store = bench.open();
    seed(&bench, &[INBOX_READ; 200]);
    let all: Vec<i64> = (1..=200).collect();
    let mut pace = Pace::new();
    let start = Instant::now();
    let at = |s: u64| start + Duration::from_secs(s);
    let mut archive =
        |who: &Who, kind, now| store.record(who, &gesture(kind, &all), &TIDY, &mut pace, now);
    let secretaire = agent("secretaire");
    archive(&secretaire, GestureKind::Archive, at(0)).unwrap();
    archive(&secretaire, GestureKind::MoveToInbox, at(10)).unwrap();
    archive(&secretaire, GestureKind::Archive, at(20)).unwrap();
    let r = refusal(archive(&secretaire, GestureKind::MoveToInbox, at(30)));
    assert_eq!(r.code(), "too_fast");
    assert!(r.to_string().contains("at most 600"), "{r}");
    // Another agent has its own minute.
    archive(&agent("tri"), GestureKind::MoveToInbox, at(30)).unwrap();
    // A minute after the first, room for one more.
    archive(&secretaire, GestureKind::Archive, at(60)).unwrap();
}
