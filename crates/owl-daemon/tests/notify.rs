//! Notifications for important mail (daily-use.md, section 1.10; #139),
//! on the bench's private bus with a fake freedesktop Notifications server,
//! the accounts copied from the bench's Dovecot through the Gmail layer:
//! which mail notifies, once; the mark; a window in front and looking; mail
//! read elsewhere; "Ranger" and "Dans 3 h" with their Annuler, on Dovecot;
//! a click; many at once; the server gone, back, without buttons; SIGTERM.
//! Never a subject, a name or an address in the daemon's log.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{Dovecot, FakeGoa, Gmail, GoaAccount, Locale, PrivateBus, Proxy};
use owl_config::{Presence, SignInMethod};
use owl_link::{Client, Event, Request, SyncState};
use owl_types::{AgentsDo, AgentsRead, ConversationId, Gesture, GestureKind, Origin};
use rustix::process::Signal;
use zbus::OwnedVariant;
use zbus::object_server::SignalEmitter;

use crate::common::{Bench, Daemon, crlf, id};

const PATH: &str = "/org/freedesktop/Notifications";
const NAME: &str = "org.freedesktop.Notifications";
const TRAVAIL: &str = "ada.travail@gmail.com";
const PERSO: &str = "ada.perso@gmail.com";
const ARCHIVES: &str = "ada.archives@gmail.com";
const INBOX: &str = "INBOX";
/// A copy of a few mails, new mail through IDLE, under load.
const PATIENCE: Duration = Duration::from_secs(60);
/// Longer than a look (once a second) after a catch-up's commit.
const SETTLE: Duration = Duration::from_millis(2_500);
const DAY: i64 = 24 * 3600;
/// What the log must never hold: the mails' subjects, senders, addresses.
const PRIVATE: [&str; 8] = [
    "Lenoir",
    "Garnier",
    "devis",
    "portail",
    "lenoir.example",
    "gmail.com",
    "Votre compte",
    "gazette",
];

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// What the fake server was asked.
#[derive(Debug, Clone, PartialEq)]
enum Call {
    Notify(Notified),
    Close(u32),
}

#[derive(Debug, Clone, PartialEq)]
struct Notified {
    id: u32,
    replaces: u32,
    app: String,
    icon: String,
    summary: String,
    body: String,
    actions: Vec<String>,
    category: Option<String>,
    urgency: Option<u8>,
    transient: Option<bool>,
    /// The `image-data` hint's width and height.
    image: Option<(i32, i32)>,
    expire: i32,
}

/// The desktop's notification server, as the test plays it.
struct FakeServer {
    calls: Arc<Mutex<Vec<Call>>>,
    next: Arc<AtomicU32>,
    actions: bool,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl FakeServer {
    fn get_capabilities(&self) -> Vec<String> {
        let mut capabilities = vec!["body".to_owned(), "body-markup".to_owned()];
        if self.actions {
            capabilities.push("actions".to_owned());
        }
        capabilities
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "Fake".to_owned(),
            "hocus-owl's tests".to_owned(),
            "1.0".to_owned(),
            "1.2".to_owned(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.next.fetch_add(1, Ordering::SeqCst)
        };
        let hint = |name: &str| hints.get(name).and_then(|v| v.try_clone().ok());
        let image = hint("image-data").and_then(|v| {
            <(i32, i32, i32, bool, i32, i32, Vec<u8>)>::try_from(v)
                .ok()
                .map(|(w, h, ..)| (w, h))
        });
        let notified = Notified {
            id,
            replaces: replaces_id,
            app: app_name,
            icon: app_icon,
            summary,
            body,
            actions,
            category: hint("category").and_then(|v| String::try_from(v).ok()),
            urgency: hint("urgency").and_then(|v| u8::try_from(v).ok()),
            transient: hint("transient").and_then(|v| bool::try_from(v).ok()),
            image,
            expire: expire_timeout,
        };
        self.calls.lock().unwrap().push(Call::Notify(notified));
        id
    }

    async fn close_notification(
        &self,
        id: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        self.calls.lock().unwrap().push(Call::Close(id));
        let _ = FakeServer::notification_closed(&emitter, id, 3).await;
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn activation_token(
        emitter: &SignalEmitter<'_>,
        id: u32,
        activation_token: &str,
    ) -> zbus::Result<()>;
}

/// The fake on the bench's bus, owning the server's name.
struct Server {
    connection: zbus::Connection,
    calls: Arc<Mutex<Vec<Call>>>,
    next: Arc<AtomicU32>,
}

impl Server {
    async fn start(bus: &PrivateBus<'_>, actions: bool) -> Server {
        Server::again(bus, actions, Arc::default(), Arc::new(AtomicU32::new(1))).await
    }

    async fn again(
        bus: &PrivateBus<'_>,
        actions: bool,
        calls: Arc<Mutex<Vec<Call>>>,
        next: Arc<AtomicU32>,
    ) -> Server {
        let connection = bus.connection().await;
        let fake = FakeServer {
            calls: calls.clone(),
            next: next.clone(),
            actions,
        };
        connection.object_server().at(PATH, fake).await.unwrap();
        connection.request_name(NAME).await.unwrap();
        Server {
            connection,
            calls,
            next,
        }
    }

    /// The server's process ends: its name has no owner.
    async fn stop(self) -> (Arc<Mutex<Vec<Call>>>, Arc<AtomicU32>) {
        self.connection.release_name(NAME).await.unwrap();
        (self.calls, self.next)
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn notified(&self) -> Vec<Notified> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Notify(n) => Some(n),
                Call::Close(_) => None,
            })
            .collect()
    }

