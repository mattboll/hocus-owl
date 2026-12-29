//! The socket served: changes pushed to subscribers, two clients in one
//! journal, and SIGTERM in the middle of gestures.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use owl_link::{CallError, Event, ServerLine};
use owl_types::{Gesture, GestureKind, LocalId, Origin};
use rustix::process::Signal;
use tokio::time::timeout;

use crate::common::{Bench, Setting, account, id};

fn gesture(kind: GestureKind, messages: &[i64]) -> Gesture {
    Gesture::on_messages(kind, messages.iter().copied().map(LocalId).collect())
}

/// The push follows each commit (foundations.md: within 100 ms, no
/// polling). The delay is printed, not asserted: a bound on the wall clock
/// fails by chance on a loaded machine, and no timer stands between a
/// gesture's commit and its push (`follow` holds only a copy's changes).
#[tokio::test(flavor = "current_thread")]
async fn a_subscriber_is_woken_by_each_commit() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 5);
    let daemon = bench.start().await;
    let reader = daemon.connect(Origin::Window, None).await;
    let writer = daemon.connect(Origin::Window, None).await;
    let from = reader.subscribe(id("travail"), 0).await.unwrap().seq;
    // Told at once where the feed is: five messages stored.
    let Some(Event::Changed { seq, .. }) = timeout(Duration::from_secs(5), changed(&reader))
        .await
        .unwrap()
    else {
        panic!("no event");
    };
    assert_eq!(seq, from);

    let mut last = from;
    for (i, kind) in [
        GestureKind::MarkRead,
        GestureKind::Archive,
        GestureKind::MarkUnread,
    ]
    .into_iter()
    .enumerate()
    {
        writer
            .gesture(id("travail"), gesture(kind, &[i as i64 + 1]))
            .await
            .unwrap();
        // The commit is done when the answer comes.
        let committed = Instant::now();
        let event = timeout(Duration::from_secs(5), changed(&reader))
            .await
            .unwrap_or_else(|_| panic!("not woken by gesture {i}"));
        let Some(Event::Changed { account, seq, .. }) = event else {
            panic!("the link ended");
        };
        println!("woken {:?} after gesture {i}", committed.elapsed());
        assert_eq!(account, id("travail"));
        assert!(seq > last, "{seq} after {last}");
        last = seq;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn two_clients_gestures_are_one_journal() {
    let mut bench = Bench::new();
    bench.configure(&[Setting {
        id: "travail",
        name: "Travail",
        agents_read: "all",
        agents_do: "tidy",
    }]);
    bench.seed("travail", 4);
    let daemon = bench.start().await;
    let window = daemon.connect(Origin::Window, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;

    let first = window
        .gesture(id("travail"), gesture(GestureKind::MarkRead, &[1, 2]))
        .await
        .unwrap();
    let second = agent
        .gesture(id("travail"), gesture(GestureKind::Archive, &[3]))
        .await
        .unwrap();
    assert_eq!(second.journal, first.journal + 1);

    // Annuler undoes the last, whoever made it, and names them.
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(
        (undone.undone, undone.words.as_str()),
        (
            second.journal,
            "Undone: 1 conversation read and archived by secretaire"
        )
    );
    let undone = agent.undo(id("travail")).await.unwrap();
    assert_eq!(
        (undone.undone, undone.words.as_str()),
        (first.journal, "Undone: 2 conversations marked as read")
    );
    let Err(CallError::Answer(problem)) = window.undo(id("travail")).await else {
        panic!("undone again");
    };
    assert_eq!(problem.code, "nothing_to_undo");
    assert_eq!(problem.words, "Nothing to undo in Travail.");

    // An MCP server that names no agent is refused at its hello: a line
    // ours cannot write.
    let mut unnamed = UnixStream::connect(bench.paths.socket()).unwrap();
    unnamed
        .write_all(b"{\"hello\": {\"protocol\": 1, \"client\": \"mcp\"}}\n")
        .unwrap();
    let mut line = String::new();
    BufReader::new(unnamed).read_line(&mut line).unwrap();
    let Ok(Some(ServerLine::Refused(problem))) = ServerLine::parse(&line) else {
        panic!("an unnamed agent was let in: {line}");
    };
    assert_eq!(problem.code, "agent_unnamed");
}

/// "Tout couper": an agent's gesture not yet sent is cancelled with the
/// switch; the user's stays.
#[tokio::test(flavor = "current_thread")]
async fn the_kill_switch_cancels_an_agent_s_waiting_gestures() {
    let mut bench = Bench::new();
    bench.configure(&[Setting {
        id: "travail",
        name: "Travail",
        agents_read: "all",
        agents_do: "tidy",
    }]);
    bench.seed("travail", 3);
    let daemon = bench.start().await;
    let window = daemon.connect(Origin::Window, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    let users = window
        .gesture(id("travail"), gesture(GestureKind::MarkRead, &[1]))
        .await
        .unwrap();
    agent
        .gesture(id("travail"), gesture(GestureKind::Archive, &[2]))
        .await
        .unwrap();

    let off = owl_link::Request::Settings(owl_link::SettingsRequest::SetAgents { on: false });
    let _: owl_link::DoneAnswer = window.typed(off).await.unwrap();
    // Annuler finds the user's: the agent's is no longer there to undo.
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(undone.undone, users.journal);
}

#[tokio::test(flavor = "current_thread")]
async fn an_agent_is_held_to_the_account_s_rights() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 2);
    let daemon = bench.start().await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    let Err(CallError::Answer(problem)) = agent
        .gesture(id("travail"), gesture(GestureKind::Archive, &[1]))
        .await
    else {
        panic!("an agent without \"tidy\" archived");
    };
    assert_eq!(problem.code, "not_allowed");
    assert!(problem.words.contains("\"Travail\""), "{problem}");
}

#[tokio::test(flavor = "current_thread")]
async fn sigterm_during_gestures_leaves_each_done_or_not_done() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 20);
    let mut daemon = bench.start().await;
    let client = daemon.connect(Origin::Window, None).await;

    let mut answered = Vec::new();
    let mut n = 0;
    let refusal = loop {
        n += 1;
        let kind = if n % 2 == 0 {
            GestureKind::MarkUnread
        } else {
            GestureKind::MarkRead
        };
        match client
            .gesture(id("travail"), gesture(kind, &[n % 20 + 1]))
            .await
        {
            Ok(recorded) => answered.push(recorded.journal),
            Err(e) => break e,
        }
        if answered.len() == 10 {
            daemon.signal(Signal::TERM);
        }
        assert!(n < 10_000, "the daemon never stopped");
    };
    // Refused as it stopped, or cut off: either is fine.
    match &refusal {
        CallError::Answer(problem) => assert_eq!(problem.code, "stopping"),
        CallError::Link(_) => {}
    }
    let status = daemon.ended().await;
    assert!(status.success(), "{status}\n{}", daemon.log());
    assert!(!bench.paths.socket().exists(), "the socket was left");

    // Every record is shown, none left half-way; every answered one is
    // there.
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let states: Vec<(i64, String)> = db
        .prepare("SELECT id, state FROM journal ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // Done at once: a gesture that changed nothing (unread already).
    assert!(
        states
            .iter()
            .all(|(_, state)| state == "waiting" || state == "done"),
        "{states:?}"
    );
    for journal in &answered {
        assert!(states.iter().any(|(id, _)| id == journal), "{journal} lost");
    }
}

/// The next `changed` event: the account's `sync` and `gesture` events
/// come too.
async fn changed(reader: &owl_link::Client) -> Option<Event> {
    loop {
        match reader.next_event().await? {
            Event::Sync { .. } | Event::Gesture(_) => continue,
            event => return Some(event),
        }
    }
}
