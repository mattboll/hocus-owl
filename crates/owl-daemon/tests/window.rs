//! The background process's requests for the window (window-reading.md,
//! section 14), through the link on the bench: Dovecot behind the proxy's
//! Gmail layer, the fake GNOME accounts, the private keyring, a test's
//! DNS. Nothing is written before `add_account`, nor after an attempt
//! dropped; each setting reaches `config.toml` and the `accounts` event; a
//! removal keeps or erases the copy, GNOME's accounts untouched;
//! `fetch_now` is counted in the ledger; `catch_up` wakes an account on
//! demand; `find_server` goes in its order, the submission server's too,
//! Outlook refused in words; "Modifier les serveurs" tries them before it
//! keeps them; each sign-in case gives its reason.

use std::path::Path;
use std::time::{Duration, Instant};

use owl_bench::{
    Act, Event as ProxyEvent, FakeGoa, Gmail, GoaAccount, Locale, Proxy, Refusal, Smtp, SmtpSetup,
    SmtpTls, Step,
};
use owl_config::{Appearance, Colour, Presence, SignInMethod};
use owl_link::{
    AccountRequest, AccountRights, AccountsAnswer, AddAccount, AddAccountAnswer, AppPassword,
    CallError, Client, DamagedAnswer, DesktopAccountsAnswer, DoneAnswer, Event, FetchNowAnswer,
    FoundBy, FoundServer, GoogleKind, ReadingRequest, ReportAnswer, Request, SettingsRequest,
    ShowAnswer, StatusAnswer, SyncState, TrySignInAnswer, WindowRequest,
};
use owl_secrets::{GoaSignIn, Keyring, Secret};
use owl_types::{LocalId, Origin, Reason};
use serde::de::DeserializeOwned;

use crate::common::{Bench, Daemon, Seeder, crlf, id};

const ADDRESS: &str = "_adalovelace@gmail.com";
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
/// Gmail's app passwords look like this.
const PASSWORD: &str = "abcd efgh ijkl mnop";
const PATIENCE: Duration = Duration::from_secs(60);

fn config(bench: &Bench) -> String {
    std::fs::read_to_string(bench.paths.config_file()).unwrap_or_default()
}

async fn ask<T: DeserializeOwned>(client: &Client, request: Request) -> T {
    client
        .typed(request)
        .await
        .unwrap_or_else(|e| panic!("refused: {e}"))
}

/// The problem a request was refused with.
async fn refused(client: &Client, request: Request) -> owl_link::Problem {
    match client.call(request).await {
        Err(CallError::Answer(problem)) => problem,
        other => panic!("not refused: {other:?}"),
    }
}

/// The first event `pick` takes, within the test's patience.
async fn event<T>(client: &Client, pick: impl Fn(Event) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, client.next_event()).await {
            Ok(Some(event)) => {
                if let Some(found) = pick(event) {
                    return found;
                }
            }
            Ok(None) => panic!("the link ended"),
            Err(_) => panic!("no such event in time"),
        }
    }
}