    fn closed(&self) -> Vec<u32> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Close(id) => Some(id),
                Call::Notify(_) => None,
            })
            .collect()
    }

    /// Waits until the calls are `done`.
    async fn until(&self, daemon: &Daemon, what: &str, done: impl Fn(&[Call]) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(&self.calls()) {
            assert!(
                Instant::now() < deadline,
                "never {what}: {:#?}\n{}",
                self.calls(),
                daemon.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The `n`-th notification sent (from 0), once it is.
    async fn nth(&self, daemon: &Daemon, n: usize) -> Notified {
        self.until(daemon, &format!("{} notifications", n + 1), |calls| {
            calls
                .iter()
                .filter(|c| matches!(c, Call::Notify(_)))
                .count()
                > n
        })
        .await;
        self.notified()[n].clone()
    }

    async fn closes(&self, daemon: &Daemon, id: u32) {
        self.until(daemon, &format!("closed {id}"), |calls| {
            calls.contains(&Call::Close(id))
        })
        .await;
    }

    fn emitter(&self) -> SignalEmitter<'_> {
        SignalEmitter::new(&self.connection, PATH).unwrap()
    }

    /// A click on the notification: the compositor's token, then the
    /// default action (Notifications 1.2).
    async fn click(&self, id: u32, token: &str) {
        FakeServer::activation_token(&self.emitter(), id, token)
            .await
            .unwrap();
        FakeServer::action_invoked(&self.emitter(), id, "default")
            .await
            .unwrap();
    }

    async fn action(&self, id: u32, key: &str) {
        FakeServer::action_invoked(&self.emitter(), id, key)
            .await
            .unwrap();
    }

    /// The user's ✕.
    async fn dismiss(&self, id: u32) {
        FakeServer::notification_closed(&self.emitter(), id, 2)
            .await
            .unwrap();
    }
}

/// A person's mail, from Gérard Lenoir; `to` and `cc` as given, plus
/// `headers`.
fn mail(n: u32, to: &[&str], cc: &[&str], headers: &str) -> Vec<u8> {
    let cc = if cc.is_empty() {
        String::new()
    } else {
        format!("Cc: {}\n", cc.join(", "))
    };
    crlf(&format!(
        "From: Gérard Lenoir <gerard@lenoir.example>\n\
         To: {}\n{cc}{headers}\
         Subject: Le devis du portail {n}\n\
         Message-ID: <devis-{n}@lenoir.example>\n\
         Date: Wed, 25 Nov 2026 08:00:00 +0000\n\
         Content-Type: text/plain; charset=utf-8\n\n\
         Bonjour, voici le devis {n}.\n",
        to.join(", ")
    ))
}

/// Mail a list sends: automated, folded, never important by itself.
fn newsletter(n: u32, to: &str) -> Vec<u8> {
    crlf(&format!(
        "From: La Gazette <news@gazette.example>\n\
         To: {to}\n\
         List-Id: La Gazette <gazette.example>\n\
         Subject: La gazette {n}\n\
         Message-ID: <gazette-{n}@gazette.example>\n\
         Date: Wed, 25 Nov 2026 08:00:00 +0000\n\n\
         Les nouvelles.\n"
    ))
}

/// A phishing mail: both checks failed, a deceptive link: suspect.
fn suspect(to: &str) -> Vec<u8> {
    crlf(&format!(
        "Authentication-Results: mx.google.com; spf=fail smtp.mailfrom=banque.example; \
         dkim=fail header.d=banque.example; dmarc=fail header.from=banque.example\n\
         From: Banque <service@banque.example>\n\
         To: {to}\n\
         Subject: Votre compte\n\
         Message-ID: <compte@banque.example>\n\
         Date: Wed, 25 Nov 2026 08:00:00 +0000\n\
         Content-Type: text/html; charset=utf-8\n\n\
         <p><a href=\"https://voleur.example/x\">https://banque.example/compte</a></p>\n"
    ))
}

/// The bench's Dovecot behind the Gmail layer, its GNOME accounts for
/// `addresses`.
struct World<'s, 'b> {
    bus: &'b PrivateBus<'s>,
    dovecot: Dovecot<'s>,
    _goa: FakeGoa<'b>,
    proxy: Proxy,
}

fn world<'s, 'b>(bench: &'s Bench, bus: &'b PrivateBus<'s>, addresses: &[&str]) -> World<'s, 'b> {
    let dovecot = bench.sandbox.gmail_dovecot();
    // A mail of the first copy, written to every account directly.
    dovecot.append(
        INBOX,
        &[(mail(0, addresses, &[], "").as_slice(), now() - 600)],
    );
    let goa = FakeGoa::start(
        bus,
        addresses
            .iter()
            .enumerate()
            .map(|(n, a)| GoaAccount::google(&format!("account_1763000000_{n}"), a)),
    );
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    World {
        bus,
        dovecot,
        _goa: goa,
        proxy,
    }
}

impl World<'_, '_> {
    /// The daemon on the bench's bus, speaking French, with `vars`.
    async fn daemon(&self, bench: &Bench, vars: &[(&str, &str)]) -> Daemon {
        self.daemon_at(bench, &owl_bench::ours("hocus-owl-daemon"), vars)
            .await
    }

    /// The same, the daemon at `program`.
    async fn daemon_at(&self, bench: &Bench, program: &Path, vars: &[(&str, &str)]) -> Daemon {
        let imap = self.proxy.addr().to_string();
        let mut all = vec![
            ("DBUS_SESSION_BUS_ADDRESS", self.bus.address()),
            ("OWL_TEST_IMAP", imap.as_str()),
            ("LANG", "fr_FR.UTF-8"),
        ];
        all.extend_from_slice(vars);
        bench.start_program(program, &all).await
    }

    /// New mail, now.
    fn arrives(&self, mails: &[Vec<u8>]) -> Vec<u32> {
        self.arrives_at(mails, now())
    }

    fn arrives_at(&self, mails: &[Vec<u8>], at: i64) -> Vec<u32> {
        let dated: Vec<(&[u8], i64)> = mails.iter().map(|m| (m.as_slice(), at)).collect();
        self.dovecot.append(INBOX, &dated)
    }

    /// Where the message of `uid` in INBOX is now, by its Gmail id.
    fn where_is(&self, msgid: u64) -> Option<(&'static str, u32)> {
        // One read per mailbox: the background process may move the mail
        // between listing a mailbox's UIDs and asking for one's id.
        ["INBOX", "Archive"].into_iter().find_map(|mailbox| {
            self.dovecot
                .msgids(mailbox)
                .into_iter()
                .find(|(_, id)| *id == msgid)
                .map(|(uid, _)| (mailbox, uid))
        })
    }

    async fn in_inbox(&self, daemon: &Daemon, msgid: u64, want: bool) {
        let deadline = Instant::now() + PATIENCE;
        while self.where_is(msgid).map(|(m, _)| m == "INBOX") != Some(want) {
            assert!(
                Instant::now() < deadline,
                "the mail is not {} the inbox on the server\n{}",
                if want { "in" } else { "out of" },
                daemon.log()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// Each account added through GNOME's accounts and copied, up to date.
async fn copied(daemon: &Daemon, accounts: &[(&str, &str, Presence)]) -> Client {
    let user = daemon.connect(Origin::Cli, None).await;
    for (name, address, presence) in accounts {
        let added = user
            .add_account(name, address, SignInMethod::Goa, *presence, None)
            .await
            .unwrap_or_else(|e| panic!("{name} not added: {e}\n{}", daemon.log()));
        user.start_copy(added.account).await.unwrap();
    }
    up_to_date(daemon, &user, accounts.len()).await;
    user
}

async fn up_to_date(daemon: &Daemon, user: &Client, n: usize) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = user.status().await.unwrap();
        let done = status.accounts.len() == n
            && status.accounts.iter().all(|a| {
                a.sync
                    .as_ref()
                    .is_some_and(|s| s.state == SyncState::UpToDate)
            });
        if done {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "not up to date: {status:?}\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The number of messages an account's store holds whole.
fn whole(bench: &Bench, account: &str) -> i64 {
    rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row(
        "SELECT count(*) FROM messages WHERE content = 'full'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

async fn until_whole(bench: &Bench, daemon: &Daemon, account: &str, n: i64) {
    let deadline = Instant::now() + PATIENCE;
    while whole(bench, account) < n {
        assert!(
            Instant::now() < deadline,
            "{account} holds {} whole, not {n}\n{}",
            whole(bench, account),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Nothing of the mail in the daemon's log.
fn private(daemon: &Daemon) {
    let log = daemon.log();
    for word in PRIVATE {
        assert!(!log.contains(word), "the log holds \"{word}\":\n{log}");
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

/// The account's journal: each record's kind, state and label.
fn journal(bench: &Bench, account: &str) -> Vec<(String, String, Option<String>, Option<i64>)> {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.prepare(
        "SELECT kind, state, json_extract(args, '$.label'), json_extract(args, '$.until')
         FROM journal ORDER BY id",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn a_person_s_mail_notifies_once_and_nothing_else_does() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL, PERSO, ARCHIVES]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let user = copied(
        &daemon,
        &[
            notify("Travail", TRAVAIL),
            ("Perso", PERSO, Presence::Window),
            ("Archives", ARCHIVES, Presence::OnDemand),
        ],
    )
    .await;
    // The first copy's mail, written to each directly: none.
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.calls(), [], "the first copy's mail notifies");

    // In one catch-up: a list's, one in Cc, a suspect one, one over a day
    // old, and the one a person writes to every account directly.
    let everyone = [TRAVAIL, PERSO, ARCHIVES];
    world.arrives_at(&[mail(1, &everyone, &[], "")], now() - DAY - 600);
    world.arrives(&[
        newsletter(1, TRAVAIL),
        mail(2, &["someone@example.com"], &everyone, ""),
        suspect(TRAVAIL),
        mail(3, &everyone, &[], ""),
    ]);
    let sent = server.nth(&daemon, 0).await;
    assert_eq!(
        sent,
        Notified {
            id: sent.id,
            replaces: 0,
            app: "hocus-owl".to_owned(),
            icon: String::new(),
            summary: "Gérard Lenoir".to_owned(),
            body: "Le devis du portail 3".to_owned(),
            actions: ["default", "", "later", "Dans 3 h", "archive", "Ranger"]
                .map(str::to_owned)
                .to_vec(),
            category: Some("email.arrived".to_owned()),
            urgency: Some(1),
            transient: Some(false),
            image: Some((48, 48)),
            expire: -1,
        }
    );
    // Archives, on demand, takes the mail when asked: never a notification.
    user.call(Request::CatchUp {
        account: id("archives"),
    })
    .await
    .unwrap();
    until_whole(&bench, &daemon, "archives", 6).await;
    until_whole(&bench, &daemon, "perso", 6).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.notified().len(), 1, "{:#?}", server.calls());

    // Dismissed: nothing more, and nothing closed.
    server.dismiss(sent.id).await;
    let deadline = Instant::now() + PATIENCE;
    loop {
        let open = user.status().await.unwrap().notifications.map(|n| n.open);
        if open == Some(0) {
            break;
        }
        assert!(Instant::now() < deadline, "still held: {open:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Started again: nothing told again.
    daemon.stop().await;
    let daemon = world.daemon(&bench, &[]).await;
    let user = daemon.connect(Origin::Cli, None).await;
    up_to_date(&daemon, &user, 3).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.notified().len(), 1, "{:#?}", server.calls());
    assert_eq!(
        server.closed(),
        Vec::<u32>::new(),
        "a dismissed one is not ours to close"
    );
    private(&daemon);
}

#[tokio::test(flavor = "current_thread")]
async fn the_mark_notifies_and_a_reply_replaces_it() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    user.call(Request::SetAccount {
        account: id("travail"),
        name: None,
        colour: None,
        presence: None,
        set_apart_secrets: None,
        set_apart_confidential: None,
        agents_do: Some(AgentsDo::Tidy),
        archive_folder: None,
        display_name: None,
    })
    .await
    .unwrap();
    user.set_agents_rights("travail", AgentsRead::All)
        .await
        .unwrap();

    // In Cc: not important, no notification.
    let uid = world.arrives(&[mail(1, &["someone@example.com"], &[TRAVAIL], "")])[0];
    until_whole(&bench, &daemon, "travail", 2).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.calls(), []);

    // S7: the assistant marks it important.
    let conversation = conversation(&bench, "travail", 1);
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    agent
        .gesture(
            id("travail"),
            Gesture::on(GestureKind::MarkImportant, vec![conversation]),
        )
        .await
        .unwrap();
    let marked = server.nth(&daemon, 0).await;
    assert_eq!(marked.body, "Le devis du portail 1");

    // A reply in the conversation: the same notification, its newest.
    world.proxy.freeze();
    let reply = world.arrives(&[mail(2, &["someone@example.com"], &[TRAVAIL], "")])[0];
    world.proxy.gmail_layer().thread(
        world.dovecot.msgid(INBOX, reply),
        world.dovecot.msgid(INBOX, uid),
    );
    world.proxy.thaw();
    let replaced = server.nth(&daemon, 1).await;
    assert_eq!(
        (replaced.id, replaced.replaces, replaced.body.as_str()),
        (marked.id, marked.id, "Le devis du portail 2")
    );
    private(&daemon);
}

#[tokio::test(flavor = "current_thread")]
async fn a_window_in_front_holds_back_and_looking_closes_its_account_s_only() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL, PERSO]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let _user = copied(
        &daemon,
        &[notify("Travail", TRAVAIL), notify("Perso", PERSO)],
    )
    .await;
    let window = daemon.connect(Origin::Window, None).await;
    window
        .window_state(true, Some(id("travail")))
        .await
        .unwrap();

    // In front on Travail: Perso's only, named, as two accounts notify.
    world.arrives(&[mail(1, &[TRAVAIL, PERSO], &[], "")]);
    let perso = server.nth(&daemon, 0).await;
    assert_eq!(perso.summary, "Gérard Lenoir · Perso");
    until_whole(&bench, &daemon, "travail", 2).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.notified().len(), 1, "{:#?}", server.calls());

    // Behind other windows: both.
    window
        .window_state(false, Some(id("travail")))
        .await
        .unwrap();
    world.arrives(&[mail(2, &[TRAVAIL, PERSO], &[], "")]);
    server.nth(&daemon, 2).await;
    let notified = server.notified();
    let travail = notified
        .iter()
        .find(|n| n.summary == "Gérard Lenoir · Travail")
        .expect("Travail's")
        .id;
    let perso_again = notified[1..]
        .iter()
        .find(|n| n.summary == "Gérard Lenoir · Perso")
        .expect("Perso's")
        .id;
    assert_ne!(perso_again, perso.id, "another conversation");

    // Looking at Travail closes Travail's alone.
    window
        .window_state(true, Some(id("travail")))
        .await
        .unwrap();
    server.closes(&daemon, travail).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.closed(), [travail]);
    // Then Perso, in the same window: Perso's.
    window.window_state(true, Some(id("perso"))).await.unwrap();
    server
        .until(&daemon, "Perso's closed", |calls| {
            calls.contains(&Call::Close(perso.id)) && calls.contains(&Call::Close(perso_again))
        })
        .await;

    // An agent does not say where a window is.
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    let refused = agent
        .call(Request::WindowState {
            focused: true,
            account: Some(id("perso")),
        })
        .await;
    assert!(
        matches!(&refused, Err(owl_link::CallError::Answer(p)) if p.code == "not_allowed"),
        "{refused:?}"
    );
    private(&daemon);
}

#[tokio::test(flavor = "current_thread")]
async fn read_on_the_phone_its_notification_closes() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let _user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    let uid = world.arrives(&[mail(1, &[TRAVAIL], &[], "")])[0];
    let sent = server.nth(&daemon, 0).await;
    world.dovecot.phone().flag(INBOX, uid, "\\Seen");
    server.closes(&daemon, sent.id).await;
    private(&daemon);
}

#[tokio::test(flavor = "current_thread")]
async fn ranger_archives_what_it_showed_and_annuler_puts_it_back() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let _user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    let uid = world.arrives(&[mail(1, &[TRAVAIL], &[], "")])[0];
    let msgid = world.dovecot.msgid(INBOX, uid);
    let sent = server.nth(&daemon, 0).await;

    // A mail of the conversation arrives after it, read: it stays.
    world.proxy.freeze();
    let later = world.arrives(&[mail(2, &[TRAVAIL], &[], "")])[0];
    let later_id = world.dovecot.msgid(INBOX, later);
    world.proxy.gmail_layer().thread(later_id, msgid);
    world.dovecot.phone().flag(INBOX, later, "\\Seen");
    world.proxy.thaw();
    until_whole(&bench, &daemon, "travail", 3).await;
    tokio::time::sleep(SETTLE).await;

    server.action(sent.id, "archive").await;
    server.closes(&daemon, sent.id).await;
    let undo = server.nth(&daemon, 1).await;
    let shown = Instant::now();
    assert_eq!(
        (
            undo.summary.as_str(),
            undo.body.as_str(),
            undo.actions.clone(),
            undo.transient
        ),
        (
            "Lue et rangée",
            "Le devis du portail 1",
            vec!["undo".to_owned(), "Annuler".to_owned()],
            Some(true)
        )
    );
    world.in_inbox(&daemon, msgid, false).await;
    assert_eq!(world.where_is(later_id).map(|(m, _)| m), Some("INBOX"));
    let records = journal(&bench, "travail");
    assert_eq!(records[0].0, "archive", "{records:?}");

    // Its Annuler lasts the toast's 10 seconds; then `z` in the window
    // undoes it like any gesture.
    server.closes(&daemon, undo.id).await;
    let lasted = shown.elapsed();
    assert!(
        (Duration::from_secs(9)..Duration::from_secs(13)).contains(&lasted),
        "closed after {lasted:?}"
    );
    let window = daemon.connect(Origin::Window, None).await;
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(undone.words, "Undone: 1 conversation read and archived");
    world.in_inbox(&daemon, msgid, true).await;
    let records = journal(&bench, "travail");
    assert_eq!(
        records.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        ["archive", "move_to_inbox"],
        "{records:?}"
    );
    private(&daemon);
}

/// Hours east of Greenwich at which it is 22:xx now.
fn evening_east() -> i64 {
    let hour = now().rem_euclid(DAY) / 3600;
    (22 - hour + 36).rem_euclid(24) - 12
}

#[tokio::test(flavor = "current_thread")]
async fn dans_3_h_comes_back_tomorrow_from_an_evening_click() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let server = Server::start(&bus, true).await;
    let east = evening_east();
    // East of Greenwich is negative in POSIX's TZ.
    let zone = format!("OWL{}", -east);
    let daemon = world.daemon(&bench, &[("TZ", zone.as_str())]).await;
    let _user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    let uid = world.arrives(&[mail(1, &[TRAVAIL], &[], "")])[0];
    let msgid = world.dovecot.msgid(INBOX, uid);
    let sent = server.nth(&daemon, 0).await;

    let clicked = now();
    server.action(sent.id, "later").await;
    let undo = server.nth(&daemon, 1).await;
    let records = journal(&bench, "travail");
    let (kind, _, label, until) = records[0].clone();
    assert_eq!(kind, "later");
    let until = until.unwrap();
    assert_eq!(until % 60, 0, "to the minute");
    let minute = clicked - clicked % 60;
    assert!(
        [minute, minute + 60].contains(&(until - 3 * 3600)),
        "{until} is not three hours from {clicked}"
    );
    // The day of that time, in the zone: tomorrow there.
    let offset = east * 3600;
    let local = until + offset;
    let day = chrono::DateTime::from_timestamp(local, 0)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string();
    let tomorrow = chrono::DateTime::from_timestamp(clicked + offset + DAY, 0)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(day, tomorrow);
    assert_eq!(label.as_deref(), Some(format!("Plus tard/{day}").as_str()));
    let at = chrono::DateTime::from_timestamp(local, 0).unwrap();
    assert_eq!(
        undo.summary,
        format!("Revient demain {}", at.format("%-H:%M"))
    );
    assert_eq!(undo.transient, Some(true));
    world.in_inbox(&daemon, msgid, false).await;
    let keyword = owl_bench::label_keyword(&format!("Plus tard/{day}"));
    let (mailbox, now_uid) = world.where_is(msgid).unwrap();
    assert!(
        world
            .dovecot
            .flags(mailbox, now_uid)
            .unwrap()
            .contains(&keyword)
    );

    // Annuler: back in the inbox, the label gone.
    server.action(undo.id, "undo").await;
    server.closes(&daemon, undo.id).await;
    world.in_inbox(&daemon, msgid, true).await;
    let deadline = Instant::now() + PATIENCE;
    loop {
        let (mailbox, uid) = world.where_is(msgid).unwrap();
        if !world
            .dovecot
            .flags(mailbox, uid)
            .unwrap()
            .contains(&keyword)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the label stays\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let records = journal(&bench, "travail");
    assert_eq!(
        records.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        ["later", "move_to_inbox"],
        "{records:?}"
    );
    private(&daemon);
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

#[tokio::test(flavor = "current_thread")]
async fn a_click_opens_the_conversation_with_the_compositor_s_token() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let server = Server::start(&bus, true).await;
    let (program, log) = window_program(&bench);
    let daemon = world
        .daemon(&bench, &[("OWL_TEST_WINDOW", program.to_str().unwrap())])
        .await;
    let _user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    world.arrives(&[mail(1, &[TRAVAIL], &[], "")]);
    let first = server.nth(&daemon, 0).await;
    let first_conversation = conversation(&bench, "travail", 1);

    // No window: one started on it, with the token; its notifications go.
    server.click(first.id, "token-1").await;
    assert_eq!(
        started(&log).await,
        format!("started --account travail --conversation {first_conversation} token=token-1\n")
    );
    server.closes(&daemon, first.id).await;

    // A window connected is told.
    let window = daemon.connect(Origin::Window, None).await;
    world.arrives(&[mail(2, &[TRAVAIL], &[], "")]);
    let second = server.nth(&daemon, 1).await;
    server.click(second.id, "token-2").await;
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
            account: Some(id("travail")),
            conversation: Some(conversation(&bench, "travail", 2)),
            activation_token: Some("token-2".to_owned()),
        }
    );
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 1);
    private(&daemon);
}

#[tokio::test(flavor = "current_thread")]
async fn five_at_once_make_one_without_buttons() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let server = Server::start(&bus, true).await;
    let daemon = world.daemon(&bench, &[]).await;
    let _user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    world.proxy.freeze();
    let mails: Vec<Vec<u8>> = (1..=5).map(|n| mail(n, &[TRAVAIL], &[], "")).collect();
    world.arrives(&mails);
    world.proxy.thaw();
    let grouped = server.nth(&daemon, 0).await;
    assert_eq!(grouped.summary, "Travail\u{202F}: 5 mails importants");
    assert_eq!(grouped.body, "Gérard Lenoir");
    assert_eq!(grouped.actions, ["default", ""]);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.notified().len(), 1, "{:#?}", server.calls());
    private(&daemon);
}

