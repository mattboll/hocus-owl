//! The window only reads but for what the user reads (window-reading.md,
//! section 16; triage.md, section 2): every flow it has, against the
//! background process copying from the bench's Dovecot through the Gmail
//! layer, leaves each flag on the server as the seed left them but the
//! `\Seen` of the conversations opened, and the journal holds nothing but
//! those openings, which Annuler skips. Two accounts,
//! one added through GNOME's accounts, one through an IMAP server with an
//! app password; then the list, its folds and keys, every conversation in
//! the reader (images shown once, the plain text, a link focused), the
//! search, the places, the settings, the copy's pause, set apart by hand,
//! the keyboard sheet. A plain server's account too (opening.md section
//! 3.5): added through "Un serveur de courrier", read, its servers tried
//! again behind "Modifier les serveurs" before they are kept.

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy};
use owl_config::Presence;
use owl_link::{AppPassword, SyncState};
use owl_types::AgentsRead;
use owl_window::Message;
use owl_window::list::{self, Place, Spot};
use owl_window::reader::{self, Key};
use owl_window::sheets::add::{self, At};
use owl_window::sheets::{Msg, ids, settings};
use owl_window::{search, sidebar};
use owl_words::{Lang, add as words, sheet};

use crate::common::{Bench, add_at, id};
use crate::driven::{Driven, shows};
use crate::reader::{reader_desktop, settled};

const FR: Lang = Lang::French;
const GOA: &str = "account_1763000000_0";
const TRAVAIL: &str = "_alex.martin@gmail.com";
const PERSO: &str = "_alex.perso@gmail.com";
const PASSWORD: &str = "abcd efgh ijkl mnop";

