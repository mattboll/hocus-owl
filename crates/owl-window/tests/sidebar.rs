//! The sidebar and the account states (window-reading.md, sections 4 and
//! 10), through iced's simulator: every state of section 10's table gives
//! its pill, its room's line and its banner, in both languages; each
//! action its request to a fake background process, or what it opens of
//! the desktop (a fake opener: no program is started); an on-demand
//! account caught up when it is opened; the places' counts; the narrow
//! layout.

use iced::Size;
use owl_link::{AccountRequest, CopyAction, Phase, Request, SyncState, SyncStatus, WindowRequest};
use owl_types::Reason;
use owl_window::desktop::{Desktop, google};
use owl_window::link::LinkEvent;
use owl_window::states::GmailPage;
use owl_window::theme::Scheme;
use owl_window::{Message, Window, sheets, sidebar};
use owl_words::Lang;

use crate::common::{Bench, id, linked, press, run, simulator, up_to_date, world_window};
use crate::driven::{noted, noting_desktop};

const TRAVAIL: &str = "alex.martin@ondine.example";

/// French as the catalogue writes it: a narrow no-break space before
/// `:` `;` `%`.
fn nb(text: &str) -> String {
    text.replace(" :", "\u{202F}:")
        .replace(" ;", "\u{202F};")
        .replace(" %", "\u{202F}%")
}

/// A state, as the background process says it.
pub fn sync(state: SyncState, reason: Option<Reason>) -> SyncStatus {
    SyncStatus {
        state,
        reason,
        ..up_to_date()
    }
}

/// The copy under way: its last 30 days, 34 % of its bytes.
pub fn copying(state: SyncState, reason: Option<Reason>) -> SyncStatus {
    let mut sync = sync(state, reason);
    sync.copy.phase = Phase::Recent;
    sync.copy.recent = [640, 1_904];
    sync.copy.rest = [0, 46_309];
    sync.copy.bytes = [7_140_000_000, 21_000_000_000];
    sync.copy.seconds_left = Some(10 * 86_400);
    sync.budget.used = 400_000_000;
    sync
}

/// What a state shows, in one language: the pill, the room's line, the
/// banner and its actions.
pub struct Said {
    pill: &'static str,
    line: &'static str,
    banner: Option<&'static str>,
    actions: &'static [&'static str],
}

pub struct Case {
    pub what: &'static str,
    pub account: &'static str,
    pub sync: SyncStatus,
    fr: Said,
    en: Said,
}

const fn said(
    pill: &'static str,
    line: &'static str,
    banner: Option<&'static str>,
    actions: &'static [&'static str],
) -> Said {
    Said {
        pill,
        line,
        banner,
        actions,
    }
}