#[tokio::test(flavor = "current_thread")]
async fn without_a_server_nothing_waits_and_sigterm_closes_what_is_open() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let daemon = world.daemon(&bench, &[]).await;
    let _user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    let status = |bench: &Bench| {
        let out = bench
            .sandbox
            .ours("hocus-owl")
            .arg("status")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(
        status(&bench).contains("Notifications: no server\n"),
        "{}",
        status(&bench)
    );
    world.arrives(&[mail(1, &[TRAVAIL], &[], "")]);
    until_whole(&bench, &daemon, "travail", 2).await;
    tokio::time::sleep(SETTLE).await;

    // A server without buttons appears: what came before is not queued.
    let server = Server::start(&bus, false).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.calls(), []);
    world.arrives(&[mail(2, &[TRAVAIL], &[], "")]);
    let sent = server.nth(&daemon, 0).await;
    assert_eq!(sent.body, "Le devis du portail 2");
    assert_eq!(sent.actions, Vec::<String>::new());
    assert!(
        status(&bench).contains("Notifications: 1 open (Fake 1.0)\n"),
        "{}",
        status(&bench)
    );

    // Gone, then back: the next mail goes to the new one.
    let (calls, next) = server.stop().await;
    tokio::time::sleep(SETTLE).await;
    let server = Server::again(&bus, true, calls, next).await;
    tokio::time::sleep(SETTLE).await;
    world.arrives(&[mail(3, &[TRAVAIL], &[], "")]);
    let third = server.nth(&daemon, 1).await;
    assert_eq!(third.body, "Le devis du portail 3");
    assert_eq!(third.replaces, 0);

    // SIGTERM: what it holds is closed before it ends, nothing else.
    daemon.signal(Signal::TERM);
    let mut daemon = daemon;
    daemon.ended().await;
    assert_eq!(server.closed(), [third.id]);
    private(&daemon);
}

