//! The maintainer's screenshots (window-reading.md, section 16), on the
//! mockup's invented world: the empty window and each base component of
//! the kit, then each list on Travail's store, in both themes, in both
//! languages where words show. Never an
//! assertion on the look: the maintainer judges them beside the mockup's.
//!
//! ```sh
//! OWL_SHOTS=/tmp/shots cargo nextest run -p owl-window shots:: --run-ignored only
//! ```
//!
//! Drawn headless by iced's simulator on the CPU (tiny-skia), at twice
//! the size; each file is `<name>-tiny-skia.png`.

use std::path::{Path, PathBuf};

use iced::widget::{column, container, row};
use iced::{Element, Length, Pixels};
use owl_config::Paths;
use owl_link::Event;
use owl_window::link::{Daemon, LinkEvent};
use owl_window::theme::{Look, Scheme};
use owl_window::ui::{self, Icon, Tone};
use owl_window::{Boot, Message, Window, fonts};
use owl_words::{Lang, state, window};

use crate::common::{Bench, accounts, id, run, up_to_date};

fn shots() -> PathBuf {
    let dir = std::env::var_os("OWL_SHOTS")
        .map(PathBuf::from)
        .expect("OWL_SHOTS=<the folder for the screenshots>");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `view` drawn at `width`×`height` in `look`'s theme, written as
/// `<name>-tiny-skia.png` in `dir`.
fn shoot(dir: &Path, name: &str, size: (f32, f32), look: Look, view: Element<'_, Message>) {
    let settings = iced::Settings {
        fonts: fonts::all(),
        default_font: fonts::MANROPE,
        default_text_size: Pixels(14.0),
        antialiasing: true,
        ..iced::Settings::default()
    };
    let mut simulator = iced_test::Simulator::with_size(settings, size, view);
    let snapshot = simulator.snapshot(&look.theme()).unwrap();
    // `matches_image` writes the file when it is not there.
    let written = dir.join(format!("{name}-tiny-skia.png"));
    if written.exists() {
        std::fs::remove_file(&written).unwrap();
    }
    assert!(
        snapshot
            .matches_image(dir.join(format!("{name}.png")))
            .unwrap()
    );
}

fn scheme_name(scheme: Scheme) -> &'static str {
    match scheme {
        Scheme::Light => "light",
        Scheme::Dark => "dark",
    }
}

/// The window on the world, Travail up to date, before any list.
fn world_window(lang: Lang, scheme: Scheme) -> Window {
    let paths = Paths::from_lookup(|name| match name {
        "HOME" => Some("/nonexistent".into()),
        "XDG_RUNTIME_DIR" => Some("/nonexistent/run".into()),
        _ => None,
    })
    .unwrap();
    let boot = Boot {
        lang,
        paths,
        daemon: Daemon {
            program: "/nonexistent/hocus-owl-daemon".into(),
            env: Some(Vec::new()),
        },
        account: Some(id("travail")),
        session_bus: None,
        clock: owl_window::clock::Clock::System,
        desktop: crate::common::Opened::default().desktop(),
    };
    let (mut window, _) = Window::new(boot);
    let _ = window.update(Message::Scheme(scheme));
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#8FB3FF",
    )))));
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Sync {
        account: id("travail"),
        sync: Box::new(up_to_date()),
    }))));
    window
}

/// Words the catalogue does not hold yet (their lots bring them), as the
/// mockup writes them.
fn say(lang: Lang, fr: &str, en: &str) -> String {
    match lang {
        Lang::French => fr.to_owned(),
        Lang::English => en.to_owned(),
    }
}

fn page<'a>(look: Look, parts: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let win = look.t.win;
    container(column(parts).spacing(14))
        .padding(24)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(win.into()),
            ..container::Style::default()
        })
        .into()
}

fn kit_text(look: Look) -> Element<'static, Message> {
    let t = look.t;
    let narrow = |e: Element<'static, Message>, width: f32| container(e).width(width).into();
    page(
        look,
        vec![
            narrow(
                ui::text("Re: Devis pour la refonte du portail client")
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text2)
                    .into(),
                420.0,
            ),
            narrow(
                ui::text("Re: Devis pour la refonte du portail client")
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text2)
                    .into(),
                200.0,
            ),
            narrow(
                ui::text("Merci pour la v2, elle nous convient sur le fond. Deux questions avant de signer…")
                    .size(13.0)
                    .color(t.dim)
                    .into(),
                300.0,
            ),
            narrow(
                ui::text("cahier-des-charges-lenoir-v3.pdf")
                    .size(12.5)
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text)
                    .middle()
                    .into(),
                150.0,
            ),
        ],
    )
}