/// Section 10's table, row by row.
pub fn table() -> Vec<Case> {
    let at = |rfc: &str| Some(rfc.to_owned());
    let mut limited = copying(SyncState::Limited, Some(Reason::Budget));
    limited.budget.resumes_at = at("2026-11-26T13:20:00Z");
    let mut server = copying(SyncState::Limited, Some(Reason::ServerLimit));
    server.budget.resumes_at = at("2026-11-26T13:20:00Z");
    let mut offline = sync(SyncState::Offline, None);
    offline.since = at("2026-11-26T07:31:00Z");
    let mut certificate = sync(SyncState::Connecting, Some(Reason::Certificate));
    certificate.since = at("2026-11-26T07:52:00Z");
    let mut hidden = sync(SyncState::UpToDate, None);
    hidden.warnings = vec!["all_mail_hidden".to_owned()];
    let mut quota = sync(SyncState::UpToDate, None);
    quota.warnings = vec!["quota".to_owned()];
    let mut leo_limited = sync(SyncState::Limited, Some(Reason::ServerLimit));
    leo_limited.budget.resumes_at = at("2026-11-26T13:20:00Z");
    let mut leo_checked = up_to_date();
    leo_checked.checked_at = at("2026-11-26T07:40:00Z");
    vec![
        Case {
            what: "up to date",
            account: "travail",
            sync: up_to_date(),
            fr: said("À jour", TRAVAIL, None, &[]),
            en: said("Up to date", TRAVAIL, None, &[]),
        },
        Case {
            what: "waiting to start",
            account: "travail",
            sync: sync(SyncState::WaitingToStart, None),
            fr: said(
                "Attend ton accord",
                "attend ton accord",
                Some("La copie de Travail attend ton accord"),
                &["Voir avant de copier"],
            ),
            en: said(
                "Waiting for your go",
                "waiting for your go",
                Some("Travail's copy waits for your go"),
                &["See before copying"],
            ),
        },
        Case {
            what: "connecting",
            account: "travail",
            sync: sync(SyncState::Connecting, None),
            fr: said("Connexion…", "connexion…", None, &[]),
            en: said("Connecting…", "connecting…", None, &[]),
        },
        Case {
            what: "copying",
            account: "travail",
            sync: copying(SyncState::Copying, None),
            fr: said("Copie 34 %", "copie 34 %", None, &["Pause"]),
            en: said("Copying 34%", "copying 34%", None, &["Pause"]),
        },
        Case {
            what: "paused",
            account: "travail",
            sync: copying(SyncState::Paused, None),
            fr: said("Copie en pause", "copie en pause", None, &["Reprendre"]),
            en: said("Copy paused", "copy paused", None, &["Resume"]),
        },
        Case {
            what: "our budget",
            account: "travail",
            sync: limited,
            fr: said(
                "Reprend vers 14:20",
                "reprend vers 14:20",
                None,
                &["2 Go téléchargés en 24 heures : la copie reprend vers 14:20."],
            ),
            en: said(
                "Resumes around 14:20",
                "resumes around 14:20",
                None,
                &["2 GB downloaded in 24 hours: the copy resumes around 14:20."],
            ),
        },
        Case {
            what: "limited by Gmail",
            account: "travail",
            sync: server,
            fr: said(
                "Gmail limite jusqu’à 14:20",
                "Gmail limite jusqu’à 14:20",
                Some(
                    "Gmail a suspendu les téléchargements de alex.martin@ondine.example jusque vers 14:20",
                ),
                &["Arrêtée : Gmail limite jusqu’à 14:20"],
            ),
            en: said(
                "Gmail limits until 14:20",
                "Gmail limits until 14:20",
                Some("Gmail paused downloads for alex.martin@ondine.example until about 14:20"),
                &["Stopped: Gmail limits until 14:20"],
            ),
        },
        Case {
            what: "limited by the server",
            account: "leo",
            sync: leo_limited,
            fr: said(
                "Le serveur limite jusqu’à 14:20",
                "le serveur limite jusqu’à 14:20",
                Some(
                    "Le serveur a suspendu les téléchargements de leo.martin@lycee-jean-moulin.example jusque vers 14:20",
                ),
                &[],
            ),
            en: said(
                "The server limits until 14:20",
                "the server limits until 14:20",
                Some(
                    "The server paused downloads for leo.martin@lycee-jean-moulin.example until about 14:20",
                ),
                &[],
            ),
        },
        Case {
            what: "offline",
            account: "travail",
            sync: offline,
            fr: said(
                "Hors ligne",
                "hors ligne",
                Some("Hors ligne depuis 8:31"),
                &[],
            ),
            en: said("Offline", "offline", Some("Offline since 8:31"), &[]),
        },
        Case {
            what: "Google asks",
            account: "travail",
            sync: sync(SyncState::NeedsSignIn, Some(Reason::GoaAttention)),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some(
                    "Google demande de te reconnecter à alex.martin@ondine.example, dans les comptes en ligne de GNOME",
                ),
                &["Se reconnecter"],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some(
                    "Google asks you to sign in to alex.martin@ondine.example again, in GNOME's online accounts",
                ),
                &["Sign in again"],
            ),
        },
        Case {
            what: "not in GNOME's accounts",
            account: "travail",
            sync: sync(SyncState::NeedsSignIn, Some(Reason::GoaMissing)),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some(
                    "alex.martin@ondine.example n’est plus dans les comptes en ligne de GNOME. Ajoute-le à nouveau, ou connecte-toi autrement",
                ),
                &[
                    "Ouvrir les comptes en ligne de GNOME",
                    "Un serveur de courrier",
                ],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some(
                    "alex.martin@ondine.example is no longer in GNOME's online accounts. Add it again, or sign in another way",
                ),
                &["Open GNOME's online accounts", "A mail server"],
            ),
        },
        Case {
            what: "mail off in GNOME's accounts",
            account: "travail",
            sync: sync(SyncState::NeedsSignIn, Some(Reason::GoaMailOff)),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some(
                    "Le courrier est désactivé pour alex.martin@ondine.example dans les comptes en ligne de GNOME",
                ),
                &["Ouvrir les comptes en ligne de GNOME"],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some(
                    "Mail is turned off for alex.martin@ondine.example in GNOME's online accounts",
                ),
                &["Open GNOME's online accounts"],
            ),
        },
        Case {
            what: "password refused",
            account: "travail",
            sync: sync(SyncState::NeedsSignIn, Some(Reason::PasswordRefused)),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some(
                    "Gmail a refusé le mot de passe d’application de alex.martin@ondine.example. Changer le mot de passe du compte les révoque : crée-en un nouveau",
                ),
                &["Créer un mot de passe d’application", "Coller le nouveau"],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some(
                    "Gmail refused the app password of alex.martin@ondine.example. Changing the account's password revokes them: create a new one",
                ),
                &["Create an app password", "Paste the new one"],
            ),
        },
        Case {
            what: "app password required",
            account: "travail",
            sync: sync(SyncState::NeedsSignIn, Some(Reason::AppPasswordRequired)),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some(
                    "Gmail veut un mot de passe d’application pour alex.martin@ondine.example, pas le mot de passe du compte",
                ),
                &["Créer un mot de passe d’application", "Coller le nouveau"],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some(
                    "Gmail wants an app password for alex.martin@ondine.example, not the account's password",
                ),
                &["Create an app password", "Paste the new one"],
            ),
        },
        Case {
            what: "password refused by a server",
            account: "leo",
            sync: sync(SyncState::NeedsSignIn, Some(Reason::PasswordRefused)),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some(
                    "Le serveur a refusé le mot de passe d’application de leo.martin@lycee-jean-moulin.example. Changer le mot de passe du compte les révoque : crée-en un nouveau",
                ),
                &["Coller le nouveau"],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some(
                    "The server refused the app password of leo.martin@lycee-jean-moulin.example. Changing the account's password revokes them: create a new one",
                ),
                &["Paste the new one"],
            ),
        },
        Case {
            what: "no GNOME accounts here",
            account: "travail",
            sync: sync(SyncState::Unavailable, None),
            fr: said(
                "Ne peut pas se connecter",
                "ne peut pas se connecter",
                Some(
                    "Les comptes en ligne de GNOME ne sont pas disponibles ici : Travail ne peut pas se connecter",
                ),
                &["Un serveur de courrier"],
            ),
            en: said(
                "Cannot connect",
                "cannot connect",
                Some("GNOME's online accounts are not available here, so Travail cannot sign in"),
                &["A mail server"],
            ),
        },
        Case {
            what: "IMAP off in Gmail",
            account: "travail",
            sync: sync(SyncState::Error, Some(Reason::ImapOff)),
            fr: said(
                "IMAP coupé dans Gmail",
                "IMAP coupé dans Gmail",
                Some(
                    "IMAP est désactivé pour alex.martin@ondine.example dans les réglages de Gmail (Transfert et POP/IMAP)",
                ),
                &["Ouvrir les réglages de Gmail"],
            ),
            en: said(
                "IMAP off in Gmail",
                "IMAP off in Gmail",
                Some(
                    "IMAP is turned off for alex.martin@ondine.example in Gmail's settings (Forwarding and POP/IMAP)",
                ),
                &["Open Gmail's settings"],
            ),
        },
        Case {
            what: "too many connections",
            account: "travail",
            sync: sync(SyncState::Connecting, Some(Reason::Connections)),
            fr: said(
                "Une seule connexion",
                "une seule connexion",
                Some(
                    "Gmail a trop de connexions ouvertes pour alex.martin@ondine.example, celle du téléphone comprise. Nouvel essai avec une seule",
                ),
                &[],
            ),
            en: said(
                "One connection only",
                "one connection only",
                Some(
                    "Gmail has too many connections open for alex.martin@ondine.example, the phone's included. Trying again with one",
                ),
                &[],
            ),
        },
        Case {
            what: "certificate refused",
            account: "travail",
            sync: certificate,
            fr: said(
                "Nouvel essai à 9:22",
                "nouvel essai à 9:22",
                Some(
                    "La connexion à imap.gmail.com n’a pas pu être vérifiée, alors rien n’a été envoyé. Nouvel essai dans 30 minutes",
                ),
                &[],
            ),
            en: said(
                "Trying again at 9:22",
                "trying again at 9:22",
                Some(
                    "The connection to imap.gmail.com could not be verified, so nothing was sent. Trying again in 30 minutes",
                ),
                &[],
            ),
        },
        Case {
            what: "disk full",
            account: "travail",
            sync: sync(SyncState::DiskFull, None),
            fr: said(
                "Disque plein",
                "disque plein",
                Some(
                    "Le disque est plein : plus aucun mail n’est copié dans ce compte tant que la place ne revient pas",
                ),
                &["Voir où est la copie"],
            ),
            en: said(
                "Disk full",
                "disk full",
                Some(
                    "The disk is full: no more mail is copied into this account until space is back",
                ),
                &["Show where the copy is"],
            ),
        },
        Case {
            what: "a bug",
            account: "travail",
            sync: sync(SyncState::Error, Some(Reason::Bug)),
            fr: said(
                "Arrêté",
                "arrêté",
                Some("Travail s’est arrêté sur un bug de Hocus Owl"),
                &["Copier le rapport"],
            ),
            en: said(
                "Stopped",
                "stopped",
                Some("Travail stopped on a bug of Hocus Owl"),
                &["Copy the report"],
            ),
        },
        Case {
            what: "All Mail hidden",
            account: "travail",
            sync: hidden,
            fr: said(
                "Copie incomplète",
                "copie incomplète",
                Some(
                    "Tout ce que le serveur montre de Travail est là, mais Gmail en cache peut-être une partie à IMAP : la copie n’est pas complète tant que ses réglages le font",
                ),
                &["Ouvrir les réglages de Gmail"],
            ),
            en: said(
                "Copy incomplete",
                "copy incomplete",
                Some(
                    "Everything the server shows of Travail is here, but Gmail may hide some of it from IMAP: the copy is not complete while its settings do",
                ),
                &["Open Gmail's settings"],
            ),
        },
        Case {
            what: "quota over 90%",
            account: "travail",
            sync: quota,
            fr: said(
                "À jour",
                TRAVAIL,
                Some("Le stockage de Gmail de Travail est plein à plus de 90 %"),
                &["Voir le stockage Google"],
            ),
            en: said(
                "Up to date",
                TRAVAIL,
                Some("Travail's Gmail storage is over 90% full"),
                &["See Google storage"],
            ),
        },
        Case {
            what: "sign in again, GNOME's account",
            account: "travail",
            sync: sync(SyncState::NeedsSignIn, None),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some("Travail doit se reconnecter"),
                &["Se reconnecter"],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some("Travail needs to sign in again"),
                &["Sign in again"],
            ),
        },
        Case {
            what: "sign in again, a password",
            account: "leo",
            sync: sync(SyncState::NeedsSignIn, None),
            fr: said(
                "À reconnecter",
                "à reconnecter",
                Some("Léo doit se reconnecter"),
                &["Coller le nouveau"],
            ),
            en: said(
                "Sign in again",
                "sign in again",
                Some("Léo needs to sign in again"),
                &["Paste the new one"],
            ),
        },
        Case {
            what: "on demand, caught up",
            account: "leo",
            sync: leo_checked,
            fr: said("À jour", "relevé à 8:40", None, &[]),
            en: said("Up to date", "checked at 8:40", None, &[]),
        },
    ]
}