/// Daily-use.md, section 3.5: an upgrade closes none of its notifications;
/// the new process holds them, so a click on one after it acts there.
#[tokio::test(flavor = "current_thread")]
async fn an_upgrade_closes_none_and_a_click_after_acts_in_the_new_process() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let world = world(&bench, &bus, &[TRAVAIL]);
    let server = Server::start(&bus, true).await;
    let (window, log) = window_program(&bench);
    let installed = bench.sandbox.install("hocus-owl-daemon");
    let mut vars = crate::upgrade::OLD_VARS.to_vec();
    vars.push(("OWL_TEST_WINDOW", window.to_str().unwrap()));
    let mut daemon = world.daemon_at(&bench, &installed, &vars).await;
    let _user = copied(&daemon, &[notify("Travail", TRAVAIL)]).await;
    world.arrives(&[mail(1, &[TRAVAIL], &[], "")]);
    let first = server.nth(&daemon, 0).await;

    bench
        .sandbox
        .replace("hocus-owl-daemon", &owl_bench::ours("hocus-owl-daemon"));
    daemon.upgraded().await;
    daemon.logged("the notifications handed over, taken").await;
    let user = daemon.connect(Origin::Cli, None).await;
    let status = user.status().await.unwrap();
    assert_eq!(status.notifications.map(|n| n.open), Some(1));
    assert_eq!(server.closed(), Vec::<u32>::new(), "closed by the upgrade");
    assert!(
        !bench.paths.runtime_dir().join("handover.json").exists(),
        "the handover is left"
    );

    // A click after: the new process opens the conversation, then closes it.
    server.click(first.id, "token-1").await;
    assert_eq!(
        started(&log).await,
        format!(
            "started --account travail --conversation {} token=token-1\n",
            conversation(&bench, "travail", 1)
        )
    );
    server.closes(&daemon, first.id).await;
    private(&daemon);
}