/// Waits until `done` holds, polling.
async fn until(daemon: &Daemon, what: &str, done: impl AsyncFn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done().await {
        assert!(Instant::now() < deadline, "never: {what}\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The folders in the data folder: the stores there are.
fn stores(bench: &Bench) -> Vec<String> {
    let data = bench.store_dir("x");
    let Ok(entries) = std::fs::read_dir(data.parent().unwrap()) else {
        return Vec::new();
    };
    entries
        .map(Result::unwrap)
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

fn try_with_password(password: &str) -> Request {
    Request::Account(AccountRequest::TrySignIn {
        address: ADDRESS.to_owned(),
        sign_in: SignInMethod::AppPassword,
        goa_account: None,
        server: None,
        app_password: Some(AppPassword::new(password)),
        smtp: None,
        smtp_tls: None,
        user: None,
    })
}

#[tokio::test]
async fn nothing_is_written_before_add_account_nor_after_a_dropped_attempt() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).app_password(ADDRESS, PASSWORD),
    );
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let keys = Keyring::on(bus.connection().await);
    let nothing_written = async || {
        assert_eq!(config(&bench), "", "the configuration");
        assert_eq!(stores(&bench), Vec::<String>::new(), "a store");
        for account in ["perso", "attempt-1", "attempt-2", "attempt-3", "attempt-4"] {
            assert_eq!(
                keys.app_password(&id(account)).await.unwrap(),
                None,
                "the keyring"
            );
        }
    };

    // Refused: the case's reason as its code.
    let window = daemon.connect(Origin::Window, None).await;
    let problem = refused(&window, try_with_password("not-the-app-password")).await;
    assert_eq!(problem.code, "password_refused", "{problem}");

    // Signed in, surveyed, then dropped with its connection.
    let tried: TrySignInAnswer = ask(&window, try_with_password(PASSWORD)).await;
    assert!(tried.gmail);
    let facts = event(&window, |e| match e {
        Event::Survey(survey) if survey.attempt == tried.attempt => Some(survey),
        _ => None,
    })
    .await;
    assert_eq!(facts.facts.expect("its facts").messages, 3);
    nothing_written().await;
    drop(window);
    daemon.logged("attempt forgotten").await;
    let window = daemon.connect(Origin::Window, None).await;
    let add = |attempt| {
        Request::Account(AccountRequest::AddAccount(AddAccount::Attempt {
            attempt,
            name: "Perso".to_owned(),
            colour: Some(Colour::try_from("#2f7d5b".to_owned()).unwrap()),
            presence: Presence::Window,
        }))
    };
    assert_eq!(
        refused(&window, add(tried.attempt)).await.code,
        "no_such_attempt"
    );
    nothing_written().await;

    // Another window cannot add this one's attempt.
    let tried: TrySignInAnswer = ask(&window, try_with_password(PASSWORD)).await;
    let stranger = daemon.connect(Origin::Window, None).await;
    assert_eq!(
        refused(&stranger, add(tried.attempt)).await.code,
        "no_such_attempt"
    );
    nothing_written().await;

    // Forgotten by the window (its sheet closed): gone at once, its
    // password with it.
    let dropped: TrySignInAnswer = ask(&window, try_with_password(PASSWORD)).await;
    let _: DoneAnswer = ask(
        &window,
        Request::Account(AccountRequest::ForgetAttempt {
            attempt: dropped.attempt,
        }),
    )
    .await;
    assert_eq!(
        refused(&window, add(dropped.attempt)).await.code,
        "no_such_attempt"
    );
    let _: DoneAnswer = ask(
        &window,
        Request::Account(AccountRequest::ForgetAttempt {
            attempt: dropped.attempt,
        }),
    )
    .await;
    nothing_written().await;

    // Added: only now the configuration, the keyring and the store.
    let added: AddAccountAnswer = ask(&window, add(tried.attempt)).await;
    assert_eq!(added.account, id("perso"));
    assert_eq!(added.facts.messages, 3);
    assert!(!added.started);
    let written = config(&bench);
    for line in [
        "id = \"perso\"",
        "name = \"Perso\"",
        "address = \"_adalovelace@gmail.com\"",
        "colour = \"#2f7d5b\"",
        "presence = \"window\"",
        "provider = \"gmail\"",
        "sign-in = \"app-password\"",
    ] {
        assert!(written.contains(line), "\"{line}\" not in:\n{written}");
    }
    assert_eq!(
        keys.app_password(&id("perso")).await.unwrap(),
        Some(Secret::new(PASSWORD))
    );
    assert_eq!(stores(&bench), ["perso"]);
    for (place, text) in [("the log", &daemon.log()), ("the configuration", &written)] {
        assert!(!text.contains(PASSWORD), "the password in {place}");
        assert!(
            !text.contains("not-the-app-password"),
            "a password in {place}"
        );
    }
    assert!(!daemon.log().contains(ADDRESS), "{}", daemon.log());
}

/// copy.md section 5's cases, each as its reason: a refused sign-in's
/// code, and the sync's `reason` with when it began.
#[tokio::test]
async fn each_sign_in_case_gives_its_reason() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let goa = FakeGoa::start(
        bus,
        [
            GoaAccount::google(GOA_ID, IDENTITY),
            GoaAccount::google("account_2", "_bruno@gmail.com"),
        ],
    );
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French)
            .tokens(goa.tokens())
            .app_password(ADDRESS, PASSWORD),
    );
    let layer = proxy.gmail_layer();
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;
    let with_goa = |address: &str| {
        Request::Account(AccountRequest::TrySignIn {
            address: address.to_owned(),
            sign_in: SignInMethod::Goa,
            goa_account: None,
            server: None,
            app_password: None,
            smtp: None,
            smtp_tls: None,
            user: None,
        })
    };
    let code = async |request| refused(&window, request).await.code;

    assert_eq!(code(with_goa("_carla@gmail.com")).await, "goa_missing");
    goa.set_mail_disabled(GOA_ID, true);
    assert_eq!(code(with_goa(ADDRESS)).await, "goa_mail_off");
    goa.set_mail_disabled(GOA_ID, false);
    goa.set_attention_needed(GOA_ID, true);
    assert_eq!(code(with_goa(ADDRESS)).await, "goa_attention");
    goa.sign_in_again(GOA_ID);
    for (refusal, reason) in [
        (Refusal::ImapDisabled, "imap_off"),
        (Refusal::TooManyConnections, "connections"),
    ] {
        layer.refuse_logins(Some(refusal));
        assert_eq!(code(with_goa(ADDRESS)).await, reason);
    }
    layer.refuse_logins(Some(Refusal::AppPasswordRequired));
    assert_eq!(
        code(try_with_password(PASSWORD)).await,
        "app_password_required"
    );
    layer.refuse_logins(None);
    assert_eq!(
        code(try_with_password("not-the-app-password")).await,
        "password_refused"
    );
    layer.limit_next("AUTHENTICATE");
    assert_eq!(code(with_goa(ADDRESS)).await, "server_limit");
    assert_eq!(daemon_attempts(&window).await, 0, "no refusal is held");

    // An account's sync says its reason, and since when.
    bench.write_config(&format!(
        "version = 1\n[[account]]\nid = \"travail\"\nname = \"Travail\"\n\
         address = \"{ADDRESS}\"\ngoa-account = \"{GOA_ID}\"\n"
    ));
    drop(Seeder::open(&bench, "travail"));
    let db = rusqlite::Connection::open(bench.store_dir("travail").join("store.sqlite")).unwrap();
    db.execute("UPDATE sync_state SET phase = 'done'", [])
        .unwrap();
    drop(db);
    goa.set_attention_needed(GOA_ID, true);
    daemon.signal(rustix::process::Signal::HUP);
    let sync = async || {
        let status: StatusAnswer = ask(&window, Request::Window(WindowRequest::Status)).await;
        status.accounts.first().and_then(|a| a.sync.clone())
    };
    until(&daemon, "needs sign-in", async || {
        sync()
            .await
            .is_some_and(|s| s.state == SyncState::NeedsSignIn)
    })
    .await;
    let needs = sync().await.unwrap();
    assert_eq!(needs.reason, Some(Reason::GoaAttention), "{needs:?}");
    assert!(
        needs.since.as_deref().is_some_and(|s| s.ends_with('Z')),
        "{needs:?}"
    );
}