/// Every action's words, to see none shows where none should.
const ACTIONS: [&str; 19] = [
    "Voir avant de copier",
    "Se reconnecter",
    "Ouvrir les comptes en ligne de GNOME",
    "Un serveur de courrier",
    "Créer un mot de passe d’application",
    "Coller le nouveau",
    "Ouvrir les réglages de Gmail",
    "Voir où est la copie",
    "Copier le rapport",
    "See before copying",
    "Open GNOME's online accounts",
    "A mail server",
    "Create an app password",
    "Paste the new one",
    "Open Gmail's settings",
    "Show where the copy is",
    "Copy the report",
    "Voir le stockage Google",
    "See Google storage",
];

#[tokio::test]
async fn every_state_says_its_pill_its_line_and_its_banner() {
    let bench = Bench::new();
    bench.seed_world("travail", TRAVAIL);
    for lang in Lang::ALL {
        let mut window = world_window(&bench, lang, Scheme::Light, Desktop::none()).await;
        for case in table() {
            let said = match lang {
                Lang::French => &case.fr,
                Lang::English => &case.en,
            };
            let account = id(case.account);
            let task = window.update(Message::Link(LinkEvent::Event(Box::new(
                owl_link::Event::Sync {
                    account: account.clone(),
                    sync: Box::new(case.sync.clone()),
                },
            ))));
            run(&mut window, task).await;
            let n = if case.account == "leo" { 2 } else { 0 };
            let task = window.update(Message::Nth(n));
            run(&mut window, task).await;
            let mut ui = simulator(&window, (1280.0, 800.0));
            let what = format!("{} ({lang:?})", case.what);
            let mut shows = |words: &str| {
                let words = nb(words);
                assert!(ui.find(words.as_str()).is_ok(), "{what}: no {words:?}");
            };
            shows(said.pill);
            shows(said.line);
            if let Some(banner) = said.banner {
                shows(banner);
            }
            for action in said.actions {
                shows(action);
            }
            for action in ACTIONS {
                if !said.actions.contains(&action) {
                    let action = nb(action);
                    assert!(
                        ui.find(action.as_str()).is_err(),
                        "{what}: {action:?} shows"
                    );
                }
            }
            drop(ui);
            // The next case starts on Travail, up to date.
            for (who, sync) in [("leo", up_to_date()), ("travail", up_to_date())] {
                let _ = window.update(Message::Link(LinkEvent::Event(Box::new(
                    owl_link::Event::Sync {
                        account: id(who),
                        sync: Box::new(sync),
                    },
                ))));
            }
            let task = window.update(Message::Nth(0));
            run(&mut window, task).await;
        }
    }
}