fn kit_avatar(look: Look) -> Element<'static, Message> {
    page(
        look,
        vec![
            row![
                ui::avatar(look, "Gérard Lenoir").unread(true),
                ui::avatar(look, "Hélène Vauquois"),
                ui::avatar(look, "Sophie Garnier").unread(true),
                ui::avatar(look, "Alex Martin").me(),
                ui::avatar(look, "GitHub").automated().initials("GH"),
                ui::avatar(look, "GitLab")
                    .automated()
                    .initials("GL")
                    .unread(true),
            ]
            .spacing(14)
            .into(),
            row![
                ui::avatar(look, "Gérard Lenoir").size(34.0),
                ui::avatar(look, "Gérard Lenoir").size(26.0),
                ui::avatar(look, "GitHub")
                    .automated()
                    .initials("GH")
                    .size(20.0),
            ]
            .spacing(14)
            .align_y(iced::Alignment::Center)
            .into(),
        ],
    )
}

fn kit_button(look: Look, lang: Lang) -> Element<'static, Message> {
    page(
        look,
        vec![
            row![
                ui::button(look, state::action::SEE_BEFORE_COPYING.get(lang))
                    .primary()
                    .on_press(Message::Done),
                ui::button(look, state::action::SIGN_IN_AGAIN.get(lang)).on_press(Message::Done),
                ui::button(look, say(lang, "Fermer", "Close"))
                    .ghost()
                    .on_press(Message::Done),
                ui::button(look, say(lang, "Retirer", "Remove"))
                    .warning()
                    .on_press(Message::Done),
            ]
            .spacing(8)
            .into(),
            row![
                ui::button(look, window::RETRY.get(lang))
                    .primary()
                    .small()
                    .on_press(Message::Done),
                ui::button(look, state::action::COPY_REPORT.get(lang))
                    .small()
                    .on_press(Message::Done),
                ui::button(look, say(lang, "Pause", "Pause"))
                    .small()
                    .icon(Icon::Pause)
                    .on_press(Message::Done),
                ui::button(look, say(lang, "Chercher", "Search"))
                    .small()
                    .key("/")
                    .on_press(Message::Done),
                ui::button(look, say(lang, "Suivant", "Next"))
                    .primary()
                    .key("↵"),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .into(),
        ],
    )
}

fn kit_banner(look: Look, lang: Lang) -> Element<'static, Message> {
    let win = look.t.win;
    container(column![
        ui::banner(look, Tone::Info, state::banner::offline(lang, "8:31")),
        ui::banner(
            look,
            Tone::Warning,
            state::banner::gmail_limit(
                lang,
                state::banner::GmailLimit {
                    address: "alex.martin@ondine.example",
                    at: "14:20",
                }
            )
        ),
        ui::banner(
            look,
            Tone::Info,
            state::banner::waiting_to_start(lang, "Travail")
        )
        .action(
            ui::button(look, state::action::SEE_BEFORE_COPYING.get(lang))
                .primary()
                .small()
                .on_press(Message::Done)
        ),
        ui::banner(look, Tone::Warning, window::DAEMON_GONE.get(lang))
            .line(window::RECONNECTING.get(lang)),
        ui::banner(
            look,
            Tone::Done,
            say(lang, "Léo est reconnecté", "Léo is connected again")
        ),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(win.into()),
        ..container::Style::default()
    })
    .into()
}

fn kit_pill(look: Look, lang: Lang) -> Element<'static, Message> {
    use ui::pill::Dot;
    page(
        look,
        vec![
            row![
                ui::pill(look, Dot::Good, state::UP_TO_DATE.get(lang)),
                ui::pill(look, Dot::Busy, state::copying(lang, 34)),
                ui::pill(look, Dot::Waiting, state::PAUSED.get(lang)),
                ui::pill(look, Dot::Bad, state::NEEDS_SIGN_IN.get(lang)),
                ui::pill(look, Dot::Off, state::OFFLINE.get(lang)),
            ]
            .spacing(8)
            .into(),
        ],
    )
}

fn kit_line(look: Look, lang: Lang) -> Element<'static, Message> {
    use ui::line::Mark;
    page(
        look,
        vec![
            ui::line(
                look,
                say(
                    lang,
                    "Important : Gérard t’écrit directement",
                    "Important: Gérard writes to you directly",
                ),
            )
            .mark(Mark::Important)
            .into(),
            ui::line(look, say(lang, "Non lu", "Unread"))
                .mark(Mark::Unread)
                .into(),
            ui::line(
                look,
                say(
                    lang,
                    "Pas pour les agents : il contient un mot de passe",
                    "Not for agents: it holds a password",
                ),
            )
            .mark(Mark::Icon(Icon::Shield))
            .link(say(lang, "Régler", "Settings"), Some(Message::Done))
            .into(),
        ],
    )
}