async fn daemon_attempts(client: &Client) -> usize {
    let report: ReportAnswer = ask(client, Request::Window(WindowRequest::Report)).await;
    let line = report.report.lines().nth(1).unwrap().to_owned();
    line.rsplit("sign-ins held: ")
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{line}"))
}

/// A message the account's own server says comes from its sender (DMARC
/// passes), and one it says nothing of.
const PROVEN: &str = "Authentication-Results: mx.google.com; dkim=pass \
header.i=@ateliers.example; spf=pass smtp.mailfrom=news@ateliers.example; dmarc=pass \
(p=NONE) header.from=ateliers.example\r\n\
Received: from mail.ateliers.example by mx.google.com; Tue, 14 Nov 2023 22:13:20 +0000\r\n\
From: Les Ateliers <News@Ateliers.example>\r\n\
To: perso@example.com\r\n\
Subject: La lettre de novembre\r\n\
Message-ID: <lettre.11@ateliers.example>\r\n\
Date: Tue, 14 Nov 2023 22:13:20 +0000\r\n\
Content-Type: text/html; charset=utf-8\r\n\
\r\n\
<p>Bonjour <img src=\"https://ateliers.example/pixel.gif\"></p>\r\n";

const UNPROVEN: &str = "From: Quelqu'un <someone@elsewhere.example>\r\n\
To: perso@example.com\r\n\
Subject: Des images\r\n\
Message-ID: <images.1@elsewhere.example>\r\n\
Date: Tue, 14 Nov 2023 22:13:20 +0000\r\n\
Content-Type: text/html; charset=utf-8\r\n\
\r\n\
<p><img src=\"https://elsewhere.example/a.png\"></p>\r\n";

/// The account in the `accounts` event that changed, once it shows
/// `done`.
async fn told(window: &Client, done: impl Fn(&AccountRights) -> bool) -> AccountRights {
    event(window, |e| match e {
        Event::Accounts(AccountsAnswer { accounts, .. }) => accounts.into_iter().find(|a| done(a)),
        _ => None,
    })
    .await
}

#[tokio::test]
async fn each_setting_is_in_the_configuration_and_the_accounts_event() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("perso", "Perso")]);
    let mut seeder = Seeder::open(&bench, "perso");
    let proven = seeder.put(&crlf(PROVEN));
    let unproven = seeder.put(&crlf(UNPROVEN));
    seeder.verdicts(&bench, "perso", &[]);
    // No bus, no server: the settings need neither.
    let daemon = bench.start_with(&[("OWL_TEST_IMAP", "127.0.0.1:1")]).await;
    let window = daemon.connect(Origin::Window, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;

    let first: AccountsAnswer = ask(&window, Request::Reading(ReadingRequest::Accounts)).await;
    let settings = first.accounts[0]
        .settings
        .clone()
        .expect("the user's settings");
    assert_eq!(settings.address, "perso@example.com");
    assert!(settings.images_from.is_empty() && !settings.kept);
    let theirs: AccountsAnswer = ask(&agent, Request::Reading(ReadingRequest::Accounts)).await;
    assert!(theirs.accounts[0].settings.is_none(), "an agent sees none");
    let perso = || id("perso");

    let set: AccountRights = ask(
        &window,
        Request::Settings(SettingsRequest::SetAccount {
            account: perso(),
            name: Some("  Perso et famille ".to_owned()),
            colour: Some(Colour::try_from("#B4532A".to_owned()).unwrap()),
            presence: Some(Presence::OnDemand),
            set_apart_secrets: Some(false),
            set_apart_confidential: None,
            agents_do: None,
            archive_folder: None,
            display_name: None,
            signature: None,
            imap: None,
            smtp: None,
            smtp_tls: None,
            user: None,
            addresses: None,
        }),
    )
    .await;
    assert_eq!(set.name, "Perso et famille");
    let s = set.settings.unwrap();
    assert_eq!(
        (
            s.colour.as_str(),
            s.presence,
            s.set_apart_secrets,
            s.set_apart_confidential
        ),
        ("#b4532a", Presence::OnDemand, false, true)
    );
    told(&window, |a| a.name == "Perso et famille").await;

    let set: AccountRights = ask(
        &window,
        Request::Settings(SettingsRequest::SetApartSenders {
            account: perso(),
            senders: vec![
                "Notaire@Etude.example".to_owned(),
                "@banque.example".to_owned(),
                "notaire@etude.example".to_owned(),
            ],
        }),
    )
    .await;
    assert_eq!(
        set.settings.unwrap().set_apart_senders,
        ["notaire@etude.example", "@banque.example"]
    );
    told(&window, |a| {
        a.settings
            .as_ref()
            .is_some_and(|s| s.set_apart_senders.len() == 2)
    })
    .await;
    let wrong = refused(
        &window,
        Request::Settings(SettingsRequest::SetApartSenders {
            account: perso(),
            senders: vec!["banque.example".to_owned()],
        }),
    )
    .await;
    assert_eq!(wrong.code, "bad_setting");

    // Images always: only for a sender the server vouches for.
    let images = |message, on| {
        Request::Settings(SettingsRequest::AllowImages {
            account: perso(),
            message,
            on,
        })
    };
    assert_eq!(
        refused(&window, images(unproven, true)).await.code,
        "images_refused"
    );
    let set: AccountRights = ask(&window, images(proven, true)).await;
    assert_eq!(set.settings.unwrap().images_from, ["news@ateliers.example"]);
    told(&window, |a| {
        a.settings
            .as_ref()
            .is_some_and(|s| s.images_from == ["news@ateliers.example"])
    })
    .await;

    let done: DoneAnswer = ask(
        &window,
        Request::Settings(SettingsRequest::SetAgents { on: false }),
    )
    .await;
    assert!(
        done.words.starts_with("Agents are cut off"),
        "{}",
        done.words
    );
    event(&window, |e| match e {
        Event::Accounts(answer) if !answer.agents_on => Some(()),
        _ => None,
    })
    .await;

    let written = config(&bench);
    for line in [
        "name = \"Perso et famille\"",
        "colour = \"#b4532a\"",
        "presence = \"on-demand\"",
        "set-apart-secrets = false",
        "set-apart-senders = [\n    \"notaire@etude.example\",\n    \"@banque.example\",\n]",
        "images-from = [\"news@ateliers.example\"]",
        "on = false",
    ] {
        assert!(written.contains(line), "\"{line}\" not in:\n{written}");
    }
    // What the file left to its default, and nothing changed, stays out.
    assert!(!written.contains("kept"), "{written}");

    // An agent changes nothing.
    let problem = refused(
        &agent,
        Request::Settings(SettingsRequest::SetAccount {
            account: perso(),
            name: Some("Agent".to_owned()),
            colour: None,
            presence: None,
            set_apart_secrets: None,
            set_apart_confidential: None,
            agents_do: None,
            archive_folder: None,
            display_name: None,
            signature: None,
            imap: None,
            smtp: None,
            smtp_tls: None,
            user: None,
            addresses: None,
        }),
    )
    .await;
    assert_eq!(problem.code, "not_allowed");

    // The window shown; the report, with no address in it.
    let shown: ShowAnswer = ask(
        &window,
        Request::Window(WindowRequest::ShowWindow {
            account: None,
            mailto: None,
        }),
    )
    .await;
    assert_eq!(shown, ShowAnswer::Told);
    event(&window, |e| matches!(e, Event::Show { .. }).then_some(())).await;
    let report: ReportAnswer = ask(&window, Request::Window(WindowRequest::Report)).await;
    assert!(report.report.starts_with("hocus-owl "), "{}", report.report);
    assert!(
        report.report.contains("[perso] ready, 2 messages"),
        "{}",
        report.report
    );
    assert!(!report.report.contains('@'), "{}", report.report);

    // A file the disk altered: checked again, and marked.
    let fine: DamagedAnswer = ask(
        &window,
        Request::Window(WindowRequest::Damaged {
            account: perso(),
            message: unproven,
        }),
    )
    .await;
    assert!(!fine.damaged);
    alter_every_blob(&bench.store_dir("perso"));
    let damaged: DamagedAnswer = ask(
        &window,
        Request::Window(WindowRequest::Damaged {
            account: perso(),
            message: proven,
        }),
    )
    .await;
    assert!(damaged.damaged);
}

