//! Adding an account and signing one in again (window-reading.md,
//! sections 8 and 10), through the simulator, against the bench's
//! background process: Dovecot behind the proxy's Gmail layer, the fake
//! GNOME accounts, the private keyring. Each request in order, nothing
//! written before "Suivant", a sheet closed at step 2 leaving no trace,
//! each refusal in the catalogue's words, "Pas maintenant" leaving the
//! copy waiting with its banner, a refused sign-in mended both ways. "Un
//! serveur de courrier" on a plain Dovecot with the SMTP responder and a
//! test's DNS (opening.md section 3.3): an address at Microsoft refused in
//! words, both servers found, changed behind "Modifier", and kept.

/// A plain server's account added through "Un serveur de courrier": an
/// address whose mail is at Microsoft is refused in words and signs in
/// nowhere; another's servers are found from its DNS and shown, then
/// "Modifier" shows them as fields with the name it signs in with; what
/// the sign-in asks carries them, and "Suivant" keeps them.
#[tokio::test]
async fn a_mail_server_s_servers_found_changed_behind_modifier_and_kept() {
    use owl_bench::{Smtp, SmtpSetup, SmtpTls};

    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::start(dovecot.addr());
    let smtp = Smtp::start(SmtpSetup {
        tls: SmtpTls::StartTls,
        ..SmtpSetup::default()
    });
    let certificate = bench.sandbox.root().join("smtp.der");
    fs::write(&certificate, smtp.certificate_der()).unwrap();
    let dns = bench.sandbox.root().join("dns.json");
    fs::write(
        &dns,
        r#"{
            "srv": {"_submission._tcp.club.example": [{"priority": 0, "weight": 1, "port": 587, "target": "smtp.club.example."}]},
            "mx": {"cabinet-durand.example": ["cabinet-durand-example.mail.protection.outlook.com."]}
        }"#,
    )
    .unwrap();
    let (imap, submission) = (proxy.addr().to_string(), smtp.addr().to_string());
    let _daemon = bench
        .start_daemon_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
            ("OWL_TEST_SMTP", &submission),
            ("OWL_TEST_SMTP_CERT", certificate.to_str().unwrap()),
            ("OWL_TEST_DNS", dns.to_str().unwrap()),
        ])
        .await;
    let recorder = Recorder::start(
        bench.sandbox.root().join("recorder.sock"),
        bench.paths.socket(),
    );
    let started = bench.sandbox.root().join("started");
    let mut w = Driven::start(&bench, recorder.socket(), noting_desktop(&bench, &started));
    w.until("the first-start sheet, a server only", |w| {
        shows(w, words::SERVER_ONLY.get(FR))
    })
    .await;
    w.click(words::MAIL_SERVER_LINE.get(FR));
    assert_eq!(add_at(&w.window), Some(At::MailServer));

    // At Microsoft: said, nothing to sign in to.
    w.type_into(ids::address(), "alex@cabinet-durand.example");
    w.until("refused in words", |w| {
        w.sheets().add().is_some_and(add::Add::at_microsoft)
    })
    .await;
    assert!(w.shows(&words::microsoft(FR, "cabinet-durand.example")));
    w.type_into(ids::password(), owl_bench::PASSWORD);
    w.update(Message::Sheet(Msg::Add(add::Msg::SignIn)));
    assert!(recorder.requests("try_sign_in").is_empty());

    // Fastmail-like: both servers found, by the domain's DNS.
    w.update(Message::Sheet(Msg::Add(add::Msg::Address(String::new()))));
    w.type_into(ids::address(), "tresorier@club.example");
    w.update(Message::Sheet(Msg::Add(add::Msg::FindNow)));
    w.until("the servers found", |w| {
        let add = w.sheets().add();
        add.and_then(add::Add::server) == Some("imap.club.example:993")
            && add.and_then(add::Add::smtp) == Some("smtp.club.example:587")
    })
    .await;
    assert!(w.shows("imap.club.example"));
    assert!(w.shows("smtp.club.example:587"));
    assert!(w.shows(words::SERVERS_FOUND.get(FR)));
    // "Modifier": the three fields, the name it signs in with the address
    // until changed.
    w.click(words::EDIT.get(FR));
    assert!(w.shows(words::SMTP_SERVER.get(FR)));
    assert!(w.shows("tresorier@club.example"));
    w.update(Message::Sheet(Msg::Add(add::Msg::User(
        owl_bench::USER.to_owned(),
    ))));
    w.click(sheet::SIGN_IN.get(FR));
    w.until("signed in, surveyed", |w| {
        w.sheets().add().is_some_and(add::Add::surveyed_now)
    })
    .await;
    match &recorder.requests("try_sign_in")[..] {
        [
            Request::Account(AccountRequest::TrySignIn {
                address,
                server,
                smtp,
                smtp_tls,
                user,
                ..
            }),
        ] => {
            assert_eq!(address, "tresorier@club.example");
            assert_eq!(server.as_deref(), Some("imap.club.example:993"));
            assert_eq!(smtp.as_deref(), Some("smtp.club.example:587"));
            assert_eq!(*smtp_tls, Some(owl_config::SmtpTls::Starttls));
            assert_eq!(user.as_deref(), Some(owl_bench::USER));
        }
        other => panic!("{other:?}"),
    }
    w.type_into(ids::name(), "Club");
    w.click(sheet::NEXT.get(FR));
    w.until("Avant de copier", |w| add_at(w) == Some(At::Before))
        .await;
    let config = bench.config();
    for kept in [
        "imap = \"imap.club.example:993\"",
        "smtp = \"smtp.club.example:587\"",
        "smtp-tls = \"starttls\"",
        "user = \"owl\"",
    ] {
        assert!(config.contains(kept), "{kept}\n{config}");
    }
    assert!(
        !smtp.lines().iter().any(|l| l.line.starts_with("AUTH")),
        "a probe signs in to nothing"
    );
}