fn kit_chip(look: Look, lang: Lang) -> Element<'static, Message> {
    use ui::chip::Kind;
    page(
        look,
        vec![
            row![
                ui::chip(look, Kind::Suspect, say(lang, "suspect", "suspicious")),
                ui::chip(
                    look,
                    Kind::Apart,
                    say(lang, "pas pour les agents", "not for agents")
                ),
                ui::chip(
                    look,
                    Kind::Gone,
                    say(
                        lang,
                        "plus sur Gmail · gardé ici",
                        "gone from Gmail · kept here"
                    )
                ),
            ]
            .spacing(8)
            .into(),
            row![
                ui::part(
                    look,
                    Some(say(lang, "de", "from")),
                    "thermia",
                    false,
                    Message::Done
                ),
                ui::part(
                    look,
                    None,
                    say(lang, "avec pièce jointe", "with an attachment"),
                    false,
                    Message::Done
                ),
                ui::part(
                    look,
                    Some(say(lang, "sauf", "not")),
                    "ritter",
                    true,
                    Message::Done
                ),
                ui::part(look, None, "« revue de sprint »", false, Message::Done),
            ]
            .spacing(6)
            .into(),
        ],
    )
}

fn kit_seg(look: Look, lang: Lang) -> Element<'static, Message> {
    let scopes = vec![
        ("Travail".to_owned(), 0),
        ("Perso".to_owned(), 1),
        ("Léo".to_owned(), 2),
        (say(lang, "Tous les comptes", "Every account"), 3),
    ];
    page(look, vec![ui::seg(look, scopes, &0, |_| Message::Done)])
}

fn kit_choice(look: Look, lang: Lang) -> Element<'static, Message> {
    page(
        look,
        vec![ui::choices(
            look,
            say(lang, "Ce compte", "This account"),
            [
                ui::choice(look, say(lang, "Me prévient", "Tells me"), true)
                    .line(say(lang, "le point du bureau", "the desktop's dot"))
                    .on_press(Message::Done)
                    .into(),
                ui::choice(
                    look,
                    say(lang, "Dans la fenêtre seulement", "In the window only"),
                    false,
                )
                .line(say(lang, "jamais dans le bureau", "never on the desktop"))
                .on_press(Message::Done)
                .into(),
                ui::choice(look, say(lang, "À la demande", "On demand"), false)
                    .line(say(
                        lang,
                        "relevé à l’ouverture et toutes les 30 minutes",
                        "caught up when opened and every 30 minutes",
                    ))
                    .into(),
            ],
        )],
    )
}

fn kit_field(look: Look, lang: Lang) -> Element<'static, Message> {
    page(
        look,
        vec![
            ui::field(look, say(lang, "Nom", "Name"), "Travail")
                .on_input(|_| Message::Done)
                .into(),
            ui::field(look, say(lang, "Adresse", "Address"), "")
                .placeholder("alex.martin@ondine.example")
                .on_input(|_| Message::Done)
                .into(),
            ui::field(
                look,
                say(lang, "Mot de passe", "Password"),
                "abcd efgh ijkl mnop",
            )
            .password()
            .on_input(|_| Message::Done)
            .into(),
        ],
    )
}

fn facts_of(look: Look, lang: Lang) -> Element<'static, Message> {
    use ui::facts::Tone;
    ui::facts(
        look,
        [
            ui::fact(
                look,
                say(lang, "Ce qui est copié", "What is copied"),
                say(
                    lang,
                    "48 213 mails depuis mars 2011, 21 Go",
                    "48,213 mails since March 2011, 21 GB",
                ),
            ),
            ui::fact(
                look,
                say(lang, "Où", "Where"),
                say(
                    lang,
                    "sur cet ordinateur ; 112 Go libres",
                    "on this computer; 112 GB free",
                ),
            ),
            ui::fact(
                look,
                say(lang, "Sur Gmail", "On Gmail"),
                say(lang, "rien ne change", "nothing changes"),
            )
            .tone(Tone::Safe),
            ui::fact(
                look,
                say(lang, "Stockage de Gmail", "Gmail's storage"),
                say(lang, "14,2 Go utilisés sur 15", "14.2 GB used of 15"),
            )
            .tone(Tone::Warning),
        ],
    )
}

fn kit_facts(look: Look, lang: Lang) -> Element<'static, Message> {
    page(look, vec![facts_of(look, lang)])
}