fn state_of(window: &mut Window, account: &str, sync: SyncStatus) {
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(
        owl_link::Event::Sync {
            account: id(account),
            sync: Box::new(sync),
        },
    ))));
}

/// The sheet open closed, as "Annuler" does.
async fn close(window: &mut Window) {
    let task = window.update(Message::Sheet(sheets::Msg::Close));
    run(window, task).await;
    assert!(!window.sheets().is_open());
}

/// What the noting programs noted, once `n` lines are there.
async fn noted_lines(path: &std::path::Path, n: usize) -> Vec<String> {
    let deadline = std::time::Instant::now() + crate::common::WAIT;
    loop {
        let lines: Vec<String> = noted(path).lines().map(|l| l.trim().to_owned()).collect();
        if lines.len() >= n {
            return lines;
        }
        assert!(std::time::Instant::now() < deadline, "noted only {lines:?}");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn each_action_asks_its_request_or_opens_its_page() {
    let bench = Bench::new();
    bench.seed_world("travail", TRAVAIL);
    let notes = bench.sandbox.root().join("started");
    let desktop = noting_desktop(&bench, &notes);
    let (mut window, fake, _link) =
        linked(&bench, desktop, vec![(id("travail"), up_to_date())]).await;
    let travail = id("travail");

    // The copy panel's Pause, then Reprendre.
    state_of(&mut window, "travail", copying(SyncState::Copying, None));
    press(&mut window, "Pause").await;
    state_of(&mut window, "travail", copying(SyncState::Paused, None));
    press(&mut window, "Reprendre").await;
    let asked = fake.wait_for(2).await;
    assert_eq!(
        asked,
        vec![
            Request::Account(AccountRequest::Copy {
                account: travail.clone(),
                action: CopyAction::Pause
            }),
            Request::Account(AccountRequest::Copy {
                account: travail.clone(),
                action: CopyAction::Resume
            }),
        ]
    );

    // A bug: the report asked, then copied.
    state_of(
        &mut window,
        "travail",
        sync(SyncState::Error, Some(Reason::Bug)),
    );
    let messages = press(&mut window, "Copier le rapport").await;
    assert_eq!(
        fake.wait_for(3).await[2],
        Request::Window(WindowRequest::Report)
    );
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Report(Ok(r)) if r == "the report"))
    );

    // What opens outside: Gmail's pages, GNOME's accounts, the folder.
    for (state, reason, words) in [
        (
            SyncState::Error,
            Some(Reason::ImapOff),
            "Ouvrir les réglages de Gmail",
        ),
        (
            SyncState::NeedsSignIn,
            Some(Reason::PasswordRefused),
            "Créer un mot de passe d’application",
        ),
        (
            SyncState::NeedsSignIn,
            Some(Reason::GoaMailOff),
            "Ouvrir les comptes en ligne de GNOME",
        ),
        (SyncState::DiskFull, None, "Voir où est la copie"),
    ] {
        state_of(&mut window, "travail", sync(state, reason));
        press(&mut window, words).await;
    }
    let mut quota = up_to_date();
    quota.warnings = vec!["quota".to_owned()];
    state_of(&mut window, "travail", quota);
    press(&mut window, "Voir le stockage Google").await;
    state_of(&mut window, "travail", up_to_date());
    press(&mut window, "Ouvrir Travail dans Gmail").await;
    // No portal here: the programs, each noted in turn.
    let mut lines = noted_lines(&notes, 6).await;
    lines.sort();
    let mut expected = vec![
        format!("browser {}", google::settings(TRAVAIL, GmailPage::Imap)),
        format!("browser {}", google::app_passwords(TRAVAIL)),
        "online-accounts".to_owned(),
        format!("files {}", bench.store_dir("travail").display()),
        format!("browser {}", google::storage(TRAVAIL)),
        format!("browser {}", google::gmail(TRAVAIL)),
    ];
    expected.sort();
    assert_eq!(lines, expected);

    // "Avant de copier" asked of the sheets (which read the survey the
    // store keeps: the world's has none).
    state_of(
        &mut window,
        "travail",
        sync(SyncState::WaitingToStart, None),
    );
    let messages = press(&mut window, "Voir avant de copier").await;
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Sheet(sheets::Msg::SeeBefore(a)) if *a == travail))
    );
    // Signing in again; another way, the add sheet.
    for (reason, words, reconnecting) in [
        (Some(Reason::GoaAttention), "Se reconnecter", true),
        (Some(Reason::GoaMissing), "Un serveur de courrier", false),
        (Some(Reason::AppPasswordRequired), "Coller le nouveau", true),
        // No reason, a GNOME account: GNOME's way again.
        (None, "Se reconnecter", true),
    ] {
        state_of(&mut window, "travail", sync(SyncState::NeedsSignIn, reason));
        press(&mut window, words).await;
        let sheets = window.sheets();
        assert_eq!(sheets.reconnect().is_some(), reconnecting, "{words}");
        assert_eq!(sheets.add().is_some(), !reconnecting, "{words}");
        close(&mut window).await;
    }
    state_of(&mut window, "travail", up_to_date());
    let task = window.update(Message::Sidebar(sidebar::Message::AddAccount));
    run(&mut window, task).await;
    assert!(window.sheets().add().is_some());
    close(&mut window).await;
    // The room's gear: the settings sheet.
    let gear = gear_of(&window, "Travail");
    let messages = click_at(&mut window, gear).await;
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Settings(a) if *a == travail))
    );
    assert!(window.sheets().settings().is_some());
    // Nothing else of the sidebar's reached the background process.
    assert_eq!(fake.asked().len(), 3);
}