/// "Apparence" (#247): the user's choice is one value of the
/// configuration, told to every window at once and again at the next
/// start; an agent neither reads nor changes it.
#[tokio::test]
async fn the_window_s_appearance_is_kept_and_told_to_every_window() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("perso", "Perso")]);
    let offline = [("OWL_TEST_IMAP", "127.0.0.1:1")];
    let daemon = bench.start_with(&offline).await;
    let window = daemon.connect(Origin::Window, None).await;
    let other = daemon.connect(Origin::Window, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    let said = |appearance| {
        move |e| match e {
            Event::Accounts(answer) if answer.appearance == Some(appearance) => Some(()),
            _ => None,
        }
    };

    // A configuration that does not say it: as the desktop.
    assert!(!config(&bench).contains("appearance"));
    for client in [&window, &other] {
        let first: AccountsAnswer = ask(client, Request::Reading(ReadingRequest::Accounts)).await;
        assert_eq!(first.appearance, Some(Appearance::Desktop));
    }
    let theirs: AccountsAnswer = ask(&agent, Request::Reading(ReadingRequest::Accounts)).await;
    assert_eq!(theirs.appearance, None, "an agent is not told");

    for (appearance, written) in [
        (Appearance::Dark, "dark"),
        (Appearance::Light, "light"),
        (Appearance::Desktop, "desktop"),
        (Appearance::Dark, "dark"),
    ] {
        let _: DoneAnswer = ask(
            &window,
            Request::Settings(SettingsRequest::SetAppearance { appearance }),
        )
        .await;
        // The window that asked and the other one, at once.
        event(&window, said(appearance)).await;
        event(&other, said(appearance)).await;
        let text = config(&bench);
        assert!(
            text.contains(&format!("[window]\nappearance = \"{written}\"")),
            "{text}"
        );
    }

    let light = Request::Settings(SettingsRequest::SetAppearance {
        appearance: Appearance::Light,
    });
    assert_eq!(refused(&agent, light).await.code, "not_allowed");

    // The next start reads it in the configuration.
    daemon.stop().await;
    let daemon = bench.start_with(&offline).await;
    let window = daemon.connect(Origin::Window, None).await;
    let again: AccountsAnswer = ask(&window, Request::Reading(ReadingRequest::Accounts)).await;
    assert_eq!(again.appearance, Some(Appearance::Dark));
    daemon.stop().await;
}