use std::fs;

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy, Refusal};
use owl_config::Presence;
use owl_link::{AccountRequest, AddAccount, AppPassword, Request, SyncState};
use owl_secrets::{Keyring, Secret};
use owl_store::{CopyPhase, Options, Store, SyncState as CopyState};
use owl_window::Message;
use owl_window::sheets::add::{self, At};
use owl_window::sheets::reconnect::At as Again;
use owl_window::sheets::{Msg, ids};
use owl_words::{Lang, add as words, reconnect, sheet, sign_in, state};

use crate::common::{Bench, add_at, id, run};
use crate::driven::{Driven, Recorder, noted, noting_desktop, shows};

const FR: Lang = Lang::French;
const ADA: &str = "_adalovelace@gmail.com";
const ADA_GOA: &str = "_Ada.Lovelace@gmail.com";
const BRUNO: &str = "_bruno@gmail.com";
/// Gmail's app passwords look like this.
const PASSWORD: &str = "abcd efgh ijkl mnop";
const BRUNO_PASSWORD: &str = "qrst uvwx yzab cdef";
const GOA_1: &str = "account_1763000000_0";
const GOA_2: &str = "account_1763000000_1";

/// What the sheets ask of the background process.
const SHEETS: [&str; 8] = [
    "desktop_accounts",
    "find_server",
    "try_sign_in",
    "forget_attempt",
    "add_account",
    "set_account",
    "start_copy",
    "reconnect",
];