#[tokio::test]
async fn opening_an_on_demand_account_catches_it_up() {
    let bench = Bench::new();
    bench.seed_world("travail", TRAVAIL);
    let notes = bench.sandbox.root().join("started");
    let (mut window, fake, _link) =
        linked(&bench, noting_desktop(&bench, &notes), Vec::new()).await;
    // Perso tells: opened, nothing asked.
    press(&mut window, "Perso").await;
    assert_eq!(window.current(), Some(&id("perso")));
    // Léo, on demand, by its room, then by Alt+3 from Travail.
    press(&mut window, "Léo").await;
    let task = window.update(Message::Nth(0));
    run(&mut window, task).await;
    let task = window.update(Message::Nth(2));
    run(&mut window, task).await;
    let catch_up = Request::Account(AccountRequest::CatchUp { account: id("leo") });
    assert_eq!(fake.wait_for(2).await, vec![catch_up.clone(), catch_up]);
    assert_eq!(window.current(), Some(&id("leo")));
    // A sheet open takes the keyboard: Alt+1 does nothing.
    let task = window.update(Message::Sheet(sheets::Msg::OpenAdd));
    run(&mut window, task).await;
    let task = window.update(Message::Nth(0));
    run(&mut window, task).await;
    assert_eq!(window.current(), Some(&id("leo")));
    assert!(noted(&notes).is_empty());
}

