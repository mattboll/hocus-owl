//! A sign-in that expires (daily-use.md, section 4.7; #141), on the
//! bench's private bus with GNOME's accounts and the notification server
//! faked, the accounts copied from the bench's Dovecot through the Gmail
//! layer: told once an episode, for the accounts it may interrupt, in each
//! reason's words; nothing made meanwhile lost, sent once GNOME's account
//! is mended, by itself; its click opens the reconnecting sheet. Never an
//! address nor a token in the daemon's log.
//!
//! The owl's amber (section 4.3) waits for the tray's dot (#132).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{Dovecot, FakeGoa, Gmail, GoaAccount, Locale, PrivateBus, Proxy, Smtp, SmtpSetup};
use owl_config::{Presence, SignInMethod};
use owl_link::{
    AppPassword, Client, DraftFieldsLine, Event, Person, ShowSheet, SyncState, SyncStatus,
};
use owl_types::{ConversationId, DraftId, DraftMode, Gesture, GestureKind, Origin, OutboxState};

use crate::common::{Bench, Daemon, crlf, id};
use crate::notifications::{Call, Server};

const TRAVAIL: &str = "_ada.travail@gmail.com";
const PERSO: &str = "_ada.perso@gmail.com";
const ASSO: &str = "_ada.asso@gmail.com";
const CLUB: &str = "_ada.club@gmail.com";
const PASSWORD: &str = "abcdefghijklmnop";
const BOB: &str = "bob@example.org";
const INBOX: &str = "INBOX";
/// A copy of a few mails, a reconnection's backoff, under load.
const PATIENCE: Duration = Duration::from_secs(60);
/// Gmail's answer to a token it refuses.
const REFUSED: &str = "[AUTHENTICATIONFAILED] Invalid credentials (Failure)";

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// GNOME's id of the `n`-th account.
fn goa_id(n: usize) -> String {
    format!("account_1763000000_{n}")
}

/// A person's mail to `to`.
fn mail(n: u32, to: &str) -> Vec<u8> {
    crlf(&format!(
        "From: Gérard Lenoir <gerard@lenoir.example>\n\
         To: {to}\n\
         Subject: Le devis du portail {n}\n\
         Message-ID: <devis-{n}@lenoir.example>\n\
         Date: Wed, 25 Nov 2026 08:00:00 +0000\n\
         Content-Type: text/plain; charset=utf-8\n\n\
         Bonjour, voici le devis {n}.\n"
    ))
}

/// The bench's Dovecot behind the Gmail layer, GNOME's accounts for
/// `goa`, and `club` signing in with an app password.
struct World<'s, 'b> {
    bus: &'b PrivateBus<'s>,
    dovecot: Dovecot<'s>,
    goa: FakeGoa<'b>,
    proxy: Proxy,
}

fn world<'s, 'b>(bench: &'s Bench, bus: &'b PrivateBus<'s>, goa: &[&str]) -> World<'s, 'b> {
    let dovecot = bench.sandbox.gmail_dovecot();
    let mut to = goa.to_vec();
    to.push(CLUB);
    dovecot.append(INBOX, &[(mail(0, &to.join(", ")).as_slice(), now() - 600)]);
    let goa = FakeGoa::start(
        bus,
        goa.iter()
            .enumerate()
            .map(|(n, a)| GoaAccount::google(&goa_id(n), a)),
    );
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French)
            .tokens(goa.tokens())
            .app_password(CLUB, PASSWORD),
    );
    World {
        bus,
        dovecot,
        goa,
        proxy,
    }
}

impl World<'_, '_> {
    /// The daemon on the bench's bus, speaking French, with `vars`.
    async fn daemon(&self, bench: &Bench, vars: &[(&str, &str)]) -> Daemon {
        let imap = self.proxy.addr().to_string();
        let mut all = vec![
            ("DBUS_SESSION_BUS_ADDRESS", self.bus.address()),
            ("OWL_TEST_IMAP", imap.as_str()),
            ("LANG", "fr_FR.UTF-8"),
        ];
        all.extend_from_slice(vars);
        bench.start_with(&all).await
    }