/// The stores on disk, by folder.
fn stores(bench: &Bench) -> Vec<String> {
    let Ok(entries) = fs::read_dir(bench.paths.data_dir()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(Result::unwrap)
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

async fn app_password(keys: &Keyring, account: &str) -> Option<Secret> {
    keys.app_password(&id(account)).await.unwrap()
}

fn refusal(window: &owl_window::Window) -> Option<String> {
    let sheets = window.sheets();
    sheets
        .add()
        .and_then(|a| a.refusal())
        .or_else(|| sheets.reconnect().and_then(|r| r.refusal()))
        .map(str::to_owned)
}

#[tokio::test]
async fn an_account_added_from_gnome_s_accounts_waits_for_the_go() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let goa = FakeGoa::start(bus, [GoaAccount::google(GOA_1, ADA_GOA)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let _daemon = bench.start_daemon_on(bus, &proxy).await;
    let recorder = Recorder::start(
        bench.sandbox.root().join("recorder.sock"),
        bench.paths.socket(),
    );
    let started = bench.sandbox.root().join("started");
    let mut w = Driven::start(&bench, recorder.socket(), noting_desktop(&bench, &started));

    // No account: the first-start sheet, GNOME's account in it, no
    // "Annuler", and nothing closes it.
    w.until("the first-start sheet lists GNOME's accounts", |w| {
        shows(w, ADA_GOA)
    })
    .await;
    assert!(w.shows(words::TITLE_FIRST.get(FR)));
    assert!(!w.shows(sheet::CANCEL.get(FR)));
    w.click_outside();
    w.update(Message::Sheet(Msg::Close));
    assert_eq!(add_at(&w.window), Some(At::Which));

    // Not there: GNOME's Settings started, the account waited for.
    w.click(words::ADD_ONLINE.get(FR));
    assert_eq!(add_at(&w.window), Some(At::Gnome));
    w.until("GNOME's Settings started", |_| {
        noted(&started).contains("online-accounts")
    })
    .await;
    goa.add(GoaAccount::google(GOA_2, BRUNO));
    w.until("the account added in GNOME, picked", |w| {
        add_at(w) == Some(At::Which) && shows(w, BRUNO)
    })
    .await;

    // Signed in and surveyed: nothing written yet.
    w.click(sheet::SIGN_IN.get(FR));
    w.until("signed in, surveyed", |w| {
        w.sheets().add().is_some_and(add::Add::surveyed_now)
    })
    .await;
    assert!(w.shows(&words::connected(FR, BRUNO)));
    assert_eq!(refusal(&w.window), None, "the survey");
    let keys = Keyring::on(bus.connection().await);
    assert_eq!(bench.config(), "", "the configuration before Suivant");
    assert_eq!(
        stores(&bench),
        Vec::<String>::new(),
        "a store before Suivant"
    );

    // Named, then written: only now.
    w.type_into(ids::name(), "Perso");
    w.click(owl_words::account::ON_DEMAND.get(FR));
    w.click(sheet::NEXT.get(FR));
    w.until("Avant de copier", |w| add_at(w) == Some(At::Before))
        .await;
    assert!(w.shows(&words::before_title(FR, "Perso")));
    let written = bench.config();
    for line in [
        "id = \"perso\"",
        "name = \"Perso\"",
        &format!("goa-account = \"{GOA_2}\""),
        "presence = \"on-demand\"",
        "sign-in = \"goa\"",
    ] {
        assert!(written.contains(line), "\"{line}\" not in:\n{written}");
    }
    assert_eq!(stores(&bench), ["perso"]);
    assert_eq!(
        app_password(&keys, "perso").await,
        None,
        "GOA keeps no password"
    );

    // "Pas maintenant": the copy waits, its banner says so.
    w.click(sheet::NOT_NOW.get(FR));
    assert!(!w.window.sheets().is_open());
    // The accounts' event may come after the sheet's close.
    w.until("the account shown", |w| w.current() == Some(&id("perso")))
        .await;
    let waiting = state::banner::waiting_to_start(FR, "Perso");
    w.until("the copy waiting, its banner", |w| shows(w, &waiting))
        .await;
    assert_eq!(
        w.window.state(&id("perso")).map(|s| s.state),
        Some(SyncState::WaitingToStart)
    );

    // "Voir avant de copier": its facts again, from its store.
    w.until("its store open", |w| w.store(&id("perso")).is_some())
        .await;
    w.click(state::action::SEE_BEFORE_COPYING.get(FR));
    w.until("Avant de copier again", |w| add_at(w) == Some(At::Before))
        .await;
    assert!(!w.shows(sheet::BACK.get(FR)), "no step to go back to");
    w.click(words::START.get(FR));
    w.until("the copy started", |w| {
        !w.sheets().is_open()
            && w.state(&id("perso"))
                .is_some_and(|s| s.state != SyncState::WaitingToStart)
    })
    .await;

    assert_eq!(
        recorder.asked(&SHEETS),
        [
            "desktop_accounts",
            "try_sign_in",
            "add_account",
            "start_copy"
        ]
    );
    match &recorder.requests("try_sign_in")[..] {
        [
            Request::Account(AccountRequest::TrySignIn {
                address,
                goa_account,
                app_password: None,
                ..
            }),
        ] => {
            assert_eq!(address, BRUNO);
            assert_eq!(goa_account.as_deref(), Some(GOA_2));
        }
        other => panic!("{other:?}"),
    }
    match &recorder.requests("add_account")[..] {
        [
            Request::Account(AccountRequest::AddAccount(AddAccount::Attempt {
                name,
                presence,
                ..
            })),
        ] => {
            assert_eq!(name, "Perso");
            assert_eq!(*presence, Presence::OnDemand);
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn an_imap_server_found_refused_then_added_and_a_second_closed_at_step_2() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French)
            .app_password(ADA, PASSWORD)
            .app_password(BRUNO, BRUNO_PASSWORD),
    );
    let layer = proxy.gmail_layer();
    // No GNOME accounts on this bus.
    let _daemon = bench.start_daemon_on(bus, &proxy).await;
    let recorder = Recorder::start(
        bench.sandbox.root().join("recorder.sock"),
        bench.paths.socket(),
    );
    let started = bench.sandbox.root().join("started");
    let mut w = Driven::start(&bench, recorder.socket(), noting_desktop(&bench, &started));
    let keys = Keyring::on(bus.connection().await);

    // Without GNOME's accounts, no such block: a mail server only.
    w.until("the first-start sheet, a server only", |w| {
        shows(w, words::SERVER_ONLY.get(FR))
    })
    .await;
    assert!(!w.shows(words::DESKTOP.get(FR)));
    w.click(words::MAIL_SERVER_LINE.get(FR));
    assert_eq!(add_at(&w.window), Some(At::MailServer));

    // The server found from the address; Gmail's app password said.
    w.type_into(ids::address(), ADA);
    w.until("the server found", |w| {
        w.sheets().add().and_then(add::Add::server) == Some("imap.gmail.com:993")
    })
    .await;
    // Both servers shown, Gmail's own submission server beside its IMAP.
    assert!(w.shows(words::SERVERS.get(FR)));
    assert!(w.shows("imap.gmail.com"));
    assert_eq!(
        w.window.sheets().add().and_then(add::Add::smtp),
        Some("smtp.gmail.com:465")
    );
    let password = |w: &mut Driven, text: &str| {
        w.update(Message::Sheet(Msg::Add(add::Msg::Password(
            AppPassword::new(""),
        ))));
        w.type_into(ids::password(), text);
    };

    // Each refusal in its words, under the fields.
    password(&mut w, "not-the-app-password");
    w.click(sheet::SIGN_IN.get(FR));
    let refused = sign_in::password_refused(
        FR,
        sign_in::PasswordRefused {
            service: "Gmail",
            address: ADA,
        },
    );
    w.until("refused", |w| refusal(w).is_some()).await;
    assert_eq!(refusal(&w.window), Some(refused.clone()));
    layer.refuse_logins(Some(Refusal::AppPasswordRequired));
    password(&mut w, PASSWORD);
    w.click(sheet::SIGN_IN.get(FR));
    let required = sign_in::app_password_required(
        FR,
        sign_in::AppPasswordRequired {
            service: "Gmail",
            address: ADA,
        },
    );
    w.until("an app password required", |w| {
        refusal(w).as_deref() == Some(required.as_str())
    })
    .await;
    layer.refuse_logins(None);

    // Signed in: named, written, copied.
    w.click(sheet::SIGN_IN.get(FR));
    w.until("signed in, surveyed", |w| {
        w.sheets().add().is_some_and(add::Add::surveyed_now)
    })
    .await;
    assert_eq!(bench.config(), "", "the configuration before Suivant");
    assert_eq!(
        app_password(&keys, "travail").await,
        None,
        "the keyring before Suivant"
    );
    w.type_into(ids::name(), "Travail");
    w.click(sheet::NEXT.get(FR));
    w.until("Avant de copier", |w| add_at(w) == Some(At::Before))
        .await;
    assert!(bench.config().contains("sign-in = \"app-password\""));
    assert_eq!(
        app_password(&keys, "travail").await,
        Some(Secret::new(PASSWORD))
    );
    w.click(words::START.get(FR));
    w.until("closed", |w| !w.sheets().is_open()).await;

    // Another, closed at step 2: no trace.
    let before = (bench.config(), stores(&bench));
    w.update(Message::Sheet(Msg::OpenAdd));
    w.until("the add sheet", |w| shows(w, words::TITLE.get(FR)))
        .await;
    assert!(w.shows(sheet::CANCEL.get(FR)));
    w.click(words::MAIL_SERVER_LINE.get(FR));
    w.type_into(ids::address(), BRUNO);
    w.update(Message::Sheet(Msg::Add(add::Msg::FindNow)));
    w.until("the server found", |w| {
        w.sheets().add().and_then(add::Add::server) == Some("imap.gmail.com:993")
    })
    .await;
    w.type_into(ids::password(), BRUNO_PASSWORD);
    w.click(sheet::SIGN_IN.get(FR));
    w.until("signed in, surveyed", |w| {
        w.sheets().add().is_some_and(add::Add::surveyed_now)
    })
    .await;
    w.type_into(ids::name(), "Bruno");
    w.click_outside();
    assert!(!w.window.sheets().is_open(), "closed by a click outside");
    // The attempt dropped at once, its password with it.
    let forgotten = format!("{}/daemon-1.log", bench.sandbox.root().display());
    w.until("the attempt forgotten", |_| {
        fs::read_to_string(&forgotten)
            .unwrap_or_default()
            .contains("the user closed it")
    })
    .await;
    assert_eq!((bench.config(), stores(&bench)), before);
    assert_eq!(app_password(&keys, "bruno").await, None);

    assert_eq!(
        recorder.asked(&SHEETS),
        [
            "desktop_accounts",
            "find_server",
            "try_sign_in",
            "try_sign_in",
            "try_sign_in",
            "add_account",
            "start_copy",
            "desktop_accounts",
            "find_server",
            "try_sign_in",
            "forget_attempt",
        ]
    );
    assert!(!noted(&started).contains("online-accounts"));
}

/// An account's store, its copy done: it signs in at once.
fn copied(bench: &Bench, account: &str) {
    let mut store = Store::open(&bench.store_dir(account), &id(account), Options::default())
        .unwrap_or_else(|e| panic!("the store does not open: {e}"));
    store
        .set_sync_state(&CopyState {
            phase: CopyPhase::Done,
            ..CopyState::default()
        })
        .unwrap();
}

#[tokio::test]
async fn a_refused_sign_in_mended_through_gnome_and_with_a_new_password() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let goa = FakeGoa::start(
        bus,
        [GoaAccount {
            attention_needed: true,
            ..GoaAccount::google(GOA_1, ADA_GOA)
        }],
    );
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French)
            .tokens(goa.tokens())
            .app_password(BRUNO, BRUNO_PASSWORD),
    );
    let path = bench.paths.config_file();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        format!(
            "version = 1\n\
             [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"{ADA}\"\n\
             goa-account = \"{GOA_1}\"\n\
             [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"{BRUNO}\"\n\
             sign-in = \"app-password\"\n"
        ),
    )
    .unwrap();
    copied(&bench, "travail");
    copied(&bench, "perso");
    let keys = Keyring::on(bus.connection().await);
    keys.store_app_password(&id("perso"), &Secret::new("an-old-app-password"))
        .await
        .unwrap();
    let _daemon = bench.start_daemon_on(bus, &proxy).await;
    let recorder = Recorder::start(
        bench.sandbox.root().join("recorder.sock"),
        bench.paths.socket(),
    );
    let started = bench.sandbox.root().join("started");
    let mut w = Driven::start(&bench, recorder.socket(), noting_desktop(&bench, &started));
    let needs = |w: &owl_window::Window, account: &str| {
        w.state(&id(account))
            .is_some_and(|s| s.state == SyncState::NeedsSignIn)
    };
    w.until("both refused", |w| needs(w, "travail") && needs(w, "perso"))
        .await;

    // Through GNOME's accounts: opened, then asked again each time the
    // window gets the focus back.
    w.update(Message::Sheet(Msg::OpenReconnect(id("travail"))));
    assert!(w.shows(&reconnect::title(FR, "Travail")));
    let attention = sign_in::goa_attention(FR, ADA);
    assert!(w.shows(&attention));
    w.click(state::action::OPEN_ONLINE_ACCOUNTS.get(FR));
    w.until("GNOME's Settings started", |_| {
        noted(&started).contains("online-accounts")
    })
    .await;
    w.update(Message::Sheet(Msg::Focused));
    w.until("still refused", |w| {
        refusal(w).as_deref() == Some(attention.as_str())
    })
    .await;
    assert_eq!(
        w.window.sheets().reconnect().map(|r| r.at()),
        Some(Again::Waiting)
    );
    goa.sign_in_again(GOA_1);
    w.update(Message::Sheet(Msg::Focused));
    w.until("reconnected", |w| {
        w.sheets().reconnect().map(|r| r.at()) == Some(Again::Done)
    })
    .await;
    assert!(w.shows(&reconnect::done_title(FR, "Travail")));
    w.click(sheet::CLOSE.get(FR));
    assert!(!w.window.sheets().is_open());
    w.until("Travail goes on", |w| !needs(w, "travail")).await;

    // With a new password: refused, then taken.
    w.update(Message::Sheet(Msg::OpenReconnect(id("perso"))));
    assert!(w.shows(&reconnect::password_title_gmail(FR, "Perso")));
    w.type_into(ids::new_password(), "not-the-app-password");
    w.click(sheet::SIGN_IN.get(FR));
    let refused = sign_in::password_refused(
        FR,
        sign_in::PasswordRefused {
            service: "Gmail",
            address: BRUNO,
        },
    );
    w.until("refused", |w| {
        refusal(w).as_deref() == Some(refused.as_str())
    })
    .await;
    w.update(Message::Sheet(Msg::Reconnect(
        owl_window::sheets::reconnect::Msg::Password(AppPassword::new("")),
    )));
    w.type_into(ids::new_password(), BRUNO_PASSWORD);
    w.click(sheet::SIGN_IN.get(FR));
    w.until("reconnected", |w| {
        w.sheets().reconnect().map(|r| r.at()) == Some(Again::Done)
    })
    .await;
    assert_eq!(
        app_password(&keys, "perso").await,
        Some(Secret::new(BRUNO_PASSWORD))
    );
    w.click(sheet::CLOSE.get(FR));
    w.until("Perso goes on", |w| !needs(w, "perso")).await;

    assert_eq!(
        recorder.asked(&SHEETS),
        [
            "desktop_accounts",
            "reconnect",
            "reconnect",
            "reconnect",
            "reconnect"
        ]
    );
}