/// The name of the room named `name`, where the sidebar draws it: the
/// header says the account shown's name too, before the sidebar's
/// scrolled part.
fn room_words(window: &Window, name: &str) -> iced::Rectangle {
    use iced_test::selector::Candidate;
    let mut ui = simulator(window, (1280.0, 800.0));
    let mut scrolled = false;
    ui.find(move |candidate: Candidate<'_>| match candidate {
        Candidate::Scrollable { .. } => {
            scrolled = true;
            None
        }
        Candidate::Text {
            content,
            visible_bounds,
            ..
        } if scrolled && content == name => visible_bounds,
        _ => None,
    })
    .unwrap_or_else(|e| panic!("no room {name}: {e}"))
}

/// Where the gear of the room named `name` is, shown or not: at the
/// room's right, between its name and its line.
pub fn gear_of(window: &Window, name: &str) -> iced::Point {
    let words = room_words(window, name);
    // The sidebar's line, its padding, the gear's distance from the
    // room's edge and half its square.
    let x = sidebar::WIDTH - 1.0 - 10.0 - 6.0 - 14.0;
    iced::Point::new(x, words.y + words.height)
}

/// How wide the room named `name` leaves its words.
fn words_width(window: &Window, name: &str) -> f32 {
    room_words(window, name).width
}