    /// Every account's connections cut: each signs in again, after its
    /// backoff.
    fn cut(&self) {
        self.proxy.cut();
    }

    fn authenticates(&self) -> usize {
        self.proxy
            .commands()
            .iter()
            .filter(|c| c.verb == "AUTHENTICATE")
            .count()
    }
}

/// Each account added and copied, up to date: through GNOME's accounts,
/// but `CLUB`'s, with its app password.
async fn copied(daemon: &Daemon, accounts: &[(&str, &str, Presence)]) -> Client {
    let user = daemon.connect(Origin::Cli, None).await;
    for (name, address, presence) in accounts {
        let (method, password) = if *address == CLUB {
            (SignInMethod::AppPassword, Some(AppPassword::new(PASSWORD)))
        } else {
            (SignInMethod::Goa, None)
        };
        let added = user
            .add_account(name, address, method, *presence, password)
            .await
            .unwrap_or_else(|e| panic!("{name} not added: {e}\n{}", daemon.log()));
        user.start_copy(added.account).await.unwrap();
    }
    until_all(daemon, &user, accounts.len(), SyncState::UpToDate).await;
    user
}

async fn syncs(user: &Client) -> Vec<SyncStatus> {
    user.status()
        .await
        .unwrap()
        .accounts
        .into_iter()
        .filter_map(|a| a.sync)
        .collect()
}

/// Waits until the `n` accounts are all in `state`.
async fn until_all(daemon: &Daemon, user: &Client, n: usize, state: SyncState) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let syncs = syncs(user).await;
        if syncs.len() == n && syncs.iter().all(|s| s.state == state) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "not all {state:?}: {syncs:#?}\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Waits until `account`'s sync is in `state`.
async fn until_state(daemon: &Daemon, user: &Client, account: &str, state: SyncState) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = user.status().await.unwrap();
        let now = status
            .accounts
            .iter()
            .find(|a| a.id == id(account))
            .and_then(|a| a.sync.as_ref())
            .map(|s| s.state);
        if now == Some(state) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{account} never {state:?}: {now:?}\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn notify(name: &'static str, address: &'static str) -> (&'static str, &'static str, Presence) {
    (name, address, Presence::Notify)
}

/// A mail's conversation in the account's store, by its number.
fn conversation(bench: &Bench, account: &str, n: u32) -> ConversationId {
    let key: i64 = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row(
        "SELECT coalesce(thread, -id) FROM messages WHERE message_id LIKE ?1",
        [format!("%devis-{n}@lenoir.example%")],
        |r| r.get(0),
    )
    .unwrap();
    ConversationId::from_key(key)
}

/// Nothing of the mail, no address and no token in the daemon's log.
fn private(daemon: &Daemon, world: &World<'_, '_>) {
    let log = daemon.log();
    for word in ["gmail.com", "lenoir", "Lenoir", "devis", BOB, PASSWORD] {
        assert!(!log.contains(word), "the log holds \"{word}\":\n{log}");
    }
    for token in world.goa.tokens().issued() {
        assert!(!log.contains(&token), "the log holds a token:\n{log}");
    }
}

/// The notifier's last pass for each account past its last change, its
/// sign-in read as said ("Needed", "Done"): what it would tell, it has.
async fn looked(bench: &Bench, daemon: &Daemon, accounts: &[(&str, &str)]) {
    for (account, sign_in) in accounts {
        let seq = bench.seq(account);
        let with = format!(" sign_in={sign_in}");
        daemon
            .passed_with("the notifier's pass", account, seq, &with)
            .await;
    }
}