/// "Ajouter au dictionnaire" (gmail-misses.md 5.3): one list for every
/// account, written to the configuration, told to every window; an
/// agent neither reads nor changes it; not a word, refused.
#[tokio::test]
async fn the_spell_check_s_words_are_kept_and_told_to_every_window() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("perso", "Perso")]);
    let offline = [("OWL_TEST_IMAP", "127.0.0.1:1")];
    let daemon = bench.start_with(&offline).await;
    let window = daemon.connect(Origin::Window, None).await;
    let other = daemon.connect(Origin::Window, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    let add = |word: &str| {
        Request::Settings(SettingsRequest::AddSpellingWord {
            word: word.to_owned(),
        })
    };
    assert!(!config(&bench).contains("spelling"));
    // Asking the accounts follows them.
    for client in [&window, &other] {
        let first: AccountsAnswer = ask(client, Request::Reading(ReadingRequest::Accounts)).await;
        assert!(first.spelling.is_empty());
    }

    for word in ["Kanbo", "Hocus", "Kanbo"] {
        let _: DoneAnswer = ask(&window, add(word)).await;
    }
    let told = |e| match e {
        Event::Accounts(answer) if answer.spelling == ["Hocus", "Kanbo"] => Some(()),
        _ => None,
    };
    event(&other, told).await;
    let text = config(&bench);
    assert!(
        text.contains("[spelling]\nwords = [\n    \"Hocus\",\n    \"Kanbo\",\n]"),
        "{text}"
    );
    let theirs: AccountsAnswer = ask(&agent, Request::Reading(ReadingRequest::Accounts)).await;
    assert!(theirs.spelling.is_empty(), "an agent is not told");
    assert_eq!(refused(&agent, add("Owl")).await.code, "not_allowed");
    for not_a_word in ["", "two words", "x\ny", "k3"] {
        assert_eq!(refused(&window, add(not_a_word)).await.code, "bad_request");
    }

    // The next start reads them in the configuration.
    daemon.stop().await;
    let daemon = bench.start_with(&offline).await;
    let window = daemon.connect(Origin::Window, None).await;
    let again: AccountsAnswer = ask(&window, Request::Reading(ReadingRequest::Accounts)).await;
    assert_eq!(again.spelling, ["Hocus", "Kanbo"]);
    daemon.stop().await;
}

fn alter_every_blob(store: &Path) {
    let mut folders = vec![store.join("blobs")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                std::fs::write(&path, b"altered by the disk").unwrap();
            }
        }
    }
}

#[tokio::test]
async fn removing_keeps_or_erases_the_copy_and_never_touches_gnome() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let goa = FakeGoa::start(bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    bench.write_config(&format!(
        "version = 1\n\
         [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"{ADDRESS}\"\n\
         goa-account = \"{GOA_ID}\"\n\
         [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"perso@example.com\"\n\
         sign-in = \"app-password\"\nprovider = \"imap\"\nimap = \"imap.example.com:993\"\n"
    ));
    bench.seed("travail", 2);
    bench.seed("perso", 2);
    // Travail's copy is done: its sync keeps up with the server.
    let db = rusqlite::Connection::open(bench.store_dir("travail").join("store.sqlite")).unwrap();
    db.execute("UPDATE sync_state SET phase = 'done'", [])
        .unwrap();
    drop(db);
    let keys = Keyring::on(bus.connection().await);
    keys.store_app_password(&id("perso"), &Secret::new(PASSWORD))
        .await
        .unwrap();
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;
    let connections = || {
        proxy
            .record()
            .iter()
            .filter(|e| matches!(e, ProxyEvent::Accepted { .. }))
            .count()
    };
    until(&daemon, "travail connects", async || connections() > 0).await;

    // Kept: read-only, never connected.
    let done: DoneAnswer = ask(
        &window,
        Request::Account(AccountRequest::RemoveAccount {
            account: id("travail"),
            keep: true,
        }),
    )
    .await;
    assert!(done.words.contains("its copy stays here"), "{}", done.words);
    assert!(config(&bench).contains("kept = true"), "{}", config(&bench));
    let status: StatusAnswer = ask(&window, Request::Window(WindowRequest::Status)).await;
    let travail = &status.accounts[0];
    assert_eq!(travail.state, "kept");
    assert!(travail.messages >= 2, "{travail:?}");
    assert!(travail.sync.is_none());
    // Its sync stopped before the answer; the configuration read again
    // starts none for it either.
    let kept_now = connections();
    daemon.signal(rustix::process::Signal::HUP);
    daemon.logged("configuration read again").await;
    let status: StatusAnswer = ask(&window, Request::Window(WindowRequest::Status)).await;
    assert!(
        status.accounts[0].sync.is_none(),
        "{:?}",
        status.accounts[0]
    );
    assert_eq!(connections(), kept_now, "a kept copy never connects");
    let found: owl_link::SearchAnswer = ask(
        &window,
        Request::Reading(ReadingRequest::Search {
            account: "travail".to_owned(),
            query: "colis".to_owned(),
            limit: None,
            cursor: None,
        }),
    )
    .await;
    assert!(found.count.messages >= 1, "readable and searchable");
    assert_eq!(
        refused(
            &window,
            Request::Account(AccountRequest::Check {
                account: id("travail")
            })
        )
        .await
        .code,
        "kept"
    );
    assert!(bench.store_dir("travail").join("store.sqlite").is_file());

    // Then erased: its folder, nothing else.
    let _: DoneAnswer = ask(
        &window,
        Request::Account(AccountRequest::EraseCopy {
            account: id("travail"),
        }),
    )
    .await;
    assert!(!bench.store_dir("travail").exists());
    assert!(!config(&bench).contains("travail"), "{}", config(&bench));

    // Removed and erased at once, its keyring item with it.
    assert_eq!(
        refused(
            &window,
            Request::Account(AccountRequest::EraseCopy {
                account: id("perso")
            })
        )
        .await
        .code,
        "not_kept"
    );
    let _: DoneAnswer = ask(
        &window,
        Request::Account(AccountRequest::RemoveAccount {
            account: id("perso"),
            keep: false,
        }),
    )
    .await;
    assert!(!bench.store_dir("perso").exists());
    assert_eq!(keys.app_password(&id("perso")).await.unwrap(), None);
    assert!(
        !config(&bench).contains("[[account]]"),
        "{}",
        config(&bench)
    );

    // GNOME's accounts as they were.
    let gnome = GoaSignIn::on(bus.connection().await)
        .google_accounts()
        .await
        .expect("GNOME's accounts answer");
    assert_eq!(gnome.len(), 1);
    assert_eq!(gnome[0].id, GOA_ID);
}