/// The pointer brought to each of `path`'s points in turn, over one
/// drawing of the window: what the window is told, in order, then run.
async fn moved(window: &mut Window, path: &[iced::Point]) -> Vec<Message> {
    let messages: Vec<Message> = {
        let mut ui = simulator(window, (1280.0, 800.0));
        for at in path {
            ui.point_at(*at);
            let _ = ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: *at,
            })]);
        }
        ui.into_messages().collect()
    };
    for message in messages.clone() {
        let task = window.update(message);
        run(window, task).await;
    }
    messages
}

/// The pointer brought to `at`.
pub async fn point_at(window: &mut Window, at: iced::Point) -> Vec<Message> {
    moved(window, &[at]).await
}

/// A click at `at`, the pointer brought there first as a hand brings it:
/// every message it gave, in order.
pub async fn click_at(window: &mut Window, at: iced::Point) -> Vec<Message> {
    point_at(window, at).await;
    let messages: Vec<Message> = {
        let mut ui = simulator(window, (1280.0, 800.0));
        ui.point_at(at);
        let _ = ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    let mut seen = Vec::new();
    for message in messages {
        seen.push(message.clone());
        let task = window.update(message);
        crate::common::drive(task, |m| {
            seen.push(m.clone());
            window.update(m)
        })
        .await;
    }
    seen
}

/// An account's settings open from its own room (section 4): the gear
/// shows on the account shown and under the pointer, the other rooms keep
/// their whole width; it opens its account's sheet and leaves the account
/// shown as it was; no line says "Régler".
#[tokio::test]
async fn a_room_s_gear_opens_its_account_s_settings_and_no_other() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    bench.seed_world("perso", "alex.martin@example.com");
    bench.seed_world("leo", "leo.martin@lycee-jean-moulin.example");
    let mut window = world_window(&bench, Lang::French, Scheme::Light, Desktop::none()).await;
    let (travail, perso) = (id("travail"), id("perso"));
    assert_eq!(window.current(), Some(&travail));
    assert!(!crate::driven::shows(&window, "Régler Travail"));

    // At rest no room is under the pointer: Perso keeps its whole width.
    assert_eq!(window.sidebar().over(), None);
    let (shown, whole) = (
        words_width(&window, "Travail"),
        words_width(&window, "Perso"),
    );

    // Perso's right end, no gear there yet: the room itself. The pointer
    // on it, its gear shows and its words make room; Travail's stays.
    let gear = gear_of(&window, "Perso");
    let told = point_at(&mut window, gear).await;
    assert!(
        matches!(told.as_slice(), [Message::Sidebar(sidebar::Message::Over(a))] if *a == perso),
        "{told:?}"
    );
    assert_eq!(window.sidebar().over(), Some(&perso));
    assert_eq!(words_width(&window, "Perso"), whole - 32.0);
    assert_eq!(words_width(&window, "Travail"), shown);

    // The gear pressed: Perso's settings, Travail still the account
    // shown, its list untouched; the room itself was not pressed.
    let listed = window.list().listing().entries.len();
    let messages = click_at(&mut window, gear).await;
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Sidebar(sidebar::Message::Settings(a)) if *a == perso)),
        "{messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| matches!(m, Message::Sidebar(sidebar::Message::Room(_)))),
        "{messages:?}"
    );
    let sheet = window.sheets().settings().expect("Perso's settings");
    assert_eq!(sheet.account(), &perso);
    assert_eq!(window.current(), Some(&travail));
    assert_eq!(window.list().listing().entries.len(), listed);
    close(&mut window).await;

    // The room's other end still opens the account.
    let name = room_words(&window, "Perso").center();
    let messages = click_at(&mut window, name).await;
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Sidebar(sidebar::Message::Room(a)) if *a == perso)),
        "{messages:?}"
    );
    assert_eq!(window.current(), Some(&perso));
    assert!(window.sheets().settings().is_none());

    // The pointer gone up from Perso's room to Travail's, which is said
    // before Perso's is left; then off the sidebar: Perso, shown now,
    // keeps its gear, and no room is under the pointer.
    let other = gear_of(&window, "Travail");
    let told = moved(&mut window, &[gear, other]).await;
    assert!(
        matches!(told.last(), Some(Message::Sidebar(sidebar::Message::Left(a))) if *a == perso),
        "{told:?}"
    );
    assert_eq!(window.sidebar().over(), Some(&travail));
    moved(&mut window, &[other, iced::Point::new(900.0, 400.0)]).await;
    assert_eq!(window.sidebar().over(), None);
    assert_eq!(words_width(&window, "Perso"), whole - 32.0);
    assert_eq!(words_width(&window, "Travail"), shown + 32.0);

    // A narrow window hides the sidebar: no room stays under the pointer.
    point_at(&mut window, other).await;
    assert_eq!(window.sidebar().over(), Some(&travail));
    let _ = window.update(Message::Resized(Size::new(700.0, 800.0)));
    assert_eq!(window.sidebar().over(), None);
}

