//! The gesture requests through the link (triage.md, section 12; ticket
//! 6.8): a gesture on conversations, with the labels the background
//! process names; an opening; Annuler in words; "Réessayer" and "Laisser";
//! the "do" right set and held; the `gesture` events; an unknown field
//! still ignored. A `window` and an `mcp` hello side by side.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Instant;

use owl_link::{
    AccountRights, CallError, Client, DoneAnswer, Event, GestureEvent, GestureRequest, Problem,
    RecordState, Request, ServerLine, SettingsRequest,
};
use owl_store::{Options, Outcome, Pace, Rights, Store, TargetResult, Who};
use owl_types::{
    Actor, AgentName, AgentsDo, ConversationId, Gesture, GestureKind, LocalId, Origin,
};

use crate::common::{Bench, Setting, WAIT, id};

fn travail(agents_do: &'static str) -> Setting<'static> {
    Setting {
        id: "travail",
        name: "Travail",
        agents_read: "all",
        agents_do,
    }
}

/// Each seeded message's conversation, as the store keys it.
fn conversations(bench: &Bench) -> Vec<ConversationId> {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.prepare("SELECT coalesce(thread, -id) FROM messages ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|key| ConversationId::from_key(key.unwrap()))
        .collect()
}

/// A record's label, as the journal keeps it.
fn label_of(bench: &Bench, record: i64) -> Option<String> {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row(
        "SELECT json_extract(args, '$.label') FROM journal WHERE id = ?1",
        [record],
        |r| r.get(0),
    )
    .unwrap()
}

async fn refused(client: &Client, request: Request) -> Problem {
    match client.call(request).await {
        Err(CallError::Answer(problem)) => problem,
        other => panic!("not refused: {other:?}"),
    }
}

/// The next `gesture` event, within the test's patience.
async fn gesture_event(client: &Client) -> GestureEvent {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, client.next_event()).await {
            Ok(Some(Event::Gesture(event))) => return *event,
            Ok(Some(_)) => continue,
            Ok(None) => panic!("the link ended"),
            Err(_) => panic!("no gesture event in time"),
        }
    }
}

fn secretaire() -> Actor {
    Actor::Agent(AgentName::new("secretaire").unwrap())
}

fn set_agents_do(agents_do: Option<AgentsDo>, archive_folder: Option<&str>) -> Request {
    Request::Settings(SettingsRequest::SetAccount {
        account: id("travail"),
        name: None,
        colour: None,
        presence: None,
        set_apart_secrets: None,
        set_apart_confidential: None,
        agents_do,
        archive_folder: archive_folder.map(str::to_owned),
        display_name: None,
        signature: None,
        imap: None,
        smtp: None,
        smtp_tls: None,
        user: None,
        addresses: None,
    })
}

