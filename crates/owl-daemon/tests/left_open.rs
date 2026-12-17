//! A draft is "open" for a composer's life, and no longer (writing.md,
//! section 4; #238), on a seeded store without a server: a window killed
//! with drafts open leaves none open, the one the user changed closed (so
//! due for upload as any closed draft), the one he never changed ended; a
//! connection that ends closes only what no other composer is on; and a
//! background process started again closes the drafts the run before left
//! open, when it was the one killed.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Instant;

use owl_bench::Helper;
use owl_link::Client;
use owl_types::{AccountId, DraftId, DraftMode, DraftState, Origin};
use rustix::process::Signal;

use crate::common::{Bench, Daemon, WAIT, account, id};
use crate::cut_off::draft_state;
use crate::drafts::{BOB, fields};

/// Where the window's process finds the background process.
const SOCKET: &str = "OWL_LEFT_OPEN_SOCKET";

/// The seeded account, its background process running.
async fn travail(bench: &mut Bench) -> Daemon {
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 1);
    bench.start().await
}

/// A new message opened in `window`'s composer, as opened: the user
/// changed nothing of it.
async fn untouched(window: &Client, account: &AccountId) -> DraftId {
    let opened = window
        .draft_open(account.clone(), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    DraftId(opened.draft)
}

/// A new message opened in `window`'s composer, and written.
async fn written(window: &Client, account: &AccountId) -> DraftId {
    let draft = untouched(window, account).await;
    let saved = window
        .draft_save(account.clone(), draft, fields(BOB, "Le plan", "À relire."))
        .await
        .unwrap();
    assert_eq!(saved.state, DraftState::Open);
    draft
}

/// `draft` opened again in `window`'s composer; its text.
async fn again(window: &Client, account: &AccountId, draft: DraftId) -> String {
    let opened = window
        .draft_open(
            account.clone(),
            DraftMode::New,
            None,
            None,
            Some(draft),
            None,
        )
        .await
        .unwrap();
    assert_eq!(opened.draft, draft.0);
    opened.fields.text
}

/// Waits until `draft` is in `state`.
async fn until(bench: &Bench, daemon: &Daemon, draft: DraftId, state: DraftState) {
    let deadline = Instant::now() + WAIT;
    while draft_state(bench, draft) != state.as_str() {
        assert!(
            Instant::now() < deadline,
            "draft {} is {}, not {}\n{}",
            draft.0,
            draft_state(bench, draft),
            state.as_str(),
            daemon.log()
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// The window's process of `a_window_killed_leaves_no_draft_open`: a
/// client that said hello as the window does, with two drafts open, which
/// says their ids and waits to be killed.
#[tokio::test]
#[ignore = "started by a_window_killed_leaves_no_draft_open"]
async fn the_window_s_process() {
    let Some(socket) = std::env::var_os(SOCKET) else {
        return;
    };
    let window = Client::connect(
        std::path::Path::new(&socket),
        owl_harness::hello(Origin::Window, None),
    )
    .await
    .unwrap();
    let account = id("travail");
    let kept = written(&window, &account).await;
    let empty = untouched(&window, &account).await;
    println!("open {} {}", kept.0, empty.0);
    std::future::pending::<()>().await;
}

#[tokio::test]
async fn a_window_killed_leaves_no_draft_open() {
    let mut bench = Bench::new();
    let daemon = travail(&mut bench).await;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "left_open::the_window_s_process",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env_clear()
        .envs(bench.sandbox.vars())
        .env(SOCKET, daemon.socket())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut window = Helper::spawn("the window's process", command);
    let said = BufReader::new(window.child().stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find(|line| line.starts_with("open "))
        .unwrap_or_else(|| panic!("the window opened no draft\n{}", daemon.log()));
    let ids: Vec<DraftId> = said
        .split(' ')
        .skip(1)
        .map(|n| DraftId(n.parse().unwrap()))
        .collect();
    let (kept, empty) = (ids[0], ids[1]);
    assert_eq!(draft_state(&bench, kept), "open");
    assert_eq!(draft_state(&bench, empty), "open");

    // Killed, by the PID of the process this test started: it closes
    // nothing itself.
    window.child().kill().unwrap();
    window.child().wait().unwrap();
    // The one written is kept, closed; the other ends as `draft_close`
    // ends a draft never changed.
    until(&bench, &daemon, kept, DraftState::Closed).await;
    until(&bench, &daemon, empty, DraftState::Discarded).await;
    // Through the same request as ever after: the user finds it again.
    let user = daemon.connect(Origin::Window, None).await;
    assert_eq!(again(&user, &id("travail"), kept).await, "À relire.");
    daemon.stop().await;
}

#[tokio::test]
async fn a_connection_that_ends_closes_only_what_no_other_composer_is_on() {
    let mut bench = Bench::new();
    let daemon = travail(&mut bench).await;
    let account = id("travail");
    let first = daemon.connect(Origin::Window, None).await;
    let second = daemon.connect(Origin::Window, None).await;
    let shared = written(&first, &account).await;
    let alone = written(&first, &account).await;
    // Closed by the request: nothing of it is the connection's any more.
    let closed = written(&first, &account).await;
    first.draft_close(account.clone(), closed).await.unwrap();
    again(&second, &account, shared).await;
    again(&second, &account, closed).await;

    drop(first);
    until(&bench, &daemon, alone, DraftState::Closed).await;
    assert_eq!(draft_state(&bench, shared), "open", "the second's too");
    assert_eq!(draft_state(&bench, closed), "open", "the second's alone");

    drop(second);
    until(&bench, &daemon, shared, DraftState::Closed).await;
    until(&bench, &daemon, closed, DraftState::Closed).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_background_process_started_again_closes_the_drafts_left_open() {
    let mut bench = Bench::new();
    let mut daemon = travail(&mut bench).await;
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    let kept = written(&window, &account).await;
    let empty = untouched(&window, &account).await;
    let closed = written(&window, &account).await;
    window.draft_close(account.clone(), closed).await.unwrap();

    // Killed before any connection ends: nothing closes them in this run.
    daemon.signal(Signal::KILL);
    daemon.ended().await;
    drop(window);
    assert_eq!(draft_state(&bench, kept), "open");
    assert_eq!(draft_state(&bench, empty), "open");

    // No composer of this run is on a draft: each is closed as its
    // composer would have closed it, before any client is answered.
    let daemon = bench.start().await;
    until(&bench, &daemon, kept, DraftState::Closed).await;
    until(&bench, &daemon, empty, DraftState::Discarded).await;
    assert_eq!(draft_state(&bench, closed), "closed");
    daemon.stop().await;
}