#[tokio::test]
async fn desktop_accounts_follow_gnome_s() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let goa = FakeGoa::start(
        &bus,
        [
            GoaAccount::google(GOA_ID, IDENTITY),
            GoaAccount::google("account_2", "carla@atelier.example"),
            GoaAccount {
                mail_disabled: true,
                ..GoaAccount::google("account_3", "_dora@gmail.com")
            },
        ],
    );
    bench.write_config(&format!(
        "version = 1\n[[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"{ADDRESS}\"\n"
    ));
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", "127.0.0.1:1"),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;
    let listed: DesktopAccountsAnswer =
        ask(&window, Request::Account(AccountRequest::DesktopAccounts)).await;
    assert!(listed.available);
    let rows: Vec<_> = listed
        .accounts
        .iter()
        .map(|a| (a.goa_account.as_str(), a.kind, a.added.clone()))
        .collect();
    assert_eq!(
        rows,
        [
            (GOA_ID, GoogleKind::Gmail, Some(id("travail"))),
            ("account_2", GoogleKind::Workspace, None),
        ]
    );
    goa.remove("account_2");
    let now = event(&window, |e| match e {
        Event::DesktopAccounts(answer) => Some(answer),
        _ => None,
    })
    .await;
    assert_eq!(now.accounts.len(), 1, "{now:?}");
}

#[tokio::test]
async fn find_server_goes_gmail_srv_mx_then_a_guess() {
    let bench = Bench::new();
    let dovecot = bench.sandbox.dovecot();
    let dns = bench.sandbox.root().join("dns.json");
    std::fs::write(
        &dns,
        r#"{
            "srv": {"srv.example": [{"priority": 0, "weight": 1, "port": 993, "target": "mail.srv.example."}]},
            "mx": {"workspace.example": ["aspmx.l.google.com."], "elsewhere.example": ["mx.elsewhere.example."]}
        }"#,
    )
    .unwrap();
    let imap = dovecot.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("OWL_TEST_DNS", dns.to_str().unwrap()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;
    for (address, server, by) in [
        ("_ada@googlemail.com", "imap.gmail.com:993", FoundBy::Gmail),
        ("ada@srv.example", "mail.srv.example:993", FoundBy::Srv),
        ("ada@workspace.example", "imap.gmail.com:993", FoundBy::Mx),
        (
            "ada@elsewhere.example",
            "imap.elsewhere.example:993",
            FoundBy::Guess,
        ),
    ] {
        let found: FoundServer = ask(
            &window,
            Request::Account(AccountRequest::FindServer {
                address: address.to_owned(),
            }),
        )
        .await;
        assert_eq!(
            (found.server.as_str(), found.found_by, found.answered),
            (server, by, true),
            "{address}"
        );
    }
}

/// An account on demand: `fetch_now` brings a message whole within the
/// budget, counted in the ledger; `catch_up` brings new mail at once.
#[tokio::test]
async fn fetch_now_and_catch_up_on_an_account_on_demand() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    // Junk is copied by its headers only.
    dovecot.seed_fixture("Junk", "three");
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;
    let tried: TrySignInAnswer = ask(
        &window,
        Request::Account(AccountRequest::TrySignIn {
            address: ADDRESS.to_owned(),
            sign_in: SignInMethod::Goa,
            goa_account: Some(GOA_ID.to_owned()),
            server: None,
            app_password: None,
            smtp: None,
            smtp_tls: None,
            user: None,
        }),
    )
    .await;
    let _: AddAccountAnswer = ask(
        &window,
        Request::Account(AccountRequest::AddAccount(AddAccount::Attempt {
            attempt: tried.attempt,
            name: "Travail".to_owned(),
            colour: None,
            presence: Presence::OnDemand,
        })),
    )
    .await;
    let written = config(&bench);
    assert!(
        written.contains(&format!("goa-account = \"{GOA_ID}\"")),
        "{written}"
    );
    let _: owl_link::StartCopyAnswer = ask(
        &window,
        Request::Account(AccountRequest::StartCopy {
            account: id("travail"),
        }),
    )
    .await;
    let store = bench.store_dir("travail").join("store.sqlite");
    let read = |sql: &str| -> i64 {
        let db = rusqlite::Connection::open_with_flags(
            &store,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let up_to_date = async || {
        let status: StatusAnswer = ask(&window, Request::Window(WindowRequest::Status)).await;
        status.accounts[0]
            .sync
            .as_ref()
            .is_some_and(|s| s.state == SyncState::UpToDate)
    };
    until(&daemon, "up to date", up_to_date).await;
    let junk = read("SELECT min(id) FROM messages WHERE content = 'headers'");
    assert!(junk > 0, "Junk is here by its headers");
    let transfers = read("SELECT count(*) FROM transfers WHERE kind = 'bodies'");

    let fetched: FetchNowAnswer = ask(
        &window,
        Request::Account(AccountRequest::FetchNow {
            account: id("travail"),
            message: LocalId(junk),
        }),
    )
    .await;
    assert!(fetched.whole, "{}", fetched.words);
    assert_eq!(
        read(&format!(
            "SELECT content = 'full' FROM messages WHERE id = {junk}"
        )),
        1
    );
    assert_eq!(
        read("SELECT count(*) FROM transfers WHERE kind = 'bodies'"),
        transfers + 1,
        "counted in the ledger"
    );
    assert!(
        read("SELECT count(*) FROM transfers WHERE received IS NULL") == 0,
        "settled"
    );

    // New mail on an account on demand waits half an hour, but not now.
    let before = read("SELECT count(*) FROM messages");
    dovecot.seed_fixture("INBOX", "three");
    let _: DoneAnswer = ask(
        &window,
        Request::Account(AccountRequest::CatchUp {
            account: id("travail"),
        }),
    )
    .await;
    until(&daemon, "the new mail caught up", async || {
        read("SELECT count(*) FROM messages") > before
    })
    .await;
}

/// A test's DNS (`OWL_TEST_DNS`) for the submission servers' order.
const SMTP_DNS: &str = r#"{
    "srv": {
        "_submissions._tcp.both.example": [{"priority": 0, "weight": 1, "port": 465, "target": "smtps.both.example."}],
        "_submission._tcp.both.example": [{"priority": 0, "weight": 1, "port": 587, "target": "smtp.both.example."}],
        "_submissions._tcp.club.example": [{"priority": 0, "weight": 1, "port": 465, "target": "smtp.fastmail.com."}],
        "club.example": [{"priority": 0, "weight": 1, "port": 993, "target": "imap.fastmail.com."}]
    },
    "mx": {
        "workspace.example": ["aspmx.l.google.com."],
        "elsewhere.example": ["mx.elsewhere.example."],
        "cabinet-durand.example": ["cabinet-durand-example.mail.protection.outlook.com."]
    }
}"#;