/// Nothing sent beyond the `n` already, once the notifier looked at
/// `accounts` as [`looked`] says.
async fn no_more(
    server: &Server,
    bench: &Bench,
    daemon: &Daemon,
    accounts: &[(&str, &str)],
    n: usize,
) {
    looked(bench, daemon, accounts).await;
    assert_eq!(
        server.notified().len(),
        n,
        "{:#?}\n{}",
        server.calls(),
        daemon.log()
    );
}

/// "Perso : à reconnecter" with its button, in its category: told once an
/// episode, never again for a second refusal in it (one try a change of
/// GNOME's, refused again); told once more by a background process
/// started again while still refused; closed when it stops, and once
/// GNOME's account is mended and it signs in by itself.
#[tokio::test(flavor = "current_thread")]
async fn told_once_an_episode_and_again_after_a_restart() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[PERSO]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let user = copied(&daemon, &[notify("Perso", PERSO)]).await;

    // Google wants the user again: noticed at the next sign-in.
    world.goa.set_attention_needed(&goa_id(0), true);
    world.cut();
    let told = server.nth(&daemon, 0).await;
    assert_eq!(
        (
            told.summary.as_str(),
            told.body.as_str(),
            told.actions.clone(),
            told.category.as_deref(),
            told.transient,
            told.app.as_str(),
        ),
        (
            "Perso\u{202F}: à reconnecter",
            "Google demande de te reconnecter, dans les comptes en ligne de GNOME.",
            ["default", "", "reconnect", "Se reconnecter"]
                .map(str::to_owned)
                .to_vec(),
            Some("network.error"),
            Some(false),
            "Hocus Owl",
        )
    );
    assert_eq!(told.image, Some((48, 48)));
    assert_eq!(told.desktop_entry.as_deref(), Some("hocus-owl"));
    until_state(&daemon, &user, "perso", SyncState::NeedsSignIn).await;

    // GNOME's account mended, but Gmail still refuses its token: one try
    // (two sign-ins, the second with a new token), and nothing more said.
    daemon
        .logged("following GNOME's accounts: an account waits on them")
        .await;
    let before = world.authenticates();
    world.proxy.answer_no("AUTHENTICATE", REFUSED, 2);
    world.goa.sign_in_again(&goa_id(0));
    let deadline = Instant::now() + PATIENCE;
    while world.authenticates() < before + 2 {
        assert!(Instant::now() < deadline, "never tried\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    until_state(&daemon, &user, "perso", SyncState::NeedsSignIn).await;
    no_more(&server, &bench, &daemon, &[("perso", "Needed")], 1).await;
    assert_eq!(world.authenticates(), before + 2, "tried in a loop");
    assert_eq!(server.closed(), Vec::<u32>::new(), "the episode goes on");

    // Started again while refused: told once more, the last one closed by
    // the stop.
    world.goa.set_attention_needed(&goa_id(0), true);
    drop(user);
    daemon.stop().await;
    assert_eq!(server.closed(), [told.id]);
    let daemon = world.daemon(&bench, &[]).await;
    let again = server.nth(&daemon, 1).await;
    assert_eq!(again.summary, told.summary);
    no_more(&server, &bench, &daemon, &[("perso", "Needed")], 2).await;

    // Mended in GNOME's Settings: it signs in by itself, no `reconnect`,
    // and its notification goes.
    daemon
        .logged("following GNOME's accounts: an account waits on them")
        .await;
    world.goa.sign_in_again(&goa_id(0));
    server.closes(&daemon, again.id).await;
    let user = daemon.connect(Origin::Cli, None).await;
    until_state(&daemon, &user, "perso", SyncState::UpToDate).await;
    assert!(daemon.log().contains("GNOME's account mended"));
    no_more(&server, &bench, &daemon, &[("perso", "Done")], 2).await;
    private(&daemon, &world);
    daemon.stop().await;
}

/// "Dans la fenêtre seulement" with nothing waiting: never told; once a
/// gesture of the user's waits on it, told with it. A window focused on
/// an account: its banner says it, no notification, not even after; and
/// focusing an account closes its own.
#[tokio::test(flavor = "current_thread")]
async fn told_where_it_may_interrupt_and_not_under_the_window() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL, PERSO]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let user = copied(
        &daemon,
        &[
            notify("Travail", TRAVAIL),
            ("Perso", PERSO, Presence::Window),
        ],
    )
    .await;
    let window = daemon.connect(Origin::Window, None).await;
    window
        .window_state(true, Some(id("travail")))
        .await
        .unwrap();

    for n in 0..2 {
        world.goa.set_attention_needed(&goa_id(n), true);
    }
    world.cut();
    until_all(&daemon, &user, 2, SyncState::NeedsSignIn).await;
    no_more(
        &server,
        &bench,
        &daemon,
        &[("travail", "Needed"), ("perso", "Needed")],
        0,
    )
    .await;

    // A gesture of the user's waits on Perso: told, with it.
    user.gesture(
        id("perso"),
        Gesture::on(GestureKind::Archive, vec![conversation(&bench, "perso", 0)]),
    )
    .await
    .unwrap();
    let told = server.nth(&daemon, 0).await;
    assert_eq!(told.summary, "Perso\u{202F}: à reconnecter");
    assert_eq!(
        told.body,
        "Google demande de te reconnecter, dans les comptes en ligne de GNOME. 1 geste attend."
    );

    // The window shows Perso: its notification goes.
    window.window_state(true, Some(id("perso"))).await.unwrap();
    server.closes(&daemon, told.id).await;
    // The window leaves: Travail, seen in its banner, is not told after,
    // not even when a gesture of the user's waits on it. The gesture also
    // makes the notifier pass after the window left: without a change to
    // a store, the pass already logged (before it left) would answer.
    window.window_state(false, Some(id("perso"))).await.unwrap();
    user.gesture(
        id("travail"),
        Gesture::on(
            GestureKind::Archive,
            vec![conversation(&bench, "travail", 0)],
        ),
    )
    .await
    .unwrap();
    no_more(
        &server,
        &bench,
        &daemon,
        &[("travail", "Needed"), ("perso", "Needed")],
        1,
    )
    .await;
    private(&daemon, &world);
    daemon.stop().await;
}