#[tokio::test]
async fn the_places_count_and_a_narrow_window_shows_one_pane() {
    let bench = Bench::new();
    bench.seed_world("travail", TRAVAIL);
    let mut window = world_window(&bench, Lang::French, Scheme::Light, Desktop::none()).await;
    let counts = *window.sidebar().counts(&id("travail")).unwrap();
    let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    assert_eq!(counts.inbox, reader.inbox_unread().unwrap());
    assert!(counts.inbox.unread > 0 && counts.all_mail > 0);
    {
        let mut ui = simulator(&window, (1280.0, 800.0));
        assert!(ui.find(counts.inbox.unread.to_string()).is_ok());
        assert!(ui.find("Comptes").is_ok());
    }

    // Narrow: no sidebar, the list fills the window; a conversation
    // opened, the reader alone, until it goes back.
    let _ = window.update(Message::Resized(Size::new(700.0, 800.0)));
    assert!(window.narrow());
    {
        let mut ui = simulator(&window, (700.0, 800.0));
        assert!(ui.find("Comptes").is_err());
        assert!(ui.find("Boîte de réception").is_ok());
    }
    let first = window
        .list()
        .listing()
        .entries
        .iter()
        .find_map(|e| match e.kind {
            owl_store::EntryKind::Conversation { id, .. } => Some(id),
            owl_store::EntryKind::Fold(_) => None,
        })
        .unwrap();
    let task = window.update(Message::List(owl_window::list::Message::Press(
        owl_window::list::Spot::Conversation(first),
    )));
    run(&mut window, task).await;
    assert!(window.list().opened().is_some());
    {
        let mut ui = simulator(&window, (700.0, 800.0));
        assert!(ui.find("Boîte de réception").is_err());
    }
    let task = window.update(Message::List(owl_window::list::Message::Key(
        owl_window::list::Key::Back,
    )));
    run(&mut window, task).await;
    let mut ui = simulator(&window, (700.0, 800.0));
    assert!(ui.find("Boîte de réception").is_ok());
}