/// The bench's submission responder, on this machine, and the variables
/// that send every account's submission to it.
fn responder(bench: &Bench, tls: SmtpTls) -> (Smtp<'static>, String, String) {
    let smtp = Smtp::start(SmtpSetup {
        tls,
        ..SmtpSetup::default()
    });
    let certificate = bench.sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    let addr = smtp.addr().to_string();
    (smtp, addr, certificate.to_string_lossy().into_owned())
}

/// `find_server`'s SMTP side (opening.md section 3.3), every candidate
/// tried against the bench's responder, which speaks STARTTLS only: SRV
/// `_submissions` (TLS from the first byte, so it does not answer here),
/// then `_submission`; Gmail's for Gmail and an MX at Google; else the
/// IMAP host's `smtp.` on 465, then 587. Outlook and Microsoft 365 refused
/// in words, at `find_server` and at "Se connecter". A probe signs in to
/// nothing and gives nothing.
#[tokio::test]
async fn find_server_s_smtp_side_goes_in_its_order_and_outlook_is_refused() {
    let bench = Bench::new();
    let dovecot = bench.sandbox.dovecot();
    let dns = bench.sandbox.root().join("dns.json");
    std::fs::write(&dns, SMTP_DNS).unwrap();
    let (smtp, submission, certificate) = responder(&bench, SmtpTls::StartTls);
    let imap = dovecot.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("OWL_TEST_DNS", dns.to_str().unwrap()),
            ("OWL_TEST_IMAP", &imap),
            ("OWL_TEST_SMTP", &submission),
            ("OWL_TEST_SMTP_CERT", &certificate),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;
    let find = |address: &str| {
        Request::Account(AccountRequest::FindServer {
            address: address.to_owned(),
        })
    };
    use owl_config::SmtpTls as Tls;
    for (address, imap, server, tls, by, answered) in [
        (
            "ada@both.example",
            "imap.both.example:993",
            "smtp.both.example:587",
            Tls::Starttls,
            FoundBy::Srv,
            true,
        ),
        (
            "tresorier@club.example",
            "imap.fastmail.com:993",
            "smtp.fastmail.com:465",
            Tls::Implicit,
            FoundBy::Srv,
            false,
        ),
        (
            "ada@elsewhere.example",
            "imap.elsewhere.example:993",
            "smtp.elsewhere.example:587",
            Tls::Starttls,
            FoundBy::Guess,
            true,
        ),
        (
            "ada@workspace.example",
            "imap.gmail.com:993",
            "smtp.gmail.com:465",
            Tls::Implicit,
            FoundBy::Mx,
            false,
        ),
        (
            "_ada@googlemail.com",
            "imap.gmail.com:993",
            "smtp.gmail.com:465",
            Tls::Implicit,
            FoundBy::Gmail,
            false,
        ),
    ] {
        let found: FoundServer = ask(&window, find(address)).await;
        assert_eq!(found.server, imap, "{address}");
        let smtp = found.smtp.expect("a submission server");
        assert_eq!(
            (smtp.server.as_str(), smtp.tls, smtp.found_by, smtp.answered),
            (server, tls, by, answered),
            "{address}"
        );
    }

    // Outlook and Microsoft 365: refused in words, before any server.
    for address in [
        "_ada@hotmail.fr",
        "_ada@outlook.com",
        "alex@cabinet-durand.example",
    ] {
        let problem = refused(&window, find(address)).await;
        assert_eq!(problem.code, "microsoft", "{address}");
        assert!(problem.words.contains("Microsoft"), "{problem}");
    }
    let lines_before = smtp.lines().len();
    let problem = refused(
        &window,
        Request::Account(AccountRequest::TrySignIn {
            address: "alex@cabinet-durand.example".to_owned(),
            sign_in: SignInMethod::AppPassword,
            goa_account: None,
            server: Some("imap.cabinet-durand.example:993".to_owned()),
            app_password: Some(AppPassword::new("owl-bench")),
            smtp: Some("smtp.cabinet-durand.example:587".to_owned()),
            smtp_tls: None,
            user: None,
        }),
    )
    .await;
    assert_eq!(problem.code, "microsoft", "{problem}");
    assert_eq!(smtp.lines().len(), lines_before, "nothing tried");

    // Tried, never signed in to nor given anything.
    let lines = smtp.lines();
    assert!(lines.iter().any(|l| l.line == "STARTTLS"), "{lines:?}");
    for verb in ["AUTH", "MAIL", "RCPT", "DATA"] {
        assert!(!lines.iter().any(|l| l.line.starts_with(verb)), "{lines:?}");
    }
    assert!(smtp.messages().is_empty());
    daemon.stop().await;
}