/// The journal's records in `account`'s store that are not openings: a
/// `mark_read` of the window's that Annuler skips.
fn journal(bench: &Bench, account: &str) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row(
        "SELECT count(*) FROM journal
         WHERE NOT (kind = 'mark_read' AND origin = 'window' AND undoable = 0)",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// The records not done yet in the store at `dir`.
fn not_done(dir: &std::path::Path) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        dir.join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row(
        "SELECT count(*) FROM journal WHERE state NOT IN ('done', 'cancelled', 'undone')",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// `account`'s copy done, the account up to date.
fn copied(w: &owl_window::Window, account: &str) -> bool {
    w.state(&id(account))
        .is_some_and(|s| s.copy.phase == owl_link::Phase::Done && s.state == SyncState::UpToDate)
}

/// Adds an account through the open add sheet, named `name`, and starts
/// its copy.
async fn name_and_start(w: &mut Driven, name: &str, account: &str) {
    w.until("signed in, surveyed, or refused", |w| {
        w.sheets()
            .add()
            .is_some_and(|a| a.surveyed_now() || a.refusal().is_some())
    })
    .await;
    let refused = w
        .window
        .sheets()
        .add()
        .and_then(|a| a.refusal().map(str::to_owned));
    assert_eq!(refused, None, "{name}");
    w.type_into(ids::name(), name);
    w.click(sheet::NEXT.get(FR));
    w.until("Avant de copier", |w| add_at(w) == Some(At::Before))
        .await;
    w.click(words::START.get(FR));
    let account = account.to_owned();
    w.until("its copy done", move |w| {
        !w.sheets().is_open() && copied(w, &account)
    })
    .await;
}

#[tokio::test]
async fn every_flow_of_the_window_leaves_the_server_as_it_was() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "world/travail");
    dovecot.seed_fixture("INBOX", "reader");
    let seeded = dovecot.snapshot();
    let goa = FakeGoa::start(bus, [GoaAccount::google(GOA, TRAVAIL)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French)
            .tokens(goa.tokens())
            .app_password(PERSO, PASSWORD),
    );
    let _daemon = bench.start_daemon_on(bus, &proxy).await;
    let (desktop, _, _) = reader_desktop(&bench);
    let mut w = Driven::start(&bench, &bench.paths.socket(), desktop);

    // Travail, through GNOME's accounts.
    w.until("the first-start sheet lists GNOME's account", |w| {
        shows(w, TRAVAIL)
    })
    .await;
    w.click(TRAVAIL);
    w.click(sheet::SIGN_IN.get(FR));
    name_and_start(&mut w, "Travail", "travail").await;

    // Perso, through an IMAP server and an app password, on demand.
    w.update(Message::Sheet(Msg::OpenAdd));
    w.until("the add sheet", |w| add_at(w) == Some(At::Which))
        .await;
    w.click(words::MAIL_SERVER_LINE.get(FR));
    w.type_into(ids::address(), PERSO);
    w.until("the server found", |w| {
        w.sheets()
            .add()
            .and_then(add::Add::server)
            .is_some_and(|s| !s.is_empty())
    })
    .await;
    w.update(Message::Sheet(Msg::Add(add::Msg::Password(
        AppPassword::new(PASSWORD),
    ))));
    w.update(Message::Sheet(Msg::Add(add::Msg::SignIn)));
    name_and_start(&mut w, "Perso", "perso").await;
    w.update(Message::Sidebar(sidebar::Message::Room(id("travail"))));
    w.until("Travail's inbox", |w| {
        w.current() == Some(&id("travail")) && !w.list().listing().entries.is_empty()
    })
    .await;

    // The list: j, k, each fold opened and closed.
    for key in [list::Key::Next, list::Key::Next, list::Key::Previous] {
        w.update(Message::List(list::Message::Key(key)));
    }
    let folds: Vec<String> = w
        .window
        .list()
        .listing()
        .folds
        .iter()
        .map(|f| f.source.clone())
        .collect();
    for source in &folds {
        for _ in 0..2 {
            w.update(Message::List(list::Message::Press(Spot::Fold(
                source.clone(),
            ))));
        }
    }

    // Every conversation in the reader, laid out; its images once, its
    // plain text, its first link focused.
    let conversations: Vec<owl_store::ConversationId> = w
        .window
        .list()
        .listing()
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            owl_store::EntryKind::Conversation { id, .. } => Some(id),
            owl_store::EntryKind::Fold(_) => None,
        })
        .collect();
    assert!(conversations.len() > 10, "{conversations:?}");
    for conversation in conversations {
        w.update(Message::List(list::Message::Press(Spot::Conversation(
            conversation,
        ))));
        w.until("the conversation read", move |w| {
            w.reader().shown().is_some_and(|s| {
                s.conversation == conversation
                    && !s.mails.is_empty()
                    && s.mails.iter().all(|m| settled(&m.body))
            })
        })
        .await;
        let shown = w.window.reader().shown().unwrap();
        let last = shown.mails.last().map(|m| m.read.id).unwrap();
        w.update(Message::Reader(reader::Msg::ImagesOnce(last)));
        w.update(Message::Reader(reader::Msg::Key(Key::Plain)));
        w.update(Message::Reader(reader::Msg::Key(Key::Plain)));
        w.update(Message::Reader(reader::Msg::Key(Key::Next)));
    }
    // Back to the list; set apart by hand and back.
    w.update(Message::Reader(reader::Msg::Apart));
    w.update(Message::Reader(reader::Msg::ApartChosen(
        reader::Apart::Mail,
    )));
    w.update(Message::List(list::Message::Key(list::Key::Back)));

    // The search, a result opened, then cleared.
    w.update(Message::Search(search::Msg::Input("devis".to_owned())));
    w.update(Message::Search(search::Msg::Run));
    w.until("the search's results", |w| {
        w.search()
            .shown()
            .is_some_and(|s| s.done() && !s.hits().is_empty())
    })
    .await;
    w.update(Message::Search(search::Msg::Key(search::Key::Next)));
    w.update(Message::Search(search::Msg::Clear));

    // The places, the copy's pause and its resume, Perso caught up.
    for place in [Place::Sent, Place::AllMail, Place::Inbox] {
        w.update(Message::Show(place));
    }
    w.update(Message::Sidebar(sidebar::Message::Copy(
        id("travail"),
        owl_link::CopyAction::Pause,
    )));
    w.update(Message::Sidebar(sidebar::Message::Copy(
        id("travail"),
        owl_link::CopyAction::Resume,
    )));
    w.update(Message::Sidebar(sidebar::Message::Room(id("perso"))));
    w.update(Message::Sidebar(sidebar::Message::Room(id("travail"))));

    // The settings: name, presence, agents' rights, a sender set apart.
    w.update(Message::Settings(id("travail")));
    w.until("the settings", |w| w.sheets().settings().is_some())
        .await;
    for setting in [
        settings::Msg::Presence(Presence::Window),
        settings::Msg::Read(AgentsRead::AllButSetApart),
        settings::Msg::Sender("@rh.example".to_owned()),
        settings::Msg::AddSender,
        settings::Msg::Presence(Presence::Notify),
    ] {
        w.update(Message::Sheet(Msg::Settings(setting)));
    }
    w.update(Message::Sheet(Msg::Settings(settings::Msg::Done)));
    w.until("the settings closed", |w| !w.sheets().is_open())
        .await;

    // The keyboard sheet.
    w.update(Message::Sheet(Msg::OpenKeys));
    w.update(Message::Sheet(Msg::Close));

    // Whatever is still on its way is done: the copy, the openings.
    w.until("Travail up to date again", |w| copied(w, "travail"))
        .await;
    for account in ["travail", "perso"] {
        let dir = bench.store_dir(account);
        w.until("the openings sent", move |_| not_done(&dir) == 0)
            .await;
    }
    // Opening read the unread conversations: `\Seen` added, nothing
    // else on any message, nothing removed.
    let now = dovecot.snapshot();
    assert_eq!(
        now.flags.keys().collect::<Vec<_>>(),
        seeded.flags.keys().collect::<Vec<_>>(),
        "the window's flows moved mail"
    );
    let mut read = 0;
    for (at, flags) in &now.flags {
        let before = &seeded.flags[at];
        let mut without: Vec<&String> = flags.iter().filter(|f| *f != "\\Seen").collect();
        let mut was: Vec<&String> = before.iter().filter(|f| *f != "\\Seen").collect();
        without.sort();
        was.sort();
        assert_eq!(
            without, was,
            "{at:?}: the window's flows changed the server"
        );
        assert!(
            flags.contains(&"\\Seen".to_owned()) || !before.contains(&"\\Seen".to_owned()),
            "{at:?}: read here, unread there"
        );
        if flags != before {
            read += 1;
        }
    }
    assert!(read > 0, "opening marks read");
    assert_eq!(journal(&bench, "travail"), 0);
    assert_eq!(journal(&bench, "perso"), 0);
}