/// While a sheet is open, the list's keys do not reach the list behind
/// it; once closed, they do.
#[tokio::test]
async fn a_sheet_open_takes_the_keyboard() {
    use owl_window::list::{self, Key};

    let bench = Bench::new();
    bench.seed_world("travail", "alex.martin@ondine.example");
    let mut window =
        crate::common::travail_window(&bench, FR, owl_window::theme::Scheme::Dark).await;
    let key = |key| Message::List(list::Message::Key(key));
    let task = window.update(Message::Sheet(Msg::OpenAdd));
    run(&mut window, task).await;
    assert!(window.sheets().is_open());
    let before = (window.list().cursor().cloned(), window.list().opened());
    for k in [
        Key::Next,
        Key::Next,
        Key::Open,
        Key::Expand,
        Key::Previous,
        Key::Back,
    ] {
        let task = window.update(key(k));
        run(&mut window, task).await;
    }
    assert_eq!(
        (window.list().cursor().cloned(), window.list().opened()),
        before,
        "the list moved under the sheet"
    );
    assert!(window.sheets().is_open(), "only Escape closes it");

    let task = window.update(Message::Sheet(Msg::Close));
    run(&mut window, task).await;
    assert!(!window.sheets().is_open());
    let task = window.update(key(Key::Next));
    run(&mut window, task).await;
    assert_ne!(window.list().cursor().cloned(), before.0, "j once closed");
}