/// A plain account's configuration, the keyring holding its password.
async fn plain_account(bench: &Bench, keys: &Keyring, smtp: &str) {
    bench.write_config(&format!(
        "version = 1\n\
         [[account]]\nid = \"club\"\nname = \"Club\"\naddress = \"tresorier@club.example\"\n\
         sign-in = \"app-password\"\nprovider = \"imap\"\nimap = \"imap.fastmail.com:993\"\n\
         user = \"{}\"\n{smtp}",
        owl_bench::USER
    ));
    keys.store_app_password(&id("club"), &Secret::new(owl_bench::PASSWORD))
        .await
        .unwrap();
}

fn servers(imap: Option<&str>, smtp: Option<&str>, user: Option<&str>) -> Request {
    Request::Settings(SettingsRequest::SetAccount {
        account: id("club"),
        name: None,
        colour: None,
        presence: None,
        set_apart_secrets: None,
        set_apart_confidential: None,
        agents_do: None,
        archive_folder: None,
        display_name: None,
        signature: None,
        imap: imap.map(str::to_owned),
        smtp: smtp.map(str::to_owned),
        smtp_tls: None,
        user: user.map(str::to_owned),
        addresses: None,
    })
}

/// "Modifier les serveurs" (opening.md section 3.3): the three tried
/// before they are kept, IMAP signed in to read only with the keyring's
/// password, SMTP probed and its TLS kept as found; a refusal of either
/// keeps nothing. An account without a submission server gets the one
/// found from its address when its servers are set. Gmail's are its own.
#[tokio::test]
async fn set_account_s_servers_are_tried_before_they_are_kept() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.dovecot();
    let dns = bench.sandbox.root().join("dns.json");
    std::fs::write(&dns, SMTP_DNS).unwrap();
    let keys = Keyring::on(bus.connection().await);
    plain_account(&bench, &keys, "").await;
    let (smtp, submission, certificate) = responder(&bench, SmtpTls::StartTls);
    let imap = dovecot.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_DNS", dns.to_str().unwrap()),
            ("OWL_TEST_IMAP", &imap),
            ("OWL_TEST_SMTP", &submission),
            ("OWL_TEST_SMTP_CERT", &certificate),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;

    // None set: found from the address. Its SRV names TLS from the first
    // byte, which the responder does not speak: none answers, none kept.
    let set: AccountRights = ask(&window, servers(None, Some(""), None)).await;
    assert_eq!(set.settings.unwrap().smtp, "", "{}", config(&bench));

    // Typed: tried, STARTTLS found on 465 and kept with it.
    let set: AccountRights = ask(
        &window,
        servers(
            Some("imap.fastmail.com:993"),
            Some(" SMTP.Fastmail.com:465 "),
            Some(owl_bench::USER),
        ),
    )
    .await;
    let s = set.settings.unwrap();
    assert_eq!(
        (s.smtp.as_str(), s.smtp_tls, s.user.as_str()),
        (
            "smtp.fastmail.com:465",
            owl_config::SmtpTls::Starttls,
            owl_bench::USER
        )
    );
    let written = config(&bench);
    assert!(
        written.contains("smtp = \"smtp.fastmail.com:465\""),
        "{written}"
    );
    assert!(written.contains("smtp-tls = \"starttls\""), "{written}");

    // Refused, each in its words, nothing kept: a user the server does not
    // know, a server without PLAIN, one that is not a server.
    let wrong_user = refused(&window, servers(None, None, Some("nobody"))).await;
    assert_eq!(wrong_user.code, "password_refused", "{wrong_user}");
    smtp.script(
        Step::Ehlo,
        Act::Answer("250-owl-bench at your service\r\n250 STARTTLS".to_owned()),
    );
    smtp.script(
        Step::Ehlo,
        Act::Answer("250-owl-bench at your service\r\n250 AUTH XOAUTH2".to_owned()),
    );
    let no_plain = refused(&window, servers(None, Some("smtp.club.example:587"), None)).await;
    assert_eq!(no_plain.code, "smtp_no_plain", "{no_plain}");
    let not_one = refused(&window, servers(Some("imap.fastmail.com"), None, None)).await;
    assert_eq!(not_one.code, "bad_account", "{not_one}");
    assert_eq!(config(&bench), written, "nothing kept");

    // Nothing signed in on SMTP, nothing given.
    assert!(!smtp.lines().iter().any(|l| l.line.starts_with("AUTH")));
    assert!(smtp.messages().is_empty());
    let log = daemon.log();
    assert!(!log.contains(owl_bench::PASSWORD), "{log}");
    daemon.stop().await;
}