fn kit_sheet(window: &Window, look: Look, lang: Lang) -> Element<'_, Message> {
    ui::sheet(
        look,
        say(lang, "Avant de copier Travail", "Before copying Travail"),
    )
    .steps(3, 3, window::step(lang, window::Step { at: 3, of: 3 }))
    .push(facts_of(look, lang))
    .back(
        ui::button(look, say(lang, "Retour", "Back"))
            .ghost()
            .on_press(Message::Done),
    )
    .action(ui::button(look, say(lang, "Pas maintenant", "Not now")).on_press(Message::Done))
    .action(
        ui::button(look, say(lang, "Commencer la copie", "Start the copy"))
            .primary()
            .on_press(Message::Done),
    )
    .over(window.view(), None)
}

#[test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
fn the_window_and_the_kit() {
    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = world_window(lang, scheme);
            let look = window.look();
            shoot(
                &dir,
                &format!("window-empty-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );
            shoot(
                &dir,
                &format!("kit-sheet-{suffix}"),
                (1280.0, 800.0),
                look,
                kit_sheet(&window, look, lang),
            );
            let small = (760.0, 200.0);
            shoot(
                &dir,
                &format!("kit-button-{suffix}"),
                small,
                look,
                kit_button(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-banner-{suffix}"),
                (760.0, 330.0),
                look,
                kit_banner(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-pill-{suffix}"),
                (760.0, 90.0),
                look,
                kit_pill(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-line-{suffix}"),
                small,
                look,
                kit_line(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-chip-{suffix}"),
                (760.0, 130.0),
                look,
                kit_chip(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-seg-{suffix}"),
                (760.0, 90.0),
                look,
                kit_seg(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-choice-{suffix}"),
                (620.0, 300.0),
                look,
                kit_choice(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-field-{suffix}"),
                (620.0, 200.0),
                look,
                kit_field(look, lang),
            );
            shoot(
                &dir,
                &format!("kit-facts-{suffix}"),
                (620.0, 280.0),
                look,
                kit_facts(look, lang),
            );
            // The background process gone, then not started.
            let _ = window.update(Message::Link(LinkEvent::Gone));
            shoot(
                &dir,
                &format!("window-gone-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );
            let _ = window.update(Message::Link(LinkEvent::NotStarted));
            shoot(
                &dir,
                &format!("window-not-started-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );
        }
        // No words: one language.
        let look = world_window(Lang::French, scheme).look();
        let suffix = scheme_name(scheme);
        shoot(
            &dir,
            &format!("kit-text-{suffix}"),
            (760.0, 200.0),
            look,
            kit_text(look),
        );
        shoot(
            &dir,
            &format!("kit-avatar-{suffix}"),
            (760.0, 160.0),
            look,
            kit_avatar(look),
        );
    }
}

#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_lists() {
    use owl_window::list::{self, Place, Spot};

    let dir = shots();
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let look = window.look();
            shoot(
                &dir,
                &format!("list-inbox-{suffix}"),
                size,
                look,
                window.view(),
            );

            // GitHub's fold, opened.
            let github = window
                .list()
                .listing()
                .folds
                .iter()
                .find(|f| f.mails.len() == 4)
                .map(|f| f.source.clone())
                .unwrap();
            let task = window.update(Message::List(list::Message::Press(Spot::Fold(github))));
            run(&mut window, task).await;
            shoot(
                &dir,
                &format!("list-fold-open-{suffix}"),
                size,
                look,
                window.view(),
            );

            // Gérard's conversation selected: the reader's pane, empty
            // until ticket 9.
            let gerard = window
                .list()
                .listing()
                .entries
                .iter()
                .find_map(|e| match e.kind {
                    owl_store::EntryKind::Conversation { id, .. } => Some(id),
                    owl_store::EntryKind::Fold(_) => None,
                })
                .unwrap();
            let task = window.update(Message::List(list::Message::Press(Spot::Conversation(
                gerard,
            ))));
            run(&mut window, task).await;
            shoot(
                &dir,
                &format!("list-selected-{suffix}"),
                size,
                look,
                window.view(),
            );

            for (place, name) in [
                (Place::Sent, "sent"),
                (Place::AllMail, "all-mail"),
                (Place::SetApart, "set-apart"),
            ] {
                let task = window.update(Message::Show(place));
                run(&mut window, task).await;
                shoot(
                    &dir,
                    &format!("list-{name}-{suffix}"),
                    size,
                    look,
                    window.view(),
                );
            }
        }
    }
}

/// A file's name of a case: its words, dashed.
fn slug(what: &str) -> String {
    what.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

fn say_state(window: &mut Window, account: &str, sync: owl_link::SyncStatus) {
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Sync {
        account: id(account),
        sync: Box::new(sync),
    }))));
}

/// The sidebar and every account state (window-reading.md, sections 4 and
/// 10): section 10's table on Travail (and Léo's for a server's words),
/// the copy panel at each step, held and stopped, a kept copy, no account,
/// and the narrow window, on the world's three stores.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_sidebar_and_the_states() {
    use owl_link::{Phase, SyncState};
    use owl_types::Reason;

    use crate::common::{Opened, accounts_with, world_window};
    use crate::sidebar::{copying, table};

    let dir = shots();
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    bench.seed_world("perso", "alex.martin@example.com");
    bench.seed_world("leo", "leo.martin@lycee-jean-moulin.example");
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = world_window(&bench, lang, scheme, Opened::default().desktop()).await;
            let look = window.look();
            // Perso copying, Léo caught up at 8:40: the rooms' sides.
            let mut perso = copying(SyncState::Copying, None);
            perso.copy.bytes = [12_600_000_000, 21_000_000_000];
            say_state(&mut window, "perso", perso);
            let mut leo = up_to_date();
            leo.checked_at = Some("2026-11-26T07:40:00Z".to_owned());
            say_state(&mut window, "leo", leo.clone());

            for case in table() {
                say_state(&mut window, case.account, case.sync.clone());
                let n = if case.account == "leo" { 2 } else { 0 };
                let task = window.update(Message::Nth(n));
                run(&mut window, task).await;
                shoot(
                    &dir,
                    &format!("state-{}-{suffix}", slug(case.what)),
                    size,
                    look,
                    window.view(),
                );
                say_state(&mut window, case.account, up_to_date());
                if case.account == "leo" {
                    say_state(&mut window, "leo", leo.clone());
                }
                let task = window.update(Message::Nth(0));
                run(&mut window, task).await;
            }

            // The copy panel: each step, held by the budget, stopped.
            let mut headers = copying(SyncState::Copying, None);
            headers.copy.phase = Phase::Headers;
            headers.copy.headers = [18_400, 48_213];
            headers.copy.recent = [0, 1_904];
            headers.copy.bytes = [0, 21_000_000_000];
            let mut rest = copying(SyncState::Copying, None);
            rest.copy.phase = Phase::Rest;
            rest.copy.recent = [1_904, 1_904];
            rest.copy.rest = [20_120, 46_309];
            rest.copy.bytes = [11_000_000_000, 21_000_000_000];
            rest.copy.seconds_left = Some(4 * 86_400);
            rest.budget.used = 1_300_000_000;
            let mut budget = copying(SyncState::Limited, Some(Reason::Budget));
            budget.budget.used = 2_000_000_000;
            budget.budget.resumes_at = Some("2026-11-26T13:20:00Z".to_owned());
            for (name, state) in [
                ("headers", headers),
                ("recent", copying(SyncState::Copying, None)),
                ("rest", rest),
                ("paused", copying(SyncState::Paused, None)),
                ("budget", budget),
                (
                    "stopped",
                    copying(SyncState::NeedsSignIn, Some(Reason::GoaAttention)),
                ),
            ] {
                say_state(&mut window, "travail", state);
                shoot(
                    &dir,
                    &format!("copy-{name}-{suffix}"),
                    size,
                    look,
                    window.view(),
                );
            }
            say_state(&mut window, "travail", up_to_date());

            // Perso removed, its copy kept.
            let task = window.update(Message::Link(LinkEvent::Event(Box::new(accounts_with(
                |accounts| {
                    if let Some(settings) = accounts[1].settings.as_mut() {
                        settings.kept = true;
                    }
                },
            )))));
            run(&mut window, task).await;
            shoot(
                &dir,
                &format!("sidebar-kept-{suffix}"),
                size,
                look,
                window.view(),
            );

            // Narrow: the list, then a conversation alone.
            let narrow = (700.0, 800.0);
            let _ = window.update(Message::Resized(iced::Size::new(narrow.0, narrow.1)));
            shoot(
                &dir,
                &format!("narrow-list-{suffix}"),
                narrow,
                look,
                window.view(),
            );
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
            shoot(
                &dir,
                &format!("narrow-reader-{suffix}"),
                narrow,
                look,
                window.view(),
            );

            // No account yet.
            let task = window.update(Message::Link(LinkEvent::Event(Box::new(accounts_with(
                Vec::clear,
            )))));
            run(&mut window, task).await;
            let _ = window.update(Message::Resized(iced::Size::new(size.0, size.1)));
            shoot(
                &dir,
                &format!("sidebar-empty-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}