/// A plain server's account, on Dovecot without the Gmail layer, its
/// submission server the bench's responder: added through "Un serveur de
/// courrier" (its servers found from a test's DNS, its user name behind
/// "Modifier"), its conversations read, its servers tried and kept in its
/// settings. Each flag as the seed left it but `\Seen`, nothing appended,
/// nothing submitted.
#[tokio::test]
async fn a_plain_server_s_account_leaves_the_server_as_it_was() {
    use owl_bench::{Smtp, SmtpSetup, SmtpTls};

    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "world/travail");
    let seeded = dovecot.snapshot();
    let proxy = Proxy::start(dovecot.addr());
    let smtp = Smtp::start(SmtpSetup {
        tls: SmtpTls::StartTls,
        ..SmtpSetup::default()
    });
    let certificate = bench.sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    let dns = bench.sandbox.root().join("dns.json");
    std::fs::write(&dns, r#"{"mx": {"club.example": ["mx.club.example."]}}"#).unwrap();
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
    let (desktop, _, _) = reader_desktop(&bench);
    let mut w = Driven::start(&bench, &bench.paths.socket(), desktop);

    w.until("the first-start sheet, a server only", |w| {
        shows(w, words::SERVER_ONLY.get(FR))
    })
    .await;
    w.click(words::MAIL_SERVER_LINE.get(FR));
    w.type_into(ids::address(), "tresorier@club.example");
    w.update(Message::Sheet(Msg::Add(add::Msg::FindNow)));
    w.until("the servers found", |w| {
        w.sheets()
            .add()
            .and_then(add::Add::smtp)
            .is_some_and(|s| !s.is_empty())
    })
    .await;
    w.update(Message::Sheet(Msg::Add(add::Msg::Edit)));
    w.update(Message::Sheet(Msg::Add(add::Msg::User(
        owl_bench::USER.to_owned(),
    ))));
    w.update(Message::Sheet(Msg::Add(add::Msg::Password(
        AppPassword::new(owl_bench::PASSWORD),
    ))));
    w.update(Message::Sheet(Msg::Add(add::Msg::SignIn)));
    name_and_start(&mut w, "Club", "club").await;

    // Its conversations read.
    let conversations: Vec<owl_store::ConversationId> = w
        .window
        .list()
        .listing()
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            owl_store::EntryKind::Conversation { id, .. } => Some(id),
            owl_store::EntryKind::Fold(_) => None,
        })
        .take(5)
        .collect();
    assert!(!conversations.is_empty());
    for conversation in conversations {
        w.update(Message::List(list::Message::Press(Spot::Conversation(
            conversation,
        ))));
        w.until("the conversation read", move |w| {
            w.reader()
                .shown()
                .is_some_and(|s| s.conversation == conversation && !s.mails.is_empty())
        })
        .await;
    }
    w.update(Message::List(list::Message::Key(list::Key::Back)));

    // "Modifier les serveurs": tried, read only, then kept.
    w.update(Message::Settings(id("club")));
    w.until("the settings", |w| w.sheets().settings().is_some())
        .await;
    w.update(Message::Sheet(Msg::Settings(settings::Msg::EditServers)));
    w.update(Message::Sheet(Msg::Settings(settings::Msg::KeepServers)));
    w.until("the servers tried and kept", |w| {
        w.sheets()
            .settings()
            .is_some_and(|s| s.at() == settings::At::Settings)
    })
    .await;
    w.update(Message::Sheet(Msg::Settings(settings::Msg::Done)));
    w.until("Club up to date again", |w| copied(w, "club"))
        .await;
    let dir = bench.store_dir("club");
    w.until("the openings sent", move |_| not_done(&dir) == 0)
        .await;

    let now = dovecot.snapshot();
    assert_eq!(
        now.flags.keys().collect::<Vec<_>>(),
        seeded.flags.keys().collect::<Vec<_>>(),
        "the window's flows moved mail"
    );
    for (at, flags) in &now.flags {
        let mut without: Vec<&String> = flags.iter().filter(|f| *f != "\\Seen").collect();
        let mut was: Vec<&String> = seeded.flags[at].iter().filter(|f| *f != "\\Seen").collect();
        without.sort();
        was.sort();
        assert_eq!(
            without, was,
            "{at:?}: the window's flows changed the server"
        );
    }
    assert!(
        !proxy.commands().iter().any(|c| c.verb == "APPEND"),
        "nothing appended"
    );
    assert!(smtp.messages().is_empty(), "nothing submitted");
    assert_eq!(journal(&bench, "club"), 0);
}