#[tokio::test(flavor = "current_thread")]
async fn each_gesture_request_through_the_link() {
    let mut bench = Bench::new();
    bench.configure(&[travail("read")]);
    bench.seed("travail", 4);
    let c = conversations(&bench);
    let daemon = bench.start().await;
    let window = daemon.connect(Origin::Window, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    window.subscribe(id("travail"), 0).await.unwrap();

    // Lu, on a conversation: recorded, waiting, its event naming the user.
    let read = window
        .gesture(
            id("travail"),
            Gesture::on(GestureKind::MarkRead, vec![c[0]]),
        )
        .await
        .unwrap();
    assert_eq!(
        (read.state, read.conversations, read.messages),
        (Some(RecordState::Waiting), 1, 1)
    );
    let event = gesture_event(&window).await;
    assert_eq!(
        (event.record, event.kind, &event.who, event.state),
        (
            read.journal,
            GestureKind::MarkRead,
            &Actor::User,
            RecordState::Waiting
        )
    );
    assert_eq!(
        (event.conversations, event.done, event.moot, event.refused),
        (1, 0, 0, 0)
    );

    // Plus tard: the background process names the day's label, in the
    // account's language at first use (here the user's: English), and
    // keeps the name in the configuration.
    let until = tomorrow_at_nine();
    let later = window
        .gesture(
            id("travail"),
            Gesture::on(GestureKind::Later, vec![c[1]])
                .until(until)
                .with_label("anything"),
        )
        .await
        .unwrap();
    let day = day_of(until);
    assert_eq!(
        label_of(&bench, later.journal).as_deref(),
        Some(format!("Later/{day}").as_str())
    );
    let config = std::fs::read_to_string(bench.paths.config_file()).unwrap();
    assert!(config.contains("later-label = \"Later\""), "{config}");

    // An agent with "read" only is refused, in words naming the setting.
    let mark = || Gesture::on(GestureKind::MarkImportant, vec![c[2]]);
    let Err(CallError::Answer(problem)) = agent.gesture(id("travail"), mark()).await else {
        panic!("an agent marked without the right");
    };
    assert_eq!(problem.code, "not_allowed");
    assert!(problem.words.contains("\"Aussi ranger"), "{problem}");
    // Refused, it named nothing: the configuration is not written.
    let config = std::fs::read_to_string(bench.paths.config_file()).unwrap();
    assert!(!config.contains("important-label"), "{config}");

    // The user gives the "do" right; an agent cannot.
    let problem = refused(&agent, set_agents_do(Some(AgentsDo::Tidy), None)).await;
    assert_eq!(problem.code, "not_allowed");
    let rights: AccountRights = window
        .typed(set_agents_do(Some(AgentsDo::Tidy), None))
        .await
        .unwrap();
    assert_eq!(rights.agents_do, AgentsDo::Tidy);
    let config = std::fs::read_to_string(bench.paths.config_file()).unwrap();
    assert!(config.contains("agents-do = \"tidy\""), "{config}");
    // Drafts are a right between the two (writing.md section 7); Gmail
    // has no archive folder.
    for right in [AgentsDo::Drafts, AgentsDo::Tidy] {
        let rights: AccountRights = window
            .typed(set_agents_do(Some(right), None))
            .await
            .unwrap();
        assert_eq!(rights.agents_do, right);
    }
    let problem = refused(&window, set_agents_do(None, Some("Archives"))).await;
    assert_eq!(problem.code, "bad_setting");

    // Now the agent marks: the mark's label named, its event naming it.
    let marked = agent.gesture(id("travail"), mark()).await.unwrap();
    assert_eq!(
        label_of(&bench, marked.journal).as_deref(),
        Some("Marked important")
    );
    let event = loop {
        let event = gesture_event(&window).await;
        if event.record == marked.journal {
            break event;
        }
    };
    assert_eq!(
        (event.kind, &event.who, event.state),
        (
            GestureKind::MarkImportant,
            &secretaire(),
            RecordState::Waiting
        )
    );
    // Never the Trash nor Spam, nor an opening, nor a retry, for an agent.
    let trash = Gesture::on(GestureKind::Trash, vec![c[3]]);
    let Err(CallError::Answer(problem)) = agent.gesture(id("travail"), trash).await else {
        panic!("an agent trashed");
    };
    assert_eq!(problem.code, "never_for_agents");
    let untrash = Gesture::on(GestureKind::Untrash, vec![c[3]]);
    let Err(CallError::Answer(problem)) = agent.gesture(id("travail"), untrash).await else {
        panic!("an agent took mail out of the Trash");
    };
    assert_eq!(problem.code, "never_for_agents");
    // Nor Spam's two gestures (spam.md, section 6).
    for kind in [GestureKind::Spam, GestureKind::NotSpam] {
        let gesture = Gesture::on(kind, vec![c[3]]);
        let Err(CallError::Answer(problem)) = agent.gesture(id("travail"), gesture).await else {
            panic!("an agent's {kind:?} recorded");
        };
        assert_eq!(problem.code, "never_for_agents");
    }
    let Err(CallError::Answer(problem)) = agent.opened(id("travail"), c[3], false).await else {
        panic!("an agent opened");
    };
    assert_eq!(problem.code, "not_allowed");
    let Err(CallError::Answer(problem)) = agent.retry(id("travail"), read.journal).await else {
        panic!("an agent sent again");
    };
    assert_eq!(problem.code, "not_allowed");

    // The window opens a conversation: read, and Annuler skips it.
    let opened = window.opened(id("travail"), c[3], false).await.unwrap();
    assert_eq!(opened.state, Some(RecordState::Waiting));
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(
        (undone.undone, undone.words.as_str()),
        (
            marked.journal,
            "Undone: 1 conversation marked as important by secretaire"
        )
    );
    assert_eq!(
        (undone.kind, undone.by, undone.conversations),
        (Some(GestureKind::MarkImportant), Some(secretaire()), 1)
    );

    // Réessayer and Laisser need a refused record.
    let problem = refused(
        &window,
        Request::Gesture(GestureRequest::Retry {
            account: id("travail"),
            record: read.journal,
        }),
    )
    .await;
    assert_eq!(problem.code, "not_refused");
    let problem = refused(
        &window,
        Request::Gesture(GestureRequest::Drop {
            account: id("travail"),
            record: 999,
        }),
    )
    .await;
    assert_eq!(
        (problem.code.as_str(), problem.words.as_str()),
        ("no_such_record", "There is no gesture 999 in Travail.")
    );

    // Protocol 1: a field this version does not know is ignored.
    let mut raw = UnixStream::connect(bench.paths.socket()).unwrap();
    raw.write_all(
        format!(
            "{{\"hello\": {{\"protocol\": 1, \"client\": \"window\", \"theme\": \"dark\"}}}}\n\
             {{\"id\": 1, \"req\": \"gesture\", \"account\": \"travail\", \"batch\": 7, \
             \"gesture\": {{\"kind\": \"mark_unread\", \"conversations\": [\"{}\"], \
             \"toast\": false}}}}\n",
            c[0]
        )
        .as_bytes(),
    )
    .unwrap();
    let mut lines = BufReader::new(raw).lines();
    let welcome = lines.next().unwrap().unwrap();
    assert!(
        matches!(
            ServerLine::parse(&welcome),
            Ok(Some(ServerLine::Welcome(_)))
        ),
        "{welcome}"
    );
    let answer = lines.next().unwrap().unwrap();
    let Ok(Some(ServerLine::Answer(answer))) = ServerLine::parse(&answer) else {
        panic!("{answer}");
    };
    assert!(answer.outcome.is_ok(), "{answer:?}");
}

/// Records the server refused before this start (the sender's settle,
/// through the store): "Réessayer" puts one back to waiting, Annuler then
/// cancels it, "Laisser" leaves the other; each change an event, in order.
#[tokio::test(flavor = "current_thread")]
async fn a_refused_record_is_retried_undone_and_left_through_the_link() {
    let mut bench = Bench::new();
    bench.configure(&[travail("read")]);
    bench.seed("travail", 2);
    let (first, second) = {
        let mut store = Store::open(
            &bench.store_dir("travail"),
            &id("travail"),
            Options::default(),
        )
        .unwrap();
        let rights = Rights {
            account: "Travail",
            agents_on: true,
            agents_do: AgentsDo::Read,
            agents_read: &owl_store::Audience::User,
        };
        let mut refuse = |message: i64| {
            let recorded = store
                .record(
                    &Who::user(),
                    &Gesture::on_messages(GestureKind::Archive, vec![LocalId(message)]),
                    &rights,
                    &mut Pace::new(),
                    Instant::now(),
                )
                .unwrap();
            store.begin(recorded.id).unwrap().unwrap();
            store
                .settle(
                    recorded.id,
                    &[Outcome {
                        message: LocalId(message),
                        result: TargetResult::Refused("[CANNOT] Not now".to_owned()),
                        sent_to: None,
                        modseq: None,
                    }],
                )
                .unwrap();
            recorded.id.0
        };
        (refuse(1), refuse(2))
    };
    let daemon = bench.start().await;
    let window = daemon.connect(Origin::Window, None).await;
    window.subscribe(id("travail"), 0).await.unwrap();

    let again: DoneAnswer = window.retry(id("travail"), first).await.unwrap();
    assert_eq!(
        again.words,
        "The gesture waits to be sent again to Travail."
    );
    let event = gesture_event(&window).await;
    assert_eq!(
        (event.record, event.state, event.refused, event.words),
        (first, RecordState::Waiting, 0, None)
    );
    // Annuler: the last record not undone is the second, refused, then
    // the first, waiting again: cancelled, nothing reaches the server.
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(undone.undone, second);
    let event = gesture_event(&window).await;
    assert_eq!((event.record, event.state), (second, RecordState::Undone));
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(undone.undone, first);
    let event = gesture_event(&window).await;
    assert_eq!((event.record, event.state), (first, RecordState::Cancelled));

    // A refused record left is no longer sent again.
    let third = {
        let answer = window
            .gesture(
                id("travail"),
                Gesture::on_messages(GestureKind::MarkRead, vec![LocalId(1)]),
            )
            .await
            .unwrap();
        answer.journal
    };
    let event = gesture_event(&window).await;
    assert_eq!((event.record, event.state), (third, RecordState::Waiting));
    let problem = refused(
        &window,
        Request::Gesture(GestureRequest::Drop {
            account: id("travail"),
            record: third,
        }),
    )
    .await;
    assert_eq!(problem.code, "not_refused");
    daemon.stop().await;
}

/// Tomorrow at 9:00 UTC, in seconds: ahead whenever the test runs.
fn tomorrow_at_nine() -> i64 {
    let today = chrono::Utc::now().timestamp().div_euclid(86_400);
    (today + 1) * 86_400 + 9 * 3_600
}

/// The day `at` falls on, here (the tests run with `TZ=UTC`).
fn day_of(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .unwrap()
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%d")
        .to_string()
}

/// The state a record is in, as the journal keeps it.
fn state_of(bench: &Bench, account: &str, record: i64) -> String {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row("SELECT state FROM journal WHERE id = ?1", [record], |r| {
        r.get(0)
    })
    .unwrap()
}

/// A right taken back stops what it allowed: in that account, the agents'
/// records not yet sent are cancelled, as "Tout couper" does; the user's
/// stay, and so do the agents' in another account.
#[tokio::test(flavor = "current_thread")]
async fn taking_a_right_back_cancels_the_agents_waiting_records() {
    let mut bench = Bench::new();
    let perso = Setting {
        id: "perso",
        name: "Perso",
        agents_read: "all",
        agents_do: "tidy",
    };
    bench.configure(&[travail("tidy"), perso]);
    bench.seed("travail", 3);
    bench.seed("perso", 1);
    let c = conversations(&bench);
    let daemon = bench.start().await;
    let window = daemon.connect(Origin::Window, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    let archive = |at: usize| Gesture::on(GestureKind::Archive, vec![c[at]]);
    let users = window
        .gesture(
            id("travail"),
            Gesture::on(GestureKind::MarkRead, vec![c[1]]),
        )
        .await
        .unwrap()
        .journal;
    let agents = agent
        .gesture(id("travail"), archive(0))
        .await
        .unwrap()
        .journal;
    let elsewhere = agent
        .gesture(
            id("perso"),
            Gesture::on_messages(GestureKind::MarkRead, vec![LocalId(1)]),
        )
        .await
        .unwrap()
        .journal;

    // "Do" from tidy back to read.
    let _: AccountRights = window
        .typed(set_agents_do(Some(AgentsDo::Read), None))
        .await
        .unwrap();
    assert_eq!(state_of(&bench, "travail", agents), "cancelled");
    assert_eq!(state_of(&bench, "travail", users), "waiting");
    assert_eq!(state_of(&bench, "perso", elsewhere), "waiting");

    // "Read" to nothing, the "do" right given back first.
    let _: AccountRights = window
        .typed(set_agents_do(Some(AgentsDo::Tidy), None))
        .await
        .unwrap();
    let again = agent
        .gesture(id("travail"), archive(2))
        .await
        .unwrap()
        .journal;
    let _: owl_link::AgentsRightsAnswer = window
        .typed(Request::Settings(SettingsRequest::SetAgentsRights {
            account: "travail".to_owned(),
            read: owl_types::AgentsRead::Nothing,
        }))
        .await
        .unwrap();
    assert_eq!(state_of(&bench, "travail", again), "cancelled");
    assert_eq!(state_of(&bench, "travail", users), "waiting");
    assert_eq!(state_of(&bench, "perso", elsewhere), "waiting");
    daemon.stop().await;
}