/// Each reason in the catalogue's words, naming no address: a token
/// refused twice (access revoked), mail turned off, the account gone from
/// GNOME's, an app password refused.
#[tokio::test(flavor = "current_thread")]
async fn each_reason_in_its_words() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let world = world(&bench, bus, &[TRAVAIL, PERSO, ASSO]);
    let server = Server::start(bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let user = copied(
        &daemon,
        &[
            notify("Travail", TRAVAIL),
            notify("Perso", PERSO),
            notify("Asso", ASSO),
            notify("Club", CLUB),
        ],
    )
    .await;

    world.goa.revoke(&goa_id(0));
    world.goa.set_mail_disabled(&goa_id(1), true);
    world.goa.remove(&goa_id(2));
    world.proxy.answer_no_where("LOGIN", CLUB, REFUSED, 1);
    world.cut();
    until_all(&daemon, &user, 4, SyncState::NeedsSignIn).await;
    server
        .until(&daemon, "four notifications", |calls| {
            calls
                .iter()
                .filter(|c| matches!(c, Call::Notify(_)))
                .count()
                == 4
        })
        .await;
    let mut said: Vec<(String, String)> = server
        .notified()
        .into_iter()
        .map(|n| (n.summary, n.body))
        .collect();
    said.sort();
    let told = |name: &str, body: &str| (format!("{name}\u{202F}: à reconnecter"), body.to_owned());
    assert_eq!(
        said,
        [
            told(
                "Asso",
                "Le compte n’est plus dans les comptes en ligne de GNOME."
            ),
            told("Club", "Gmail a refusé son mot de passe d’application."),
            told(
                "Perso",
                "Le courrier est coupé pour ce compte dans les comptes en ligne de GNOME."
            ),
            told(
                "Travail",
                "Google demande de te reconnecter, dans les comptes en ligne de GNOME."
            ),
        ]
    );
    private(&daemon, &world);
    daemon.stop().await;
}

fn fields(to: &str) -> DraftFieldsLine {
    DraftFieldsLine {
        to: vec![Person {
            name: None,
            address: to.to_owned(),
        }],
        subject: "Compte rendu".to_owned(),
        text: "Le point de la semaine.".to_owned(),
        ..DraftFieldsLine::default()
    }
}

/// The outbox entry's state in the store.
fn entry_state(bench: &Bench, account: &str, entry: i64) -> OutboxState {
    let state: String = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row("SELECT state FROM outbox WHERE id = ?1", [entry], |r| {
        r.get(0)
    })
    .unwrap();
    OutboxState::parse(&state).unwrap()
}

/// Section 4.5: a gesture and a send made while refused reach neither
/// Dovecot nor the responder; GNOME's account mended, the account signs
/// in by itself (no `reconnect`), the gesture reaches Dovecot, the message
/// is submitted once, and the notification goes.
#[tokio::test(flavor = "current_thread")]
async fn nothing_made_meanwhile_is_lost_and_leaves_once_mended() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let smtp = Smtp::gmail(
        SmtpSetup {
            tokens: world.goa.tokens().clone(),
            ..SmtpSetup::default()
        },
        &world.proxy,
        &world.dovecot,
    );
    let certificate = bench.sandbox.root().join("smtp.der");
    fs::write(&certificate, smtp.certificate_der()).unwrap();
    let submission = smtp.addr().to_string();
    let certificate = certificate.to_string_lossy().into_owned();
    let server = Server::start(&bus, true).await;
    let daemon = world
        .daemon(
            &bench,
            &[
                ("OWL_TEST_SMTP", submission.as_str()),
                ("OWL_TEST_SMTP_CERT", certificate.as_str()),
            ],
        )
        .await;
    let user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    let msgid = world.dovecot.msgids(INBOX)[0].1;

    world.goa.set_attention_needed(&goa_id(0), true);
    world.cut();
    let told = server.nth(&daemon, 0).await;
    until_state(&daemon, &user, "travail", SyncState::NeedsSignIn).await;
    let sent_before = world.proxy.commands().len();

    // Ranger, and a message sent, while refused.
    let window = daemon.connect(Origin::Window, None).await;
    window
        .gesture(
            id("travail"),
            Gesture::on(
                GestureKind::Archive,
                vec![conversation(&bench, "travail", 0)],
            ),
        )
        .await
        .unwrap();
    let opened = window
        .draft_open(id("travail"), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let draft = DraftId(opened.draft);
    window
        .draft_save(id("travail"), draft, fields(BOB))
        .await
        .unwrap();
    let send = window.send(id("travail"), draft).await.unwrap();
    drop(window);
    // Past its hold: queued, waiting for the account.
    let deadline = Instant::now() + PATIENCE;
    while entry_state(&bench, "travail", send.entry) != OutboxState::Queued {
        assert!(Instant::now() < deadline, "never queued\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The notifier's pass past the queuing: nothing more told (below).
    // The commands need no wait of their own: the proxy records each as
    // it passes, and while Google refuses the token no session gets past
    // AUTHENTICATE (the cut closed the open ones), so this is all that
    // reached the server while refused; what the gesture and the send do
    // once signed in is checked after the mending.
    looked(&bench, &daemon, &[("travail", "Needed")]).await;
    let commands = world.proxy.commands();
    assert!(
        commands[sent_before..]
            .iter()
            .all(|c| !c.verb.starts_with("UID")),
        "{:#?}",
        &commands[sent_before..]
    );
    assert_eq!(smtp.messages(), []);
    // A send queued is not a send stuck: nothing more told.
    assert_eq!(server.notified().len(), 1, "{:#?}", server.calls());
    assert!(world.dovecot.msgids(INBOX).iter().any(|(_, m)| *m == msgid));

    // GNOME's account mended: by itself, the gesture, then the send.
    daemon
        .logged("following GNOME's accounts: an account waits on them")
        .await;
    world.goa.sign_in_again(&goa_id(0));
    server.closes(&daemon, told.id).await;
    let deadline = Instant::now() + PATIENCE;
    while world.dovecot.msgids(INBOX).iter().any(|(_, m)| *m == msgid)
        || entry_state(&bench, "travail", send.entry) != OutboxState::Sent
    {
        assert!(
            Instant::now() < deadline,
            "not done after the sign-in: {}\n{}",
            entry_state(&bench, "travail", send.entry),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let received = smtp.messages();
    assert_eq!(received.len(), 1, "{received:#?}");
    assert_eq!(received[0].to, [BOB]);
    until_state(&daemon, &user, "travail", SyncState::UpToDate).await;
    private(&daemon, &world);
    daemon.stop().await;
}

/// The test's window: a script that says how it was started.
fn window_program(bench: &Bench) -> (PathBuf, PathBuf) {
    let program = bench.sandbox.root().join("window");
    fs::write(
        &program,
        "#!/bin/sh\necho \"started $* token=$XDG_ACTIVATION_TOKEN\" >> \"$HOME/window.log\"\n",
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    (program, bench.sandbox.home().join("window.log"))
}

async fn started(log: &Path) -> String {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let said = fs::read_to_string(log).unwrap_or_default();
        if !said.is_empty() {
            return said;
        }
        assert!(Instant::now() < deadline, "the window was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// "Se reconnecter" with no window: the window started on the account,
/// its sheet asked; a connected window is told `show` with the sheet and
/// the compositor's token. Either closes that account's notification.
#[tokio::test(flavor = "current_thread")]
async fn se_reconnecter_opens_the_account_s_sheet() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL, PERSO]);
    let server = Server::start(&bus, true).await;
    let (program, log) = window_program(&bench);
    let daemon = world
        .daemon(&bench, &[("OWL_TEST_WINDOW", program.to_str().unwrap())])
        .await;
    let user = copied(
        &daemon,
        &[notify("Travail", TRAVAIL), notify("Perso", PERSO)],
    )
    .await;
    for n in 0..2 {
        world.goa.set_attention_needed(&goa_id(n), true);
    }
    world.cut();
    until_all(&daemon, &user, 2, SyncState::NeedsSignIn).await;
    server
        .until(&daemon, "two notifications", |calls| {
            calls
                .iter()
                .filter(|c| matches!(c, Call::Notify(_)))
                .count()
                == 2
        })
        .await;
    let by = |name: &str| {
        server
            .notified()
            .into_iter()
            .find(|n| n.summary.starts_with(name))
            .unwrap()
    };
    let (travail, perso) = (by("Travail"), by("Perso"));

    // No window: one started on Travail, its sheet asked.
    server.action(travail.id, "reconnect").await;
    assert_eq!(
        started(&log).await,
        "started --account travail --sheet reconnect token=\n"
    );
    server.closes(&daemon, travail.id).await;

    // A window connected is told, with the compositor's token.
    let window = daemon.connect(Origin::Window, None).await;
    server.click(perso.id, "token-1").await;
    let deadline = Instant::now() + PATIENCE;
    let shown = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, window.next_event()).await {
            Ok(Some(event @ Event::Show { .. })) => break event,
            Ok(Some(_)) => continue,
            other => panic!("no show: {other:?}\n{}", daemon.log()),
        }
    };
    assert_eq!(
        shown,
        Event::Show {
            account: Some(id("perso")),
            conversation: None,
            message: None,
            activation_token: Some("token-1".to_owned()),
            sheet: Some(ShowSheet::Reconnect),
            place: None,
            outbox: None,
            mailto: None,
        }
    );
    server.closes(&daemon, perso.id).await;
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 1);
    private(&daemon, &world);
    daemon.stop().await;
}
