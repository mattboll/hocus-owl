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

pub(crate) fn shots() -> PathBuf {
    let dir = std::env::var_os("OWL_SHOTS")
        .map(PathBuf::from)
        .expect("OWL_SHOTS=<the folder for the screenshots>");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `view` drawn at `width`×`height` in `look`'s theme, written as
/// `<name>-tiny-skia.png` in `dir`.
pub(crate) fn shoot(
    dir: &Path,
    name: &str,
    size: (f32, f32),
    look: Look,
    view: Element<'_, Message>,
) {
    shoot_at(dir, name, size, look, view, None);
}

/// The same, the pointer at `pointer`: what shows on hover.
pub(crate) fn shoot_at(
    dir: &Path,
    name: &str,
    size: (f32, f32),
    look: Look,
    view: Element<'_, Message>,
    pointer: Option<iced::Point>,
) {
    shoot_after(dir, name, size, look, view, |simulator| {
        if let Some(at) = pointer {
            simulator.point_at(at);
        }
    });
}

/// The same, the wheel turned by `by` pixels at `at` first: what scrolls
/// there, scrolled.
pub(crate) fn shoot_scrolled(
    dir: &Path,
    name: &str,
    size: (f32, f32),
    look: Look,
    view: Element<'_, Message>,
    (at, by): (iced::Point, f32),
) {
    shoot_after(dir, name, size, look, view, |simulator| {
        simulator.point_at(at);
        let _ = simulator.simulate([iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -by },
        })]);
    });
}

/// [`shoot`], after `before` did what it does on the view.
fn shoot_after(
    dir: &Path,
    name: &str,
    size: (f32, f32),
    look: Look,
    view: Element<'_, Message>,
    before: impl FnOnce(&mut iced_test::Simulator<'_, Message>),
) {
    let settings = iced::Settings {
        fonts: fonts::all(),
        default_font: fonts::MANROPE,
        default_text_size: Pixels(14.0),
        antialiasing: true,
        ..iced::Settings::default()
    };
    let mut simulator = iced_test::Simulator::with_size(settings, size, view);
    before(&mut simulator);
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

pub(crate) fn scheme_name(scheme: Scheme) -> &'static str {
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
        conversation: None,
        activation_token: None,
        session_bus: None,
        desktop: owl_window::desktop::Desktop::none(),
        clock: owl_window::clock::Clock::System,
        restart: Default::default(),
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
                ui::avatar(look, "Gérard Lenoir"),
                ui::avatar(look, "Hélène Vauquois").unlit(true),
                ui::avatar(look, "Sophie Garnier"),
                ui::avatar(look, "Alex Martin").me(),
                ui::avatar(look, "GitHub").automated().initials("GH"),
                ui::avatar(look, "GitLab").automated().initials("GL"),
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
                    .tip_key("/")
                    .on_press(Message::Done),
                ui::button(look, say(lang, "Suivant", "Next"))
                    .primary()
                    .tip_key("↵"),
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
                    String::new(),
                    Message::Done
                ),
                ui::part(
                    look,
                    None,
                    say(lang, "avec pièce jointe", "with an attachment"),
                    false,
                    String::new(),
                    Message::Done
                ),
                ui::part(
                    look,
                    Some(say(lang, "sauf", "not")),
                    "ritter",
                    true,
                    String::new(),
                    Message::Done
                ),
                ui::part(
                    look,
                    None,
                    "« revue de sprint »",
                    false,
                    String::new(),
                    Message::Done,
                ),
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
    let parts = vec![
        (say(lang, "Le compte", "The account"), 0),
        (say(lang, "Écrire", "Writing"), 1),
        (say(lang, "Les agents", "Agents"), 2),
    ];
    page(
        look,
        vec![
            ui::seg(look, scopes, &0, |_| Message::Done),
            ui::seg::parts(look, parts, &0, |_| Message::Done),
        ],
    )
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

/// The window's head strip, its owl on the account's colour (smoothness.md,
/// section 7), in both themes.
#[test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
fn the_head_strip() {
    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let window = world_window(Lang::French, scheme);
        let name = format!("head-strip-{}", scheme_name(scheme));
        shoot(&dir, &name, (1280.0, 56.0), window.look(), window.view());
    }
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

mod sheets {
    //! The sheets that sign accounts in (window-reading.md, sections 8
    //! and 10): each step of adding one, from the desktop's accounts and
    //! from an IMAP server, a refusal under the fields, naming and its
    //! survey, "Avant de copier", the first start without "Annuler", the
    //! copy waiting with its banner; signing in again through GNOME and
    //! with a password. The daemon's answers are the test's own.

    use std::path::PathBuf;

    use owl_config::{Colour, Paths, Presence, Provider, SignInMethod};
    use owl_link::{
        AccountsAnswer, AddAccountAnswer, CopyFacts, DesktopAccount, DesktopAccountsAnswer, Event,
        FoundBy, FoundServer, Problem, QuotaFacts, SurveyEvent, SyncState, TrySignInAnswer,
    };
    use owl_types::Reason;
    use owl_window::desktop::Desktop;
    use owl_window::link::{Daemon, LinkEvent};
    use owl_window::sheets::{Answer, Msg, add, reconnect};
    use owl_window::theme::Scheme;
    use owl_window::{Boot, Message, Window};
    use owl_words::Lang;

    use super::{scheme_name, shoot, shots};
    use crate::common::{accounts, id, up_to_date};

    const SIZE: (f32, f32) = (1280.0, 800.0);
    const PERSO: &str = "_alex.martin.perso@gmail.com";
    const LEO: &str = "leo.martin@lycee-jean-moulin.example";

    pub(super) fn window(lang: Lang, scheme: Scheme, world: bool) -> Window {
        let paths = Paths::from_lookup(|name| match name {
            "HOME" => Some("/home/alex".into()),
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
            conversation: None,
            activation_token: None,
            session_bus: None,
            desktop: Desktop {
                home: Some("/home/alex".into()),
                ..Desktop::none()
            },
            clock: owl_window::clock::Clock::System,
            restart: Default::default(),
        };
        let (mut window, _) = Window::new(boot);
        let _ = window.update(Message::Scheme(scheme));
        if world {
            // Perso signs in with an app password at Gmail, Léo with its
            // password at its school's server.
            let Event::Accounts(mut answer) = accounts("#8FB3FF") else {
                unreachable!("the world's accounts")
            };
            for account in &mut answer.accounts {
                let settings = account.settings.as_mut().unwrap();
                match account.id.as_str() {
                    "perso" => {
                        settings.address = PERSO.to_owned();
                        settings.sign_in = SignInMethod::AppPassword;
                    }
                    "leo" => {
                        settings.provider = Provider::Imap;
                        settings.sign_in = SignInMethod::AppPassword;
                        settings.server = Some("imap.lycee-jean-moulin.example:993".to_owned());
                        settings.presence = Presence::OnDemand;
                    }
                    _ => {}
                }
            }
            send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Accounts(answer)))),
            );
            send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                    account: id("travail"),
                    sync: Box::new(up_to_date()),
                }))),
            );
        }
        window
    }

    pub(super) fn send(window: &mut Window, message: Message) {
        let _ = window.update(message);
    }

    pub(super) fn sheet(window: &mut Window, msg: Msg) {
        send(window, Message::Sheet(msg));
    }

    pub(super) fn answer(window: &mut Window, answer: Answer) {
        let msg = window.sheets().answering(answer);
        sheet(window, msg);
    }

    fn gnome(added: bool) -> DesktopAccountsAnswer {
        DesktopAccountsAnswer {
            available: true,
            accounts: vec![
                DesktopAccount {
                    goa_account: "account_1".to_owned(),
                    address: "alex.martin@ondine.example".to_owned(),
                    kind: owl_link::GoogleKind::Workspace,
                    added: added.then(|| id("travail")),
                },
                DesktopAccount {
                    goa_account: "account_2".to_owned(),
                    address: PERSO.to_owned(),
                    kind: owl_link::GoogleKind::Gmail,
                    added: None,
                },
            ],
        }
    }

    fn facts(gmail: bool) -> CopyFacts {
        if gmail {
            CopyFacts {
                gmail: true,
                messages: 12_480,
                bytes: 11_600_000_000,
                recent_messages: 312,
                recent_bytes: 85_000_000,
                junk_messages: 214,
                free_disk: Some(318_000_000_000),
                budget: 2_000_000_000,
                recent_seconds: 2_400,
                all_seconds: 6 * 86_400,
                quota: Some(QuotaFacts {
                    used: 14_200_000_000,
                    limit: 15_000_000_000,
                }),
                warnings: vec!["all_mail_hidden".to_owned()],
            }
        } else {
            CopyFacts {
                gmail: false,
                messages: 2_315,
                bytes: 640_000_000,
                recent_messages: 96,
                recent_bytes: 21_000_000,
                junk_messages: 40,
                free_disk: Some(318_000_000_000),
                budget: 2_000_000_000,
                recent_seconds: 600,
                all_seconds: 4 * 3_600,
                quota: Some(QuotaFacts {
                    used: 640_000_000,
                    limit: 5_000_000_000,
                }),
                warnings: Vec::new(),
            }
        }
    }

    /// Signed in at `attempt`, named, surveyed (or not yet).
    fn named(window: &mut Window, attempt: u64, gmail: bool, surveyed: bool) {
        answer(
            window,
            Answer::Tried(Ok(TrySignInAnswer { attempt, gmail })),
        );
        if surveyed {
            sheet(
                window,
                Msg::Survey(Box::new(SurveyEvent {
                    attempt,
                    facts: Some(facts(gmail)),
                    problem: None,
                })),
            );
        }
        let name = if gmail { "Perso" } else { "Léo" };
        sheet(window, Msg::Add(add::Msg::Name(name.to_owned())));
        if !gmail {
            sheet(
                window,
                Msg::Add(add::Msg::Colour(
                    Colour::try_from("#3FB8AF".to_owned()).unwrap(),
                )),
            );
            sheet(window, Msg::Add(add::Msg::Presence(Presence::OnDemand)));
        } else {
            sheet(
                window,
                Msg::Add(add::Msg::Colour(
                    Colour::try_from("#E07AB5".to_owned()).unwrap(),
                )),
            );
        }
    }

    /// Named, then written: "Avant de copier".
    fn before(window: &mut Window, gmail: bool) {
        named(window, 1, gmail, true);
        sheet(window, Msg::Add(add::Msg::Next));
        let account = if gmail { "perso2" } else { "leo2" };
        answer(
            window,
            Answer::Added(Ok(AddAccountAnswer {
                account: id(account),
                store: PathBuf::from(format!("/home/alex/.local/share/hocus-owl/{account}")),
                facts: facts(gmail),
                started: false,
            })),
        );
    }

    fn imap(window: &mut Window, address: &str, server: &str, by: FoundBy) {
        sheet(window, Msg::Add(add::Msg::MailServer));
        sheet(window, Msg::Add(add::Msg::Address(address.to_owned())));
        answer(
            window,
            Answer::Found(
                address.to_owned(),
                Ok(FoundServer {
                    server: server.to_owned(),
                    found_by: by,
                    answered: true,
                    smtp: None,
                }),
            ),
        );
        sheet(
            window,
            Msg::Add(add::Msg::Password(owl_link::AppPassword::new(
                "abcdabcdabcdabcd",
            ))),
        );
    }

    #[test]
    #[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
    fn the_sheets_that_sign_accounts_in() {
        let dir = shots();
        for scheme in [Scheme::Light, Scheme::Dark] {
            for lang in Lang::ALL {
                let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
                let shot = |name: &str, window: &Window| {
                    shoot(
                        &dir,
                        &format!("{name}-{suffix}"),
                        SIZE,
                        window.look(),
                        window.view(),
                    );
                };

                // The first start: no account, no "Annuler".
                let mut w = window(lang, scheme, false);
                send(
                    &mut w,
                    Message::Link(LinkEvent::Event(Box::new(Event::Accounts(
                        AccountsAnswer {
                            agents_on: true,
                            appearance: None,
                            spelling: Vec::new(),
                            accounts: Vec::new(),
                        },
                    )))),
                );
                sheet(&mut w, Msg::OpenAdd);
                answer(&mut w, Answer::Desktop(Ok(gnome(false))));
                shot("add-1-first", &w);

                // Another account: one added already, greyed; "Annuler".
                let mut w = window(lang, scheme, true);
                sheet(&mut w, Msg::OpenAdd);
                answer(&mut w, Answer::Desktop(Ok(gnome(true))));
                shot("add-1-desktop", &w);
                // Its sign-in refused, under the list.
                sheet(&mut w, Msg::Add(add::Msg::SignIn));
                answer(
                    &mut w,
                    Answer::Tried(Err(Problem::new(Reason::GoaAttention.as_str(), "x"))),
                );
                shot("add-1-desktop-refused", &w);
                // Not there: GNOME's Settings, waited for.
                sheet(&mut w, Msg::Add(add::Msg::AddOnline));
                shot("add-1-gnome", &w);

                // No GNOME accounts here: a mail server only.
                let mut w = window(lang, scheme, true);
                sheet(&mut w, Msg::OpenAdd);
                answer(
                    &mut w,
                    Answer::Desktop(Ok(DesktopAccountsAnswer {
                        available: false,
                        accounts: Vec::new(),
                    })),
                );
                shot("add-1-no-gnome", &w);
                // An IMAP server at Gmail: its app password said.
                imap(&mut w, PERSO, "imap.gmail.com:993", FoundBy::Gmail);
                shot("add-1-imap-gmail", &w);
                sheet(&mut w, Msg::Add(add::Msg::SignIn));
                answer(
                    &mut w,
                    Answer::Tried(Err(Problem::new(Reason::AppPasswordRequired.as_str(), "x"))),
                );
                shot("add-1-imap-gmail-refused", &w);

                // An IMAP server elsewhere, found, its password refused.
                let mut w = window(lang, scheme, true);
                sheet(&mut w, Msg::OpenAdd);
                answer(&mut w, Answer::Desktop(Ok(gnome(true))));
                imap(
                    &mut w,
                    LEO,
                    "imap.lycee-jean-moulin.example:993",
                    FoundBy::Guess,
                );
                sheet(&mut w, Msg::Add(add::Msg::SignIn));
                answer(
                    &mut w,
                    Answer::Tried(Err(Problem::new(Reason::PasswordRefused.as_str(), "x"))),
                );
                shot("add-1-imap-refused", &w);

                // Naming: while surveyed, then surveyed.
                let mut w = window(lang, scheme, true);
                sheet(&mut w, Msg::OpenAdd);
                answer(&mut w, Answer::Desktop(Ok(gnome(true))));
                sheet(&mut w, Msg::Add(add::Msg::SignIn));
                named(&mut w, 1, true, false);
                shot("add-2-surveying", &w);
                sheet(
                    &mut w,
                    Msg::Survey(Box::new(SurveyEvent {
                        attempt: 1,
                        facts: Some(facts(true)),
                        problem: None,
                    })),
                );
                shot("add-2-named", &w);

                // "Avant de copier": Gmail almost full and hiding All
                // Mail; a school's server.
                let mut w = window(lang, scheme, true);
                sheet(&mut w, Msg::OpenAdd);
                answer(&mut w, Answer::Desktop(Ok(gnome(true))));
                sheet(&mut w, Msg::Add(add::Msg::SignIn));
                before(&mut w, true);
                shot("add-3-before-gmail", &w);
                let mut w = window(lang, scheme, true);
                sheet(&mut w, Msg::OpenAdd);
                answer(&mut w, Answer::Desktop(Ok(gnome(true))));
                imap(
                    &mut w,
                    LEO,
                    "imap.lycee-jean-moulin.example:993",
                    FoundBy::Guess,
                );
                sheet(&mut w, Msg::Add(add::Msg::SignIn));
                before(&mut w, false);
                shot("add-3-before-server", &w);

                // "Pas maintenant": the copy waits, its banner says so.
                let mut w = window(lang, scheme, true);
                let mut waiting = up_to_date();
                waiting.state = SyncState::WaitingToStart;
                send(
                    &mut w,
                    Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                        account: id("travail"),
                        sync: Box::new(waiting),
                    }))),
                );
                shot("add-waiting-banner", &w);

                // Signing in again through GNOME: asked, waited for, a
                // refusal while it still asks, done.
                let mut w = window(lang, scheme, true);
                let mut needs = up_to_date();
                needs.state = SyncState::NeedsSignIn;
                needs.reason = Some(Reason::GoaAttention);
                send(
                    &mut w,
                    Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                        account: id("travail"),
                        sync: Box::new(needs.clone()),
                    }))),
                );
                sheet(&mut w, Msg::OpenReconnect(id("travail")));
                shot("reconnect-gnome", &w);
                sheet(&mut w, Msg::Reconnect(reconnect::Msg::OpenOnlineAccounts));
                shot("reconnect-gnome-wait", &w);
                sheet(&mut w, Msg::Focused);
                answer(
                    &mut w,
                    Answer::Reconnected(Err(Problem::new(Reason::GoaAttention.as_str(), "x"))),
                );
                shot("reconnect-gnome-still", &w);
                sheet(&mut w, Msg::Focused);
                answer(
                    &mut w,
                    Answer::Reconnected(Ok(owl_link::DoneAnswer {
                        words: String::new(),
                    })),
                );
                shot("reconnect-done", &w);

                // With a new password: Gmail's app password, refused;
                // a school's server.
                let mut w = window(lang, scheme, true);
                needs.reason = Some(Reason::PasswordRefused);
                send(
                    &mut w,
                    Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                        account: id("perso"),
                        sync: Box::new(needs.clone()),
                    }))),
                );
                sheet(&mut w, Msg::OpenReconnect(id("perso")));
                shot("reconnect-password-gmail", &w);
                sheet(
                    &mut w,
                    Msg::Reconnect(reconnect::Msg::Password(owl_link::AppPassword::new(
                        "abcdabcdabcdabcd",
                    ))),
                );
                sheet(&mut w, Msg::Reconnect(reconnect::Msg::SignIn));
                answer(
                    &mut w,
                    Answer::Reconnected(Err(Problem::new(Reason::PasswordRefused.as_str(), "x"))),
                );
                shot("reconnect-password-refused", &w);
                let mut w = window(lang, scheme, true);
                send(
                    &mut w,
                    Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                        account: id("leo"),
                        sync: Box::new(needs.clone()),
                    }))),
                );
                sheet(&mut w, Msg::OpenReconnect(id("leo")));
                shot("reconnect-password-server", &w);
            }
        }
    }
}

mod settings {
    //! An account's settings (window-reading.md, section 9): the sheet in
    //! each agents' reading, the set-apart part with its senders, its
    //! counts and "Voir lesquelles", a refusal, the agents cut off; the
    //! name and the signature its mail carries;
    //! removing, its copy kept or erased, at Gmail and at a server; a kept
    //! copy's own sheet and its erasing. The daemon's answers are the
    //! test's own.

    use owl_link::{AccountRights, AccountStatus, AccountsAnswer, Event, Problem, StatusAnswer};
    use owl_store::ApartCounts;
    use owl_types::AgentsRead;
    use owl_window::link::LinkEvent;
    use owl_window::sheets::settings::Part;
    use owl_window::sheets::{Answer, Msg, Setting, settings};
    use owl_window::theme::Scheme;
    use owl_window::{Message, Window};
    use owl_words::Lang;

    use super::sheets::{answer, send, sheet, window};
    use super::{scheme_name, shoot, shoot_scrolled, shots};
    use crate::common::id;

    /// Tall enough for the whole sheet.
    const SIZE: (f32, f32) = (1280.0, 1500.0);
    /// The window as it opens: what a part taller than it does.
    const WINDOW: (f32, f32) = (1280.0, 800.0);

    /// The world's accounts, `edit` applied, as the daemon tells them;
    /// agents on or cut off.
    fn told(window: &mut Window, agents_on: bool, edit: impl FnOnce(&mut [AccountRights])) {
        let mut accounts = window.accounts().to_vec();
        edit(&mut accounts);
        send(
            window,
            Message::Link(LinkEvent::Event(Box::new(Event::Accounts(
                AccountsAnswer {
                    agents_on,
                    appearance: Some(window.appearance()),
                    spelling: Vec::new(),
                    accounts,
                },
            )))),
        );
    }

    fn of<'a>(accounts: &'a mut [AccountRights], account: &str) -> &'a mut AccountRights {
        accounts.iter_mut().find(|a| a.id == id(account)).unwrap()
    }

    /// The settings of `account` open at `part`, its size and what is set
    /// apart as the daemon and the store would say.
    fn open(window: &mut Window, account: &str, part: Part) {
        sheet(window, Msg::OpenSettings(id(account)));
        sheet(window, Msg::Settings(settings::Msg::Part(part)));
        let status = StatusAnswer {
            accounts: ["travail", "perso", "leo"]
                .into_iter()
                .map(|a| AccountStatus {
                    id: id(a),
                    name: a.to_owned(),
                    state: "ready".to_owned(),
                    words: None,
                    messages: 48_213,
                    size: 21_400_000_000,
                    address: None,
                    sync: None,
                    wire: None,
                    pruned: None,
                })
                .collect(),
            ..StatusAnswer::default()
        };
        answer(window, Answer::Status(Ok(status)));
        let settings = window
            .accounts()
            .iter()
            .find(|a| a.id == id(account))
            .and_then(|a| a.settings.as_ref())
            .unwrap();
        let apart = owl_window::app::apart_of(settings);
        answer(
            window,
            Answer::Counted(
                id(account),
                apart,
                Some(ApartCounts {
                    conversations: 6,
                    secret: 2,
                    confidential: 1,
                    sender: 2,
                    by_hand: 1,
                    unsure: 0,
                    unchecked: 0,
                }),
            ),
        );
    }

    fn senders(accounts: &mut [AccountRights]) {
        of(accounts, "travail")
            .settings
            .as_mut()
            .unwrap()
            .set_apart_senders = vec![
            "@verrieres-lenoir.example".to_owned(),
            "rh@ondine.example".to_owned(),
        ];
    }

    /// The sheet's three parts and "Tous les comptes" under each (section
    /// 9, S54), in a window of the usual size: Travail's (Gmail), its
    /// addresses and its signature in "Écrire", what is not for the
    /// agents in "Les agents", the agents cut off; the club's (a plain
    /// server), its folders in "Le compte".
    #[test]
    #[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
    fn the_settings_parts() {
        use owl_window::sheets::Folders;

        use super::opening::club;

        let dir = shots();
        let lang = Lang::French;
        for scheme in [Scheme::Light, Scheme::Dark] {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let shoot_at = |name: &str, window: &Window, size: (f32, f32)| {
                shoot(
                    &dir,
                    &format!("parts-{name}-{suffix}"),
                    size,
                    window.look(),
                    window.view(),
                );
            };
            let shot = |name: &str, window: &Window| shoot_at(name, window, WINDOW);
            // A part taller than the window scrolls there, above "Tous
            // les comptes": whole too.
            let tall = |name: &str, window: &Window| {
                shot(name, window);
                shoot_at(&format!("{name}-whole"), window, SIZE);
            };
            let mut w = window(lang, scheme, true);
            told(&mut w, true, |a| {
                senders(a);
                let settings = of(a, "travail").settings.as_mut().unwrap();
                settings.display_name = "Alex Martin".to_owned();
                settings.signature =
                    "Alex Martin\nOndine · direction technique\n06 00 00 00 00".to_owned();
            });
            open(&mut w, "travail", Part::Account);
            shot("gmail-account", &w);
            sheet(&mut w, Msg::Settings(settings::Msg::Part(Part::Writing)));
            shot("gmail-writing", &w);
            sheet(&mut w, Msg::Settings(settings::Msg::Part(Part::Agents)));
            tall("gmail-agents", &w);
            told(&mut w, false, senders);
            tall("gmail-agents-cut", &w);

            let mut w = window(lang, scheme, true);
            club(&mut w);
            open(&mut w, "leo", Part::Account);
            answer(
                &mut w,
                Answer::Folders(
                    id("leo"),
                    Folders {
                        archive: Some("Archive".to_owned()),
                        sent: Some("Sent".to_owned()),
                        drafts: Some(Some("Drafts".to_owned())),
                    },
                ),
            );
            tall("server-account", &w);
            sheet(&mut w, Msg::Settings(settings::Msg::Part(Part::Writing)));
            shot("server-writing", &w);
            sheet(&mut w, Msg::Settings(settings::Msg::Part(Part::Agents)));
            shot("server-agents", &w);
        }
    }

    /// "Tous les comptes" and "Fermer" pinned at the sheet's foot (section
    /// 9, #247): "Les agents", taller than the window as it opens, at its
    /// top then scrolled to its end, the block on the screen in both.
    #[test]
    #[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
    fn the_block_for_every_account_stays_on_the_screen() {
        let dir = shots();
        let lang = Lang::French;
        for scheme in [Scheme::Light, Scheme::Dark] {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut w = window(lang, scheme, true);
            told(&mut w, true, senders);
            open(&mut w, "travail", Part::Agents);
            shoot(
                &dir,
                &format!("pinned-agents-top-{suffix}"),
                WINDOW,
                w.look(),
                w.view(),
            );
            shoot_scrolled(
                &dir,
                &format!("pinned-agents-scrolled-{suffix}"),
                WINDOW,
                w.look(),
                w.view(),
                (iced::Point::new(640.0, 400.0), 2000.0),
            );
        }
    }

    /// "Apparence" (section 3, #247, S55): "Sombre" chosen on a light
    /// desktop and "Clair" on a dark one, as the daemon tells the choice;
    /// the window with a mail the reader drew, then the settings sheet
    /// over it, its choice shown in "Tous les comptes".
    #[tokio::test]
    #[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
    async fn the_window_s_own_look() {
        use owl_config::Appearance;
        use owl_window::reader::{self, Body};

        use crate::reader::{mail_of, scene};

        let dir = shots();
        for (name, desktop, appearance) in [
            ("dark-on-a-light-desktop", Scheme::Light, Appearance::Dark),
            ("light-on-a-dark-desktop", Scheme::Dark, Appearance::Light),
        ] {
            let mut s = scene(false).await;
            s.w.update(Message::Reader(reader::Msg::Scale(2.0)));
            s.w.update(Message::Scheme(desktop));
            let accounts = s.w.window.accounts().to_vec();
            s.w.update(Message::Link(LinkEvent::Event(Box::new(Event::Accounts(
                AccountsAnswer {
                    agents_on: true,
                    appearance: Some(appearance),
                    spelling: Vec::new(),
                    accounts,
                },
            )))));
            let mail = s.mail("inbox-01-lenoir.eml");
            s.open("inbox-01-lenoir.eml").await;
            s.w.until("the mail drawn", move |w| {
                mail_of(w, mail).is_some_and(
                    |m| matches!(&m.body, Body::Read { doc: Some(d), .. } if !d.tiles.is_empty()),
                )
            })
            .await;
            let shot = |part: &str, window: &Window| {
                shoot(
                    &dir,
                    &format!("look-{name}-{part}-fr"),
                    WINDOW,
                    window.look(),
                    window.view(),
                );
            };
            shot("window", &s.w.window);
            open(&mut s.w.window, "travail", Part::Account);
            shot("sheet", &s.w.window);
        }
    }

    #[test]
    #[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
    fn the_settings_sheet() {
        let dir = shots();
        for scheme in [Scheme::Light, Scheme::Dark] {
            for lang in Lang::ALL {
                let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
                let shot = |name: &str, window: &Window| {
                    shoot(
                        &dir,
                        &format!("settings-{name}-{suffix}"),
                        SIZE,
                        window.look(),
                        window.view(),
                    );
                };

                // Travail, all but what is set apart: its checks, its
                // senders, its counts and "Voir lesquelles".
                let mut w = window(lang, scheme, true);
                told(&mut w, true, senders);
                open(&mut w, "travail", Part::Agents);
                shot("read-most", &w);
                // A sender the daemon refuses, under the field.
                sheet(
                    &mut w,
                    Msg::Settings(settings::Msg::Sender("pas une adresse".to_owned())),
                );
                sheet(&mut w, Msg::Settings(settings::Msg::AddSender));
                answer(
                    &mut w,
                    Answer::Setting(
                        Setting::Senders(Vec::new()),
                        Err(Problem::new("bad_setting", "x")),
                    ),
                );
                shot("sender-refused", &w);

                // The name and the signature Travail's mail carries.
                let mut w = window(lang, scheme, true);
                told(&mut w, true, |a| {
                    let settings = of(a, "travail").settings.as_mut().unwrap();
                    settings.display_name = "Alex Martin".to_owned();
                    settings.signature =
                        "Alex Martin\nOndine · direction technique\n06 00 00 00 00".to_owned();
                });
                open(&mut w, "travail", Part::Writing);
                shot("name-signature", &w);

                // Everything; nothing (a new account's), the agents cut.
                let mut w = window(lang, scheme, true);
                told(&mut w, true, |a| {
                    of(a, "travail").agents_read = AgentsRead::All;
                });
                open(&mut w, "travail", Part::Agents);
                shot("read-all", &w);
                let mut w = window(lang, scheme, true);
                open(&mut w, "perso", Part::Agents);
                shot("read-nothing", &w);
                told(&mut w, false, |_| {});
                shot("agents-cut", &w);

                // Agents may tidy Travail.
                let mut w = window(lang, scheme, true);
                told(&mut w, true, |a| {
                    of(a, "travail").agents_do = owl_types::AgentsDo::Tidy;
                });
                open(&mut w, "travail", Part::Agents);
                shot("do-tidy", &w);
                // Agents may prepare drafts in Travail.
                let mut w = window(lang, scheme, true);
                told(&mut w, true, |a| {
                    of(a, "travail").agents_do = owl_types::AgentsDo::Drafts;
                });
                open(&mut w, "travail", Part::Agents);
                shot("do-drafts", &w);
                // Léo: where its drafts live, on its server or here.
                for (name, drafts) in [
                    ("server-drafts", Some(Some("Drafts".to_owned()))),
                    ("server-drafts-here", Some(None)),
                ] {
                    let mut w = window(lang, scheme, true);
                    open(&mut w, "leo", Part::Account);
                    answer(
                        &mut w,
                        Answer::Folders(
                            id("leo"),
                            owl_window::sheets::Folders {
                                archive: Some("Archive".to_owned()),
                                sent: Some("Sent".to_owned()),
                                drafts,
                            },
                        ),
                    );
                    shot(name, &w);
                }
                // Léo, on its school's server: where Ranger puts its mail.
                let mut w = window(lang, scheme, true);
                open(&mut w, "leo", Part::Account);
                answer(
                    &mut w,
                    Answer::Folders(id("leo"), owl_window::sheets::Folders::default()),
                );
                shot("server-archive", &w);

                // Removing Travail (GNOME's): kept, then erased.
                let mut w = window(lang, scheme, true);
                open(&mut w, "travail", Part::Account);
                sheet(&mut w, Msg::Settings(settings::Msg::Remove));
                shot("remove-keep", &w);
                sheet(&mut w, Msg::Settings(settings::Msg::Keep(false)));
                shot("remove-erase", &w);
                // Léo, at its school's server with a password.
                let mut w = window(lang, scheme, true);
                open(&mut w, "leo", Part::Account);
                sheet(&mut w, Msg::Settings(settings::Msg::Remove));
                shot("remove-server", &w);

                // Travail kept: "Copies gardées", its sheet, its erasing.
                let mut w = window(lang, scheme, true);
                told(&mut w, true, |a| {
                    of(a, "travail").settings.as_mut().unwrap().kept = true;
                });
                open(&mut w, "travail", Part::Account);
                shot("kept", &w);
                sheet(&mut w, Msg::Settings(settings::Msg::Erase));
                shot("kept-erase", &w);
            }
        }
    }

    /// Travail's addresses (richer-writing.md section 3), beside the
    /// mockup's "Au Sprint 10", scenario 43, "Les adresses de Travail":
    /// contact@ found in Envoyés and offered, factures@ typed and offered,
    /// projets@ found and not; then factures@ picked, its name and its own
    /// signature; an address at another provider refused as typed.
    #[test]
    #[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
    fn the_account_s_addresses() {
        use owl_config::{AddressState, SendAddress};
        use owl_store::SentFrom;

        let dir = shots();
        let alias = |address: &str, name: &str, signature: &str| SendAddress {
            address: address.to_owned(),
            name: name.to_owned(),
            signature: signature.to_owned(),
            default: false,
            state: AddressState::Offered,
        };
        let found = vec![
            SentFrom {
                address: "contact@ondine.example".to_owned(),
                name: Some("Ondine, studio web".to_owned()),
                count: 412,
                newest: 1_795_797_600,
            },
            SentFrom {
                address: "projets@ondine.example".to_owned(),
                name: Some("Alex Martin".to_owned()),
                count: 3,
                newest: 1_710_410_400,
            },
        ];
        for scheme in [Scheme::Light, Scheme::Dark] {
            for lang in Lang::ALL {
                let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
                let shot = |name: &str, window: &Window| {
                    shoot(
                        &dir,
                        &format!("settings-{name}-{suffix}"),
                        SIZE,
                        window.look(),
                        window.view(),
                    );
                };
                let mut w = window(lang, scheme, true);
                told(&mut w, true, |a| {
                    let settings = of(a, "travail").settings.as_mut().unwrap();
                    settings.display_name = "Alex Martin".to_owned();
                    settings.signature =
                        "Alex Martin\nOndine · direction technique\n06 00 00 00 00".to_owned();
                    settings.addresses = vec![
                        alias("contact@ondine.example", "Ondine, studio web", ""),
                        alias(
                            "factures@ondine.example",
                            "Ondine, facturation",
                            "Ondine, facturation\nfactures@ondine.example · 02 40 00 00 00",
                        ),
                    ];
                });
                open(&mut w, "travail", Part::Writing);
                answer(&mut w, Answer::FoundAliases(id("travail"), found.clone()));
                shot("addresses", &w);

                sheet(
                    &mut w,
                    Msg::Settings(settings::Msg::PickAddress(
                        "factures@ondine.example".to_owned(),
                    )),
                );
                shot("address-signature", &w);
                sheet(
                    &mut w,
                    Msg::Settings(settings::Msg::PickAddress(
                        "contact@ondine.example".to_owned(),
                    )),
                );
                shot("address-same-signature", &w);

                sheet(&mut w, Msg::Settings(settings::Msg::AddAddress));
                sheet(
                    &mut w,
                    Msg::Settings(settings::Msg::NewAddress("devis@autre.example".to_owned())),
                );
                sheet(&mut w, Msg::Settings(settings::Msg::KeepAddress));
                shot("address-refused", &w);
            }
        }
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
                (Place::Drafts, "drafts-none"),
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

/// The empty inbox (smoothness.md, section 3; the mockup's S45): the owl
/// asleep under the moon in the list's place, the reader its paper, at
/// 1,280 px and in the narrowest window, both themes and languages; still,
/// as the window opens on it.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_empty_inbox() {
    let dir = shots();
    let bench = Bench::new();
    bench.configure_world();
    // Travail's store, holding nothing.
    drop(bench.writer("travail"));
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let look = window.look();
            shoot(
                &dir,
                &format!("empty-inbox-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );
            let narrowest = (480.0, 360.0);
            let _ = window.update(Message::Resized(iced::Size::new(narrowest.0, narrowest.1)));
            shoot(
                &dir,
                &format!("empty-inbox-narrowest-{suffix}"),
                narrowest,
                look,
                window.view(),
            );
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

/// An account's settings from its own room (window-reading.md, section 4;
/// the mockup's S51): the sidebar at rest, the gear on the account shown
/// and on no other; Perso's room under the pointer, its gear and what it
/// says; Perso's settings opened from it, Travail still the account shown.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_room_s_gear() {
    use crate::common::world_window;
    use crate::sidebar::{click_at, gear_of, point_at};
    use owl_window::desktop::Desktop;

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
            let mut window = world_window(&bench, lang, scheme, Desktop::none()).await;
            let look = window.look();
            say_state(&mut window, "perso", up_to_date());
            say_state(&mut window, "leo", up_to_date());
            shoot(
                &dir,
                &format!("gear-rest-{suffix}"),
                size,
                look,
                window.view(),
            );

            let gear = gear_of(&window, "Perso");
            // The pointer on Perso's name, then on its gear.
            let name = iced::Point::new(90.0, gear.y);
            point_at(&mut window, name).await;
            shoot_at(
                &dir,
                &format!("gear-room-hovered-{suffix}"),
                size,
                look,
                window.view(),
                Some(name),
            );
            shoot_at(
                &dir,
                &format!("gear-hovered-{suffix}"),
                size,
                look,
                window.view(),
                Some(gear),
            );

            click_at(&mut window, gear).await;
            assert_eq!(
                window.sheets().settings().map(|s| s.account()),
                Some(&id("perso"))
            );
            assert_eq!(window.current(), Some(&id("travail")));
            shoot(
                &dir,
                &format!("gear-settings-of-perso-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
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

    use crate::common::{accounts_with, world_window};
    use crate::sidebar::{copying, table};
    use owl_window::desktop::Desktop;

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
            let mut window = world_window(&bench, lang, scheme, Desktop::none()).await;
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

/// The reader on the world's mail and the reader's fixtures (ticket 9):
/// S31's mails (both checks and the deceptive link's sheet, one check
/// alone of each kind, images blocked and shown, the plain view), the
/// newsletter, a conversation and its popover, attachments, a
/// header-only, a damaged and an encrypted mail, the reader killed. The
/// reader process runs; the remote images are the test's own.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_reader() {
    use owl_store::Audience;
    use owl_types::LocalId;
    use owl_window::list::{self, Spot};
    use owl_window::reader::{Body, Key, Msg};
    use rustix::process::{Pid, Signal, kill_process};

    use crate::common::{put_headers_only, world_boot};
    use crate::driven::Driven;
    use crate::reader::{mail_of, reader_desktop, settled};

    let dir = shots();
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            let world = bench.seed_world("travail", "alex.martin@ondine.example");
            let mut mails: Vec<(String, LocalId)> = owl_bench::fixture_messages("world/travail")
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .zip(world)
                .collect();
            mails.extend(bench.seed_reader("travail", "alex.martin@ondine.example", &[]));
            // A mail copied by its header only.
            let college = std::fs::read(
                owl_bench::fixture("world")
                    .join("leo")
                    .join("inbox-02-college.eml"),
            )
            .unwrap();
            let mut store = bench.writer("travail");
            mails.push((
                "header-only".to_owned(),
                put_headers_only(&mut store, "alex.martin@ondine.example", &college, 2000),
            ));
            owl_sync::threads::thread_new(&mut store).unwrap();
            drop(store);
            let perso = bench.seed_world("perso", "alex.martin@example.com");
            let (desktop, _started, _web) = reader_desktop(&bench);
            let boot = world_boot(&bench, "travail", lang, desktop);
            let mut w = Driven::boot(&bench, None, boot);
            w.update(Message::Scheme(scheme));
            w.update(Message::Reader(Msg::Scale(2.0)));
            w.update(Message::Link(LinkEvent::Event(Box::new(accounts(
                "#8FB3FF",
            )))));
            for account in ["travail", "perso"] {
                w.update(Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                    account: id(account),
                    sync: Box::new(up_to_date()),
                }))));
            }
            w.until("Travail's inbox and a reader", |w| {
                !w.list().listing().entries.is_empty() && w.reader().pid().is_some()
            })
            .await;
            let look = w.window.look();

            // Opens `message` of the account shown, and waits for its
            // first tiles.
            async fn open(w: &mut Driven, account: &str, message: LocalId) {
                let store = w.window.store(&id(account)).cloned().unwrap();
                let conversation = store
                    .read(move |r| r.briefs(&[message], &Audience::User).unwrap())
                    .await
                    .unwrap()[0]
                    .conversation;
                w.update(Message::List(list::Message::Press(Spot::Conversation(
                    conversation,
                ))));
                w.until("the mail drawn", move |w| drawn(w, message)).await;
            }
            fn drawn(w: &Window, message: LocalId) -> bool {
                mail_of(w, message).is_some_and(|m| {
                    settled(&m.body)
                        && match &m.body {
                            Body::Read { doc: Some(doc), .. } => !doc.tiles.is_empty(),
                            _ => true,
                        }
                })
            }
            let mail = |name: &str| {
                mails
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, id)| *id)
                    .unwrap()
            };
            let shot = |w: &Driven, name: &str| {
                shoot(
                    &dir,
                    &format!("reader-{name}-{suffix}"),
                    size,
                    look,
                    w.window.view(),
                );
            };

            // Gérard's conversation: its earlier mails folded.
            open(&mut w, "travail", mail("inbox-01-lenoir.eml")).await;
            shot(&w, "conversation");
            w.update(Message::Reader(Msg::Apart));
            shot(&w, "not-for-agents");
            w.update(Message::Reader(Msg::ClosePopover));

            // The newsletter: images blocked, then shown for this mail.
            let newsletter = mail("inbox-06-lettre.eml");
            open(&mut w, "travail", newsletter).await;
            shot(&w, "newsletter");
            w.update(Message::Reader(Msg::ImagesOnce(newsletter)));
            w.until("the newsletter with its images", move |w| {
                mail_of(w, newsletter).is_some_and(|m| {
                    matches!(m.images, owl_window::reader::Images::Fetched { .. })
                        && matches!(&m.body, Body::Read { doc: Some(d), .. } if !d.tiles.is_empty())
                })
            })
            .await;
            shot(&w, "newsletter-images");
            w.update(Message::Reader(Msg::Key(Key::Plain)));
            w.until("the newsletter's plain text", move |w| drawn(w, newsletter))
                .await;
            shot(&w, "newsletter-plain");
            w.update(Message::Reader(Msg::Key(Key::Plain)));

            // One check alone, each kind.
            open(&mut w, "travail", mail("inbox-21-rivage.eml")).await;
            shot(&w, "one-check-auth");
            open(&mut w, "travail", mail("inbox-22-ondine.eml")).await;
            shot(&w, "one-check-link");

            // Attachments, one saved.
            let dumas = mail("inbox-23-dumas.eml");
            open(&mut w, "travail", dumas).await;
            shot(&w, "attachments");
            w.update(Message::Reader(Msg::SaveAttachment(dumas, 0)));
            w.until("saved", move |w| {
                mail_of(w, dumas).is_some_and(|m| m.notice.is_some())
            })
            .await;
            shot(&w, "attachments-saved");

            // Damaged, encrypted, by its header only.
            open(&mut w, "travail", mail("inbox-25-benali.eml")).await;
            shot(&w, "damaged");
            open(&mut w, "travail", mail("inbox-24-roux.eml")).await;
            shot(&w, "encrypted");
            open(&mut w, "travail", mail("header-only")).await;
            shot(&w, "header-only");

            // The reader killed: the newsletter's plain alternative.
            open(&mut w, "travail", newsletter).await;
            let pid = w.window.reader().pid().unwrap();
            kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::KILL).unwrap();
            w.until("the plain alternative", move |w| {
                mail_of(w, newsletter)
                    .is_some_and(|m| matches!(m.body, Body::Read { fallback: true, .. }))
            })
            .await;
            shot(&w, "killed");
            w.until("another reader", move |w| {
                w.reader().pid().is_some_and(|p| p != pid)
            })
            .await;

            // Perso's phishing mail: both checks, its link's target, its
            // sheet, its plain text.
            w.update(Message::Link(LinkEvent::Event(Box::new(Event::Show {
                account: Some(id("perso")),
                conversation: None,
                message: None,
                activation_token: None,
                sheet: None,
                place: None,
                outbox: None,
                mailto: None,
            }))));
            w.until("Perso's inbox", |w| {
                w.current() == Some(&id("perso")) && !w.list().listing().entries.is_empty()
            })
            .await;
            let colibri = owl_bench::fixture_messages("world/perso")
                .iter()
                .position(|p| p.ends_with("inbox-02-colibri.eml"))
                .map(|n| perso[n])
                .unwrap();
            open(&mut w, "perso", colibri).await;
            shot(&w, "phishing");
            let links = w.window.reader().links();
            let deceptive = links.iter().position(|(_, _, l)| l.deceptive).unwrap();
            for _ in 0..=deceptive {
                w.update(Message::Reader(Msg::Key(Key::Next)));
            }
            w.until("the link's target", |w| w.reader().link_focused())
                .await;
            shot(&w, "phishing-status");
            w.update(Message::List(list::Message::Key(list::Key::Open)));
            w.until("the sheet", |w| w.reader().sheet().is_some()).await;
            shot(&w, "phishing-sheet");
            w.update(Message::Reader(Msg::CloseSheet));
            w.update(Message::Reader(Msg::Key(Key::Plain)));
            w.until("its plain text", move |w| drawn(w, colibri)).await;
            shot(&w, "phishing-plain");
        }
    }
}

/// #202, beside the mockup's S47: Gérard's nine mails, two unread, opened
/// on the oldest unread, the read ones folded above it; both themes.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_long_conversation() {
    use iced::Size;
    use owl_window::reader::{Body, Msg, PageEvent};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = crate::reader::scene_long().await;
        let w = &mut s.w;
        w.update(Message::Scheme(scheme));
        w.update(Message::Reader(Msg::Scale(2.0)));
        w.update(Message::Resized(Size::new(1366.0, 768.0)));
        s.open("inbox-07-lenoir.eml").await;
        let w = &mut s.w;
        w.until("its open mails laid out", |w| {
            w.reader().shown().is_some_and(|s| {
                s.mails
                    .iter()
                    .filter(|m| m.open)
                    .all(|m| crate::reader::settled(&m.body))
            })
        })
        .await;
        // Every tile of every open mail, as scrolling would ask.
        let pages: Vec<(u64, f32)> = w
            .window
            .reader()
            .shown()
            .into_iter()
            .flat_map(|s| s.mails.iter())
            .filter_map(|m| match &m.body {
                Body::Read { doc: Some(doc), .. } => Some((doc.id, doc.laid.as_ref()?.height)),
                _ => None,
            })
            .collect();
        for (doc, height) in &pages {
            w.update(Message::Reader(Msg::Page(
                *doc,
                PageEvent::Paint {
                    y: 0.0,
                    height: *height,
                },
            )));
        }
        w.until("every tile", move |w| {
            w.reader().shown().is_some_and(|s| {
                s.mails.iter().all(|m| match &m.body {
                    Body::Read { doc: Some(doc), .. } => doc
                        .laid
                        .as_ref()
                        .is_none_or(|l| doc.tiles.len() as f32 >= (l.height / 512.0).ceil()),
                    _ => true,
                })
            })
        })
        .await;
        shoot(
            &dir,
            &format!("s47-long-conversation-{}", scheme_name(scheme)),
            (1366.0, 768.0),
            w.window.look(),
            w.window.view(),
        );
    }
}

/// Every tile of every open mail, as scrolling would ask, painted.
async fn painted(w: &mut crate::driven::Driven) {
    use owl_window::reader::{Body, Msg, PageEvent};
    w.until("its open mails laid out", |w| {
        w.reader().shown().is_some_and(|s| {
            s.mails
                .iter()
                .filter(|m| m.open)
                .all(|m| crate::reader::settled(&m.body))
        })
    })
    .await;
    let pages: Vec<(u64, f32)> = w
        .window
        .reader()
        .shown()
        .into_iter()
        .flat_map(|s| s.mails.iter())
        .filter(|m| m.open)
        .filter_map(|m| match &m.body {
            Body::Read { doc: Some(doc), .. } => Some((doc.id, doc.laid.as_ref()?.height)),
            _ => None,
        })
        .collect();
    for (doc, height) in &pages {
        w.update(Message::Reader(Msg::Page(
            *doc,
            PageEvent::Paint {
                y: 0.0,
                height: *height,
            },
        )));
    }
    // The tiles come from the reader process, which `settled` does not
    // wait for.
    w.until("every tile", |w| {
        w.reader().shown().is_some_and(|s| {
            s.mails.iter().filter(|m| m.open).all(|m| match &m.body {
                Body::Read { doc: Some(doc), .. } => doc
                    .laid
                    .as_ref()
                    .is_none_or(|l| doc.tiles.len() as f32 >= (l.height / 512.0).ceil()),
                _ => true,
            })
        })
    })
    .await;
}

/// #267, beside the mockup's S58: Ctrl+F's field, empty; "jeudi" in
/// the open mails, then the next place; "comptes", three folded mails
/// opened, and the first of them scrolled to; "acompte", nothing; both
/// themes.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_find_in_the_open_mail() {
    use iced::Size;
    use owl_window::reader::{FindMsg, Msg};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = crate::reader::scene_long().await;
        let w = &mut s.w;
        w.update(Message::Scheme(scheme));
        w.update(Message::Reader(Msg::Scale(2.0)));
        w.update(Message::Resized(Size::new(1366.0, 768.0)));
        s.open("inbox-07-lenoir.eml").await;
        let w = &mut s.w;
        painted(w).await;
        let name = scheme_name(scheme);
        let find = |m| Message::Reader(Msg::Find(m));
        let said = |w: &Window| {
            w.reader().find_settled() && w.reader().find_said().is_some_and(|(s, _)| !s.is_empty())
        };
        w.update(find(FindMsg::Open));
        let shot = |w: &crate::driven::Driven, what: &str| {
            shoot(
                &dir,
                &format!("s58-{what}-{name}"),
                (1366.0, 768.0),
                w.window.look(),
                w.window.view(),
            );
        };
        shot(w, "field");
        for (what, typed, steps) in [
            ("jeudi", "jeudi", 0),
            ("next", "jeudi", 1),
            ("comptes", "comptes", 0),
            ("none", "acompte", 0),
        ] {
            w.update(find(FindMsg::Typed(typed.to_owned())));
            w.until("the count", said).await;
            for _ in 0..steps {
                w.update(find(FindMsg::Step { back: false }));
            }
            painted(w).await;
            w.until("the count", said).await;
            shot(w, what);
            // A shot is a fresh page, held on the mail to read: the
            // column's scroll to the first place (archive-02, above) is
            // stood for by the wheel turned up.
            if what == "comptes" {
                shoot_scrolled(
                    &dir,
                    &format!("s58-comptes-first-{name}"),
                    (1366.0, 768.0),
                    w.window.look(),
                    w.window.view(),
                    (iced::Point::new(1000.0, 500.0), -900.0),
                );
            }
        }
    }
}

/// #268, beside the mockup's S59: "Imprimer" last in the reader's
/// toolbar and a printer in each open mail's head; Ctrl+P, the toast
/// while the reader makes the PDF; both themes. The PDF the (fake)
/// desktop was handed is written as `s59-printed.pdf`.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_print() {
    use iced::Size;
    use iced::keyboard::Modifiers;
    use owl_bench::{Dialog, FakePrint, Sandbox};
    use owl_window::reader::Msg;

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let bus_box = Sandbox::new();
        let bus = bus_box.bus();
        let fake = FakePrint::start(&bus, Dialog::Print);
        let mut s = crate::reader::scene_printing(bus.address()).await;
        let w = &mut s.w;
        w.update(Message::Scheme(scheme));
        w.update(Message::Reader(Msg::Scale(2.0)));
        w.update(Message::Resized(Size::new(1366.0, 768.0)));
        s.open("inbox-01-lenoir.eml").await;
        let w = &mut s.w;
        painted(w).await;
        let name = scheme_name(scheme);
        let shot = |w: &crate::driven::Driven, what: &str| {
            shoot(
                &dir,
                &format!("s59-{what}-{name}"),
                (1366.0, 768.0),
                w.window.look(),
                w.window.view(),
            );
        };
        shot(w, "bar");
        let ctrl_p = w
            .window
            .key_pressed(crate::keyboard::Layout::French.holding(Modifiers::CTRL, "p"))
            .expect("Ctrl+P is read");
        w.update(ctrl_p);
        w.until("the toast while the reader makes it", |w| {
            w.toast().is_some()
        })
        .await;
        shot(w, "preparing");
        w.until("handed to the desktop", |_| !fake.printed().is_empty())
            .await;
        if scheme == Scheme::Light {
            std::fs::write(dir.join("s59-printed.pdf"), &fake.printed()[0].bytes).unwrap();
        }
    }
}

/// #203, beside the mockup's S48: Gérard's Gmail reply, its three quoted
/// mails folded to one line, then unfolded; the plain-text and Outlook
/// replies folded; both themes.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_quoted_history() {
    use iced::Size;
    use owl_window::reader::{Body, Msg, PageEvent};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = crate::reader::scene_quotes().await;
        s.w.update(Message::Scheme(scheme));
        s.w.update(Message::Reader(Msg::Scale(2.0)));
        s.w.update(Message::Resized(Size::new(1366.0, 768.0)));
        for (file, name) in [
            ("inbox-quote-01-gmail.eml", "gmail"),
            ("inbox-quote-04-text.eml", "text"),
            ("inbox-quote-02-outlook.eml", "outlook"),
            ("inbox-quote-01-gmail.eml", "gmail-unfolded"),
        ] {
            s.open(file).await;
            let message = s.mail(file);
            let laid = |w: &owl_window::Window| -> Option<(u64, owl_reader::LaidOut)> {
                let m = w
                    .reader()
                    .shown()?
                    .mails
                    .iter()
                    .find(|m| m.read.id == message)?;
                match &m.body {
                    Body::Read { doc: Some(doc), .. } => {
                        Some((doc.id, (**doc.laid.as_ref()?).clone()))
                    }
                    _ => None,
                }
            };
            if name == "gmail-unfolded" {
                let (doc, l) = laid(&s.w.window).expect("laid out");
                let r = l.fold.expect("a fold").rect;
                let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                let pointer =
                    |kind| Message::Reader(Msg::Page(doc, PageEvent::Pointer { x, y, kind }));
                s.w.update(pointer(owl_reader::PointerKind::Move));
                s.w.until("the line under the pointer", move |w| {
                    w.reader().hovered().is_some_and(|(d, _)| d == doc)
                })
                .await;
                s.w.update(pointer(owl_reader::PointerKind::Down {
                    clicks: 1,
                    extend: false,
                }));
                s.w.update(pointer(owl_reader::PointerKind::Up));
                s.w.until("unfolded", move |w| {
                    laid(w).is_some_and(|(_, l)| l.fold.is_some_and(|f| f.open))
                })
                .await;
            }
            let (doc, l) = laid(&s.w.window).expect("laid out");
            s.w.update(Message::Reader(Msg::Page(
                doc,
                PageEvent::Paint {
                    y: 0.0,
                    height: l.height,
                },
            )));
            s.w.until("its tiles", move |w| {
                w.reader().shown().is_some_and(|s| {
                    s.mails.iter().all(|m| match &m.body {
                        Body::Read { doc: Some(d), .. } if d.id == doc => {
                            d.tiles.len() as f32 >= (l.height / 512.0).ceil()
                        }
                        _ => true,
                    })
                })
            })
            .await;
            shoot(
                &dir,
                &format!("s48-history-{name}-{}", scheme_name(scheme)),
                (1366.0, 768.0),
                s.w.window.look(),
                s.w.window.view(),
            );
        }
    }
}

/// #173 and #174, beside the mockup's scenario 35: the reader in 1,920
/// and 1,366 px windows on its three conversations, the newsletter made
/// for 600 px, Gérard's plain mail, the registration designed on its
/// card and Camille's text mail (its earlier mails open, the window tall
/// enough to show them whole); both themes, both languages.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_wide_reader() {
    use iced::Size;
    use owl_store::Audience;
    use owl_types::LocalId;
    use owl_window::list::{self, Spot};
    use owl_window::reader::{Body, Msg, PageEvent};

    use crate::common::world_boot;
    use crate::driven::Driven;
    use crate::reader::{mail_of, reader_desktop, settled};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            let world = bench.seed_world("travail", "alex.martin@ondine.example");
            let mut mails: Vec<(String, LocalId)> = owl_bench::fixture_messages("world/travail")
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .zip(world)
                .collect();
            mails.extend(bench.seed_reader("travail", "alex.martin@ondine.example", &[]));
            let (desktop, _started, _web) = reader_desktop(&bench);
            let boot = world_boot(&bench, "travail", lang, desktop);
            let mut w = Driven::boot(&bench, None, boot);
            w.update(Message::Scheme(scheme));
            w.update(Message::Reader(Msg::Scale(2.0)));
            w.update(Message::Link(LinkEvent::Event(Box::new(accounts(
                "#8FB3FF",
            )))));
            w.update(Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                account: id("travail"),
                sync: Box::new(up_to_date()),
            }))));
            w.until("Travail's inbox and a reader", |w| {
                !w.list().listing().entries.is_empty() && w.reader().pid().is_some()
            })
            .await;
            let look = w.window.look();
            let mail = |name: &str| {
                mails
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, id)| *id)
                    .unwrap()
            };
            // Every open mail of the conversation shown, drawn at `width`.
            fn drawn(w: &Window, width: f32) -> bool {
                w.reader().shown().is_some_and(|s| {
                    s.read.is_some()
                        && s.mails.iter().filter(|m| m.open).all(|m| {
                            settled(&m.body)
                                && match &m.body {
                                    Body::Read { doc: Some(doc), .. } => {
                                        doc.width == width && !doc.tiles.is_empty()
                                    }
                                    _ => true,
                                }
                        })
                })
            }
            for (width, height) in [(1920.0, 1080.0), (1366.0, 768.0)] {
                w.update(Message::Resized(Size::new(width, height)));
                let body = owl_window::reader::body_width(
                    width - owl_window::sidebar::WIDTH - list::WIDTH - list::LINE,
                );
                for (name, message, earlier, tall) in [
                    ("newsletter", mail("inbox-06-lettre.eml"), None, height),
                    ("plain", mail("inbox-01-lenoir.eml"), None, height),
                    (
                        "designed-and-text",
                        mail("inbox-27-roussel.eml"),
                        Some(mail("inbox-26-evenements.eml")),
                        1700.0,
                    ),
                ] {
                    let store = w.window.store(&id("travail")).cloned().unwrap();
                    let conversation = store
                        .read(move |r| r.briefs(&[message], &Audience::User).unwrap())
                        .await
                        .unwrap()[0]
                        .conversation;
                    w.update(Message::List(list::Message::Press(Spot::Conversation(
                        conversation,
                    ))));
                    w.until("the conversation read", move |w| {
                        mail_of(w, message).is_some_and(|m| settled(&m.body))
                    })
                    .await;
                    if let Some(earlier) = earlier
                        && mail_of(&w.window, earlier).is_some_and(|m| !m.open)
                    {
                        w.update(Message::Reader(Msg::Toggle(earlier)));
                    }
                    w.until("its mails drawn", move |w| drawn(w, body)).await;
                    // Every tile of every open mail, as scrolling would ask.
                    let pages: Vec<(u64, f32)> = w
                        .window
                        .reader()
                        .shown()
                        .into_iter()
                        .flat_map(|s| s.mails.iter())
                        .filter_map(|m| match &m.body {
                            Body::Read { doc: Some(doc), .. } => {
                                Some((doc.id, doc.laid.as_ref()?.height))
                            }
                            _ => None,
                        })
                        .collect();
                    for (doc, height) in &pages {
                        w.update(Message::Reader(Msg::Page(
                            *doc,
                            PageEvent::Paint {
                                y: 0.0,
                                height: *height,
                            },
                        )));
                    }
                    w.until("every tile", move |w| {
                        w.reader().shown().is_some_and(|s| {
                            s.mails.iter().all(|m| match &m.body {
                                Body::Read { doc: Some(doc), .. } => {
                                    doc.laid.as_ref().is_none_or(|l| {
                                        doc.tiles.len() as f32 >= (l.height / 512.0).ceil()
                                    })
                                }
                                _ => true,
                            })
                        })
                    })
                    .await;
                    shoot(
                        &dir,
                        &format!("wide-{name}-{}-{suffix}", width as u32),
                        (width, tall),
                        look,
                        w.window.view(),
                    );
                }
            }
        }
    }
}

/// Search (window-reading.md, section 7) on the world: S21's query in
/// Perso, its PDF's text found; S22's client in Travail by year; chips of
/// every kind; OR and groups, "ou" between their chips; all accounts,
/// each row naming its own; an error with its span and the operators'
/// list, a parenthesis left open; no result.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_search() {
    use owl_window::search::{Msg, Scope};

    let dir = shots();
    let bench = Bench::new();
    bench.seed_search_world();
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let look = window.look();
            let shot = async |window: &mut Window, name: &str, msgs: Vec<Msg>| {
                for msg in msgs {
                    let task = window.update(Message::Search(msg));
                    run(window, task).await;
                }
                shoot(
                    &dir,
                    &format!("search-{name}-{suffix}"),
                    size,
                    look,
                    window.view(),
                );
            };
            let query = |text: &str| vec![Msg::Input(text.to_owned()), Msg::Run];

            shot(
                &mut window,
                "typed",
                vec![Msg::Input("vauquois has:attach".to_owned())],
            )
            .await;
            shot(&mut window, "client-by-year", query("vauquois")).await;
            shot(
                &mut window,
                "chips",
                query("vauquois has:attachment -from:ritter after:mars 2016 before:2018 \"application des stocks\" appli*"),
            )
            .await;
            shot(&mut window, "found-in-pdf", query("inventaire")).await;
            shot(&mut window, "all-accounts", {
                let mut msgs = query("devis");
                msgs.push(Msg::Scope(Scope::All));
                msgs
            })
            .await;
            shot(
                &mut window,
                "error-date",
                query("facture before:31/02/2024"),
            )
            .await;
            shot(
                &mut window,
                "or-groups",
                query("vauquois (devis OR facture) -{ritter lenoir}"),
            )
            .await;
            shot(&mut window, "error-parenthesis", query("devis (facture")).await;
            shot(&mut window, "nothing", query("zeppelin")).await;

            // S21 in Perso: the 2023 report found in its PDF's text.
            let task = window.update(Message::Search(Msg::Clear));
            run(&mut window, task).await;
            let task = window.update(Message::Sidebar(owl_window::sidebar::Message::Room(id(
                "perso",
            ))));
            run(&mut window, task).await;
            let look = window.look();
            for msg in query("énergétique has:attachment before:2024") {
                let task = window.update(Message::Search(msg));
                run(&mut window, task).await;
            }
            shoot(
                &dir,
                &format!("search-perso-energie-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}

/// A search's result found in its PDF's text, open in the reader: the
/// excerpt around the word, asked of the background process; and Perso's
/// quote opened from "Tous les comptes" while Travail is shown.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_search_in_the_reader() {
    use owl_window::reader::Body;
    use owl_window::search::{Msg, Scope};

    use crate::common::world_boot;
    use crate::driven::Driven;
    use crate::reader::{mail_of, reader_desktop, settled};

    let dir = shots();
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut bench = Bench::new();
            bench.seed_search_world();
            let _daemon = bench.start_daemon().await;
            let (desktop, _, _) = reader_desktop(&bench);
            let boot = world_boot(&bench, "travail", lang, desktop);
            let socket = bench.paths.socket();
            let mut w = Driven::boot(&bench, Some(&socket), boot);
            w.update(Message::Scheme(scheme));
            w.update(Message::Reader(owl_window::reader::Msg::Scale(2.0)));
            w.until("Travail's store and a reader", |w| {
                w.store(&id("travail")).is_some() && w.reader().pid().is_some()
            })
            .await;
            // The PDFs' text, read again by the background process.
            let query = owl_query::parse(
                "inventaire",
                owl_query::Clock::new(owl_query::Day::new(2026, 11, 26).unwrap()),
            )
            .unwrap();
            loop {
                let store =
                    owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
                if !store.searched(&query, None).unwrap().entries.is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            let look = w.window.look();
            let drawn = |w: &Window| {
                let Some(shown) = w.reader().shown() else {
                    return false;
                };
                mail_of(w, shown.chosen).is_some_and(|m| {
                    settled(&m.body)
                        && match &m.body {
                            Body::Read { doc: Some(doc), .. } => !doc.tiles.is_empty(),
                            _ => true,
                        }
                })
            };
            let first = |w: &Window| {
                let s = w.search().shown()?;
                s.done().then(|| s.hits().first().map(|h| h.id())).flatten()
            };

            for msg in [Msg::Input("inventaire".to_owned()), Msg::Run] {
                w.update(Message::Search(msg));
            }
            w.until("the quote found", |w| {
                w.search()
                    .shown()
                    .and_then(|s| s.hits().first().and_then(|h| s.found(h)))
                    .is_some()
            })
            .await;
            let hit = first(&w.window).unwrap();
            w.update(Message::Search(Msg::Press(hit)));
            w.until("the quote and its excerpt", |w| {
                drawn(w) && w.reader().excerpt().is_some_and(|e| e.pieces.is_some())
            })
            .await;
            shoot(
                &dir,
                &format!("search-reader-excerpt-{suffix}"),
                size,
                look,
                w.window.view(),
            );

            for msg in [
                Msg::Clear,
                Msg::Input("gouttière".to_owned()),
                Msg::Run,
                Msg::Scope(Scope::All),
            ] {
                w.update(Message::Search(msg));
            }
            w.until("Perso's quote found", |w| first(w).is_some()).await;
            let hit = first(&w.window).unwrap();
            w.update(Message::Search(Msg::Press(hit)));
            w.until("Perso's quote drawn", |w| drawn(w)).await;
            shoot(
                &dir,
                &format!("search-reader-other-account-{suffix}"),
                size,
                look,
                w.window.view(),
            );
        }
    }
}

#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_keyboard_sheet() {
    let dir = shots();
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let task = window.update(Message::Sheet(owl_window::sheets::Msg::OpenKeys));
            run(&mut window, task).await;
            let look = window.look();
            shoot(
                &dir,
                &format!("keys-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );
        }
    }
}

/// Triage (triage.md, sections 4, 5 and 6), beside the mockup's "Au
/// Sprint 6" view: three rows checked with the batch bar; a row's box and
/// actions on hover; a toast; a gesture waiting offline, its clock and
/// the banner's count; a refused one, its chip and the reader's line.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_triage() {
    use std::time::Instant;

    use owl_link::GestureAnswer;
    use owl_store::{Outcome, Pace, Rights, TargetResult, Who};
    use owl_types::{AgentsDo, Gesture, GestureKind};
    use owl_window::list::{self, Spot};
    use owl_window::triage::Msg;

    let dir = shots();
    let size = (1280.0, 800.0);
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    static USER: owl_store::Audience = owl_store::Audience::User;
    let rights = Rights {
        account: "Travail",
        agents_on: false,
        agents_do: AgentsDo::Read,
        agents_read: &USER,
    };
    let conversations = |window: &Window| -> Vec<owl_types::ConversationId> {
        window
            .list()
            .listing()
            .entries
            .iter()
            .filter_map(|e| match e.kind {
                owl_store::EntryKind::Conversation { id, .. } => Some(id),
                owl_store::EntryKind::Fold(_) => None,
            })
            .collect()
    };
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let look = window.look();
            let rows = conversations(&window);

            // A row hovered: its box and its actions.
            shoot_at(
                &dir,
                &format!("triage-hover-{suffix}"),
                size,
                look,
                window.view(),
                Some(iced::Point::new(500.0, 262.0)),
            );

            // Three checked, the second open: the batch bar.
            for (n, conversation) in rows.iter().take(3).enumerate() {
                let task = window.update(Message::List(list::Message::Check {
                    conversation: *conversation,
                    range: false,
                }));
                run(&mut window, task).await;
                if n == 1 {
                    let task = window.update(Message::List(list::Message::Press(
                        Spot::Conversation(*conversation),
                    )));
                    run(&mut window, task).await;
                }
            }
            shoot(
                &dir,
                &format!("triage-checked-{suffix}"),
                size,
                look,
                window.view(),
            );

            // A toast, its countdown a third gone.
            let _ = window.update(Message::List(list::Message::Uncheck));
            let words = owl_window::triage::done(
                lang,
                owl_window::triage::Act::Archive,
                3,
                None,
                &owl_window::clock::Clock::mockup(),
            );
            let _ = window.update(Message::Triage(Msg::Answered {
                words,
                line: None,
                answers: vec![(
                    id("travail"),
                    Ok(GestureAnswer {
                        journal: 1,
                        state: None,
                        conversations: 3,
                        messages: 3,
                    }),
                )],
            }));
            let _ = window.update(Message::Triage(Msg::Tick(
                Instant::now() + std::time::Duration::from_millis(3300),
            )));
            shoot(
                &dir,
                &format!("triage-toast-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }

    // Offline: one gesture waits on Malik's row, the banner counts it, the
    // toast of a gesture offline says it leaves later; a refused one shows
    // its chip on Gérard's, and the reader its line.
    let rows = {
        let window = crate::common::travail_window(&bench, Lang::French, Scheme::Light).await;
        conversations(&window)
    };
    {
        let mut store = bench.writer("travail");
        let record = |store: &mut owl_store::Store, kind, conversation| {
            store
                .record(
                    &Who::user(),
                    &Gesture::on(kind, vec![conversation]),
                    &rights,
                    &mut Pace::new(),
                    Instant::now(),
                )
                .unwrap()
                .id
        };
        // In order: the refused one was sent first.
        let refused = record(&mut store, GestureKind::MarkUnread, rows[0]);
        let begun = store.begin(refused).unwrap().unwrap();
        let outcomes: Vec<Outcome> = begun
            .targets
            .iter()
            .map(|t| Outcome {
                message: t.message,
                result: TargetResult::Refused("[LIMIT] Too many commands".to_owned()),
                sent_to: None,
                modseq: None,
            })
            .collect();
        store.settle(refused, &outcomes).unwrap().unwrap();
        record(&mut store, GestureKind::MarkRead, rows[1]);
    }
    let mut offline = up_to_date();
    offline.state = owl_link::SyncState::Offline;
    offline.since = Some("2026-11-26T07:31:00Z".to_owned());
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let _ = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                account: id("travail"),
                sync: Box::new(offline.clone()),
            }))));
            let task = window.update(Message::List(list::Message::Press(Spot::Conversation(
                rows[0],
            ))));
            run(&mut window, task).await;
            let line = match lang {
                Lang::French => owl_words::toast::OFFLINE_GMAIL,
                Lang::English => owl_words::toast::OFFLINE_GMAIL,
            };
            let _ = window.update(Message::Triage(Msg::Answered {
                words: owl_window::triage::done(
                    lang,
                    owl_window::triage::Act::Read,
                    1,
                    None,
                    &owl_window::clock::Clock::mockup(),
                ),
                line: Some(line.get(lang).to_owned()),
                answers: vec![(
                    id("travail"),
                    Ok(GestureAnswer {
                        journal: 2,
                        state: None,
                        conversations: 1,
                        messages: 1,
                    }),
                )],
            }));
            let look = window.look();
            shoot(
                &dir,
                &format!("triage-waiting-refused-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}

/// Section 9's reason lines (ticket 6.12): an agent's mark with "Pas
/// important", a mark known by its label only, then "Pas important" done
/// with its toast, beside the mockup's scene 10.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_mark() {
    use std::time::Instant;

    use owl_link::GestureAnswer;
    use owl_types::{Gesture, GestureKind};
    use owl_window::list::{self, Spot};
    use owl_window::triage::{Act, Msg};

    let dir = shots();
    let size = (1280.0, 800.0);
    let bench = Bench::new();
    bench.configure_world();
    let ids = bench.seed_world("travail", "alex.martin@ondine.example");
    bench.mark_world(&ids);
    let find = |window: &Window, start: &str| {
        window
            .list()
            .listing()
            .entries
            .iter()
            .find_map(|e| match e.kind {
                owl_store::EntryKind::Conversation { id, .. } => window
                    .list()
                    .row_of(id)
                    .is_some_and(|r| r.subject.starts_with(start))
                    .then_some(id),
                owl_store::EntryKind::Fold(_) => None,
            })
            .unwrap()
    };
    const CI: &str = "[ondine/atelier-api] Run failed";
    let open = async |window: &mut Window, start: &str| {
        let conversation = find(window, start);
        let task = window.update(Message::List(list::Message::Press(Spot::Conversation(
            conversation,
        ))));
        run(window, task).await;
        conversation
    };
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let look = window.look();
            open(&mut window, CI).await;
            shoot(
                &dir,
                &format!("mark-agent-{suffix}"),
                size,
                look,
                window.view(),
            );
            open(&mut window, "Rappel : entretiens annuels").await;
            shoot(
                &dir,
                &format!("mark-label-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }

    // On Léo's school's server the mark is a keyword, said as one.
    bench.seed_plain_leo();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let boot = crate::common::world_boot(
                &bench,
                "leo",
                lang,
                owl_window::desktop::Desktop::none(),
            );
            let (mut window, _) = Window::new(boot);
            let _ = window.update(Message::Scheme(scheme));
            let opened = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
                "#8FB3FF",
            )))));
            run(&mut window, opened).await;
            let look = window.look();
            open(&mut window, "Ton code de vérification").await;
            shoot(
                &dir,
                &format!("mark-keyword-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }

    // "Pas important" on the CI run, open, done on the server: the line
    // goes, the toast says it, a third of its time gone. A world of its
    // own each time, marked again.
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            let ids = bench.seed_world("travail", "alex.martin@ondine.example");
            bench.mark_world(&ids);
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let look = window.look();
            let ci = open(&mut window, CI).await;
            let subject = window.list().row_of(ci).unwrap().subject.clone();
            bench.done(
                &owl_store::Who::user(),
                &Gesture::on(GestureKind::UnmarkImportant, vec![ci])
                    .with_label(owl_types::IMPORTANT_LABELS[0]),
            );
            let task = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Changed {
                account: id("travail"),
                seq: 1,
                kinds: owl_link::Kinds::all(),
            }))));
            run(&mut window, task).await;
            let _ = window.update(Message::Triage(Msg::Answered {
                words: owl_window::triage::done(
                    lang,
                    Act::Unimportant,
                    1,
                    Some(&subject),
                    &owl_window::clock::Clock::mockup(),
                ),
                line: None,
                answers: vec![(
                    id("travail"),
                    Ok(GestureAnswer {
                        journal: 2,
                        state: None,
                        conversations: 1,
                        messages: 1,
                    }),
                )],
            }));
            let _ = window.update(Message::Triage(Msg::Tick(
                Instant::now() + std::time::Duration::from_millis(3300),
            )));
            shoot(
                &dir,
                &format!("mark-undone-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}

#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_later_the_trash_and_the_folds() {
    use chrono::{FixedOffset, TimeZone};
    use owl_window::later::{self, From};
    use owl_window::list::{self, Place, Spot};
    use owl_window::triage::{Key, Msg};

    let dir = shots();
    let size = (1280.0, 800.0);
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    let at = |m: u32, d: u32, h: u32| {
        FixedOffset::east_opt(3600)
            .unwrap()
            .with_ymd_and_hms(2026, m, d, h, 0, 0)
            .unwrap()
            .timestamp()
    };
    let (rows, rh, fold_mails) = {
        let window = crate::common::travail_window(&bench, Lang::French, Scheme::Light).await;
        let rows: Vec<owl_types::ConversationId> = window
            .list()
            .listing()
            .entries
            .iter()
            .filter_map(|e| match e.kind {
                owl_store::EntryKind::Conversation { id, .. } => Some(id),
                owl_store::EntryKind::Fold(_) => None,
            })
            .collect();
        let rh = *rows
            .iter()
            .find(|c| {
                window
                    .list()
                    .row_of(**c)
                    .is_some_and(|r| r.who.starts_with("RH"))
            })
            .unwrap();
        let fold = window.list().listing().folds[0].clone();
        let mails: Vec<owl_types::LocalId> = fold.mails.iter().map(|m| m.message).collect();
        (rows, rh, mails)
    };
    // Set aside: Kanbo's summary until tomorrow, Nimbus's invoice until
    // Monday, the newsletter until next week's Thursday.
    let aside = [rows[6], rows[5], rows[4]];
    for (conversation, due, label) in [
        (aside[0], at(11, 27, 9), "Plus tard/2026-11-27"),
        (aside[1], at(11, 30, 9), "Plus tard/2026-11-30"),
        (aside[2], at(12, 3, 9), "Plus tard/2026-12-03"),
    ] {
        bench.set_aside("travail", conversation, due, label);
    }
    // Back: Malik's at 9:00 as planned (the mockup's now is 8:52: an
    // hour before), Hélène's late from yesterday, Inès's put back on the
    // phone.
    bench.mark_back(
        "travail",
        rows[1],
        at(11, 26, 8),
        Some(at(11, 26, 8)),
        false,
        false,
    );
    bench.mark_back(
        "travail",
        rows[2],
        at(11, 26, 8),
        Some(at(11, 25, 9)),
        true,
        false,
    );
    bench.mark_back("travail", rows[3], at(11, 26, 7), None, false, true);
    // The agent's labels on the first fold's mails.
    bench.agent_label("travail", "secretaire", &fold_mails[..3], "revue demandée");
    bench.agent_label("travail", "secretaire", &fold_mails[3..4], "CI rouge");

    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let mut window = crate::common::travail_window(&bench, lang, scheme).await;
            let look = window.look();
            let send = |window: &mut Window, message| {
                let _ = window.update(message);
            };

            // The inbox: the folds' lines and buttons, the returns' chips.
            shoot(
                &dir,
                &format!("later-inbox-{suffix}"),
                size,
                look,
                window.view(),
            );

            // The picker, from RH's row.
            send(
                &mut window,
                Message::Triage(Msg::Later(later::Msg::Open(From::Row(rh)))),
            );
            shoot(
                &dir,
                &format!("later-picker-row-{suffix}"),
                size,
                look,
                window.view(),
            );

            // Its chooser (`4`), the mockup's scenario 12 from Sprint 7:
            // today 14:00, tomorrow 18:00, 8:00 already gone.
            for (name, days, hour) in [
                ("today-14", 0, "14"),
                ("tomorrow-18", 1, "18"),
                ("gone-8", 0, "8"),
            ] {
                send(&mut window, Message::Triage(Msg::Later(later::Msg::Key(3))));
                for _ in 0..days {
                    send(
                        &mut window,
                        Message::Triage(Msg::Later(later::Msg::Move(later::Move::Days(1)))),
                    );
                }
                send(
                    &mut window,
                    Message::Triage(Msg::Later(later::Msg::Hour(hour.to_owned()))),
                );
                shoot(
                    &dir,
                    &format!("later-chooser-{name}-{suffix}"),
                    size,
                    look,
                    window.view(),
                );
                send(&mut window, Message::Triage(Msg::Later(later::Msg::Close)));
                send(
                    &mut window,
                    Message::Triage(Msg::Later(later::Msg::Open(From::Row(rh)))),
                );
            }
            send(&mut window, Message::Triage(Msg::Later(later::Msg::Close)));

            // Three checked: the batch bar, its picker.
            for conversation in &rows[..3] {
                send(
                    &mut window,
                    Message::List(list::Message::Check {
                        conversation: *conversation,
                        range: false,
                    }),
                );
            }
            send(&mut window, Message::Triage(Msg::Key(Key::Later)));
            shoot(
                &dir,
                &format!("later-picker-batch-{suffix}"),
                size,
                look,
                window.view(),
            );
            send(&mut window, Message::Triage(Msg::Later(later::Msg::Close)));

            // The Trash's sheet for them.
            send(&mut window, Message::Triage(Msg::Key(Key::Trash)));
            shoot(
                &dir,
                &format!("trash-sheet-{suffix}"),
                size,
                look,
                window.view(),
            );
            send(&mut window, Message::Triage(Msg::TrashCancel));
            send(&mut window, Message::List(list::Message::Uncheck));

            // A conversation open, `b`, then its chooser under the reader's
            // "Plus tard".
            let task = window.update(Message::List(list::Message::Press(Spot::Conversation(
                rows[1],
            ))));
            run(&mut window, task).await;
            send(&mut window, Message::Triage(Msg::Key(Key::Later)));
            shoot(
                &dir,
                &format!("later-picker-reader-{suffix}"),
                size,
                look,
                window.view(),
            );
            send(
                &mut window,
                Message::Triage(Msg::Later(later::Msg::Chooser)),
            );
            shoot(
                &dir,
                &format!("later-chooser-reader-{suffix}"),
                size,
                look,
                window.view(),
            );
            send(&mut window, Message::Triage(Msg::Later(later::Msg::Close)));

            // The Plus tard place, its first open.
            let task = window.update(Message::Show(Place::Later));
            run(&mut window, task).await;
            let task = window.update(Message::List(list::Message::Press(Spot::Conversation(
                aside[0],
            ))));
            run(&mut window, task).await;
            shoot(
                &dir,
                &format!("later-place-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}

/// The composer (writing.md, section 2), beside the mockup's "Au Sprint
/// 7": a new message (its scenario 34), a reply to all with a PDF under
/// its conversation, its quote unfolded (scenario 19, taller to reach
/// it), and an incomplete address with Envoyer saying why on hover.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_composer() {
    use std::time::Duration;

    use owl_link::{DraftFieldsLine, Person};
    use owl_types::DraftMode;
    use owl_window::composer::{Msg, Open};
    use owl_window::list::{self, Spot};

    use crate::common::{linked_in, new_draft};
    use crate::composer::{Pump, conversation_of, mail, person, reply_all};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            let ids = bench.seed_world("travail", "alex.martin@ondine.example");
            let names: Vec<(String, owl_types::LocalId)> =
                owl_bench::fixture_messages("world/travail")
                    .iter()
                    .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                    .zip(ids)
                    .collect();
            let (mut window, fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);

            // A new message, as scenario 34 leaves it.
            fake.open_as(owl_link::DraftAnswer {
                fields: DraftFieldsLine {
                    to: vec![person("Claire Dumas", "claire.dumas@ondine.example")],
                    subject: say(lang, "Salle pour jeudi", "Room for Thursday"),
                    text: say(lang, "Bonjour", "Hello"),
                    ..DraftFieldsLine::default()
                },
                ..new_draft(DraftMode::New)
            });
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("composer-new-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );

            // An address left incomplete: Envoyer waits and says why.
            fake.open_as(owl_link::DraftAnswer {
                fields: DraftFieldsLine {
                    to: vec![
                        person("Claire Dumas", "claire.dumas@ondine.example"),
                        Person {
                            name: None,
                            address: "gerard@verrieres".to_owned(),
                        },
                    ],
                    subject: say(lang, "Salle pour jeudi", "Room for Thursday"),
                    text: say(lang, "Bonjour", "Hello"),
                    ..DraftFieldsLine::default()
                },
                ..new_draft(DraftMode::New)
            });
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            let send = {
                let mut ui = crate::common::simulator(&window, (1280.0, 800.0));
                ui.find(owl_words::composer::SEND.get(lang))
                    .unwrap()
                    .visible_bounds()
                    .unwrap()
                    .center()
            };
            shoot_at(
                &dir,
                &format!("composer-incomplete-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
                Some(send),
            );

            // Gérard's mail answered to all, with the PDF, under its
            // conversation; the quote unfolded.
            let lenoir = mail(&names, "inbox-01-");
            let conversation = conversation_of(&window, lenoir).await;
            pump.send(
                &mut window,
                Message::List(list::Message::Press(Spot::Conversation(conversation))),
            );
            pump.settle(&mut window, quiet).await;
            let mut answer = reply_all(conversation, lenoir);
            answer.fields.text = say(
                lang,
                "Bonjour Gérard,\n\nVoici la version 3 du devis : la maintenance commence à la mise en ligne, et le planning part d'une validation des maquettes au 15 décembre.\n\nBien à vous,\nAlex",
                "Hello Gérard,\n\nHere is version 3 of the quote: maintenance starts at launch, and the schedule starts from the mockups approved on 15 December.\n\nBest regards,\nAlex",
            );
            fake.open_as(answer);
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::reply_all(
                    id("travail"),
                    conversation,
                    Some(lenoir),
                ))),
            );
            pump.settle(&mut window, quiet).await;
            pump.send(&mut window, Message::Composer(Msg::Quote));
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("composer-reply-all-{suffix}"),
                (1280.0, 1500.0),
                look,
                window.view(),
            );
        }
    }
}

/// The composer's deferred parts (writing.md, sections 3 and 5), beside
/// the mockup's "Au Sprint 7" (its `.c-left` line; the question is not
/// drawn there): a reply to all saying why it goes where it goes (an
/// address of the other account left out, a Reply-To), one where the user
/// was in blind copy, and the attachment check's question over the foot.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_composer_s_checks() {
    use std::time::Duration;

    use owl_link::DraftFieldsLine;
    use owl_types::{DraftMode, ReplyWhy};
    use owl_window::composer::{Msg, Open};
    use owl_window::list::{self, Spot};

    use crate::common::{linked_in, new_draft};
    use crate::composer::{Pump, conversation_of, mail, person, reply_all};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            let ids = bench.seed_world("travail", "alex.martin@ondine.example");
            let names: Vec<(String, owl_types::LocalId)> =
                owl_bench::fixture_messages("world/travail")
                    .iter()
                    .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                    .zip(ids)
                    .collect();
            let (mut window, fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);
            let lenoir = mail(&names, "inbox-01-");
            let conversation = conversation_of(&window, lenoir).await;
            pump.send(
                &mut window,
                Message::List(list::Message::Press(Spot::Conversation(conversation))),
            );
            pump.settle(&mut window, quiet).await;

            for (name, why) in [
                (
                    "why",
                    vec![
                        ReplyWhy::ReplyTo {
                            name: "Gérard Lenoir".to_owned(),
                        },
                        ReplyWhy::Removed {
                            address: "alex.martin@perso.example".to_owned(),
                        },
                    ],
                ),
                (
                    "bcc",
                    vec![ReplyWhy::Bcc {
                        to: "Gérard Lenoir".to_owned(),
                    }],
                ),
            ] {
                let mut answer = reply_all(conversation, lenoir);
                if name == "bcc" {
                    answer.fields.cc.clear();
                }
                answer.why = why;
                fake.open_as(answer);
                pump.send(
                    &mut window,
                    Message::Composer(Msg::Open(Open::reply_all(
                        id("travail"),
                        conversation,
                        Some(lenoir),
                    ))),
                );
                pump.settle(&mut window, quiet).await;
                shoot(
                    &dir,
                    &format!("composer-{name}-{suffix}"),
                    (1280.0, 800.0),
                    look,
                    window.view(),
                );
            }

            // A new message that speaks of a file and has none: Envoyer
            // asks.
            fake.open_as(owl_link::DraftAnswer {
                fields: DraftFieldsLine {
                    to: vec![person("Claire Dumas", "claire.dumas@ondine.example")],
                    subject: say(lang, "Rapport hebdo", "Weekly report"),
                    text: say(
                        lang,
                        "Bonjour Claire,\n\nLe rapport de la semaine est en PJ.\n\nAlex",
                        "Hello Claire,\n\nThe week's report is attached.\n\nAlex",
                    ),
                    ..DraftFieldsLine::default()
                },
                ..new_draft(DraftMode::New)
            });
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            pump.send(&mut window, Message::Composer(Msg::Send));
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("composer-ask-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );
        }
    }
}

/// Writing's places (writing.md, sections 6 and 8), beside the mockup's
/// "Au Sprint 7" (scenarios 17, 19, 20 and 34): Brouillons with a new
/// message and a reply; the reader's Répondre, À tous, Transférer and
/// "Répondre à Gérard…" over a conversation holding a draft; the reply
/// sent: its bar held with its countdown, waiting offline (with "Ta
/// réponse", Boîte d'envoi and the banner's count), refused, sent.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_places_of_writing() {
    use std::time::{Duration, Instant};

    use owl_link::OutboxEvent;
    use owl_store::{NewSend, Reader as StoreReader};
    use owl_types::{OutboxState, SentCopy};
    use owl_window::list::{self, Place, Spot};

    use crate::composer::Pump;
    use crate::writing::{tick, with_drafts};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            let (mut window, _fake, _link, _new, reply, conversation) =
                with_drafts(&bench, lang, scheme).await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);
            pump.settle(&mut window, quiet).await;
            let shot = |window: &Window, name: &str| {
                shoot(
                    &dir,
                    &format!("writing-{name}-{suffix}"),
                    (1280.0, 800.0),
                    look,
                    window.view(),
                );
            };

            pump.send(&mut window, Message::Show(Place::Drafts));
            pump.settle(&mut window, quiet).await;
            shot(&window, "drafts");

            pump.send(&mut window, Message::Show(Place::Inbox));
            pump.settle(&mut window, quiet).await;
            pump.send(
                &mut window,
                Message::List(list::Message::Press(Spot::Conversation(conversation))),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "reader");

            // The reply sent: the store holds its entry, the window reads it.
            let entry = {
                let reader =
                    StoreReader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
                let fields = reader.draft(reply).unwrap().unwrap().fields;
                drop(reader);
                let recipients = vec!["gerard.lenoir@verrieres-lenoir.example".to_owned()];
                let mut store = bench.writer("travail");
                let (entry, _) = store
                    .enqueue(
                        reply,
                        &NewSend {
                            fields: &fields,
                            message_id: "reply-1@ondine.example",
                            bytes: b"the bytes",
                            with_bcc: None,
                            from: "alex.martin@ondine.example",
                            recipients: &recipients,
                            sent_copy: SentCopy::ServerSaves,
                        },
                    )
                    .unwrap();
                entry.0
            };
            // The background process tells the change: the row's chip goes.
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Changed {
                    account: id("travail"),
                    seq: 1,
                    kinds: owl_link::Kinds::all(),
                }))),
            );
            pump.settle(&mut window, quiet).await;
            let moved = |state: OutboxState, words: Option<&str>| {
                Message::Link(LinkEvent::Event(Box::new(Event::Outbox(Box::new(
                    OutboxEvent {
                        account: id("travail"),
                        entry,
                        draft: reply.0,
                        state,
                        hold_ms: (state == OutboxState::Held).then_some(10_000),
                        words: words.map(str::to_owned),
                        sent_copy: None,
                        from: None,
                        copy_from: None,
                    },
                )))))
            };
            let base = Instant::now();
            pump.send(&mut window, moved(OutboxState::Held, None));
            pump.settle(&mut window, quiet).await;
            pump.send(&mut window, tick(base + Duration::from_millis(3500)));
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-held");

            let mut offline = up_to_date();
            offline.state = owl_link::SyncState::Offline;
            offline.since = Some("2026-11-26T07:31:00Z".to_owned());
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                    account: id("travail"),
                    sync: Box::new(offline),
                }))),
            );
            pump.send(&mut window, moved(OutboxState::Queued, None));
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-waiting");
            pump.send(&mut window, Message::Show(Place::Outbox));
            pump.settle(&mut window, quiet).await;
            shot(&window, "outbox");

            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                    account: id("travail"),
                    sync: Box::new(up_to_date()),
                }))),
            );
            pump.send(&mut window, Message::Show(Place::Inbox));
            pump.settle(&mut window, quiet).await;
            pump.send(
                &mut window,
                Message::List(list::Message::Press(Spot::Conversation(conversation))),
            );
            pump.send(
                &mut window,
                moved(
                    OutboxState::Rejected,
                    Some("552 5.7.0 This message was blocked because its content presents a potential security issue."),
                ),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-failed");

            pump.send(&mut window, moved(OutboxState::NotFound, None));
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-not-found");

            pump.send(&mut window, moved(OutboxState::Sent, None));
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-sent");
        }
    }
}

/// Agents' drafts and the recipients' suggestions (writing.md, sections
/// 2, 7, 8 and 10; the mockup's "Au Sprint 7"): an agent's draft toasted
/// over its row's chip, in Brouillons, opened with its first line, then
/// changed by the user; a new message's À offering the people written to.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn agents_drafts_and_suggestions() {
    use std::time::Duration;

    use owl_window::composer::{Line, Msg, Open};
    use owl_window::list::Place;

    use crate::composer::Pump;
    use crate::writing::with_agent_draft;

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            let (mut window, fake, _link, draft, conversation, told) =
                with_agent_draft(&bench, lang, scheme).await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);
            pump.settle(&mut window, quiet).await;
            let shot = |window: &Window, name: &str| {
                shoot(
                    &dir,
                    &format!("agents-{name}-{suffix}"),
                    (1280.0, 800.0),
                    look,
                    window.view(),
                );
            };
            pump.send(&mut window, told);
            pump.settle(&mut window, quiet).await;
            shot(&window, "toast");

            pump.send(&mut window, Message::Show(Place::Drafts));
            pump.settle(&mut window, quiet).await;
            shot(&window, "drafts");

            pump.send(
                &mut window,
                Message::Sending(owl_window::sending::Msg::OpenDraft {
                    account: id("travail"),
                    draft,
                    conversation: Some(conversation),
                }),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "composer");
            pump.send(
                &mut window,
                Message::Composer(Msg::Subject(
                    "Re: Devis pour la refonte du portail client (v3)".to_owned(),
                )),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "composer-edited");
            pump.send(&mut window, Message::Composer(Msg::Close));
            pump.settle(&mut window, quiet).await;

            // A draft of its own (the fake's first id is the agent's).
            let mut new = crate::common::new_draft(owl_types::DraftMode::New);
            new.draft = 999;
            fake.open_as(new);
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            // Typed a letter at a time, as a hand does (two at once are a
            // paste).
            for typed in ["l", "le"] {
                pump.send(
                    &mut window,
                    Message::Composer(Msg::Typed(Line::To, typed.to_owned())),
                );
            }
            pump.settle(&mut window, quiet).await;
            shot(&window, "suggestions");
        }
    }
}

/// What a notification's click opens (daily-use.md, sections 4.6 and 5.3;
/// the mockup's "Au Sprint 8", S4 and S20): a sign-in that expired, its
/// reconnecting sheet over Perso while the window showed Travail; a send
/// refused, Boîte d'envoi on its entry.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn what_a_notification_opens() {
    use std::time::Duration;

    use owl_link::{OutboxEvent, ShowPlace, ShowSheet, SyncState};
    use owl_store::{NewSend, Reader as StoreReader};
    use owl_types::{OutboxId, OutboxState, Reason, SentCopy};
    use owl_window::desktop::Desktop;

    use crate::common::world_window;
    use crate::composer::Pump;
    use crate::sidebar::sync;
    use crate::writing::with_drafts;

    let dir = shots();
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());

            // S4: Perso refused, the window on Travail; "Se reconnecter".
            let bench = Bench::new();
            bench.configure_world();
            bench.seed_world("travail", "alex.martin@ondine.example");
            bench.seed_world("perso", "alex.martin@example.com");
            let mut window = world_window(&bench, lang, scheme, Desktop::none()).await;
            say_state(
                &mut window,
                "perso",
                sync(SyncState::NeedsSignIn, Some(Reason::GoaAttention)),
            );
            let task = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Show {
                account: Some(id("perso")),
                conversation: None,
                message: None,
                activation_token: None,
                sheet: Some(ShowSheet::Reconnect),
                place: None,
                outbox: None,
                mailto: None,
            }))));
            run(&mut window, task).await;
            shoot(
                &dir,
                &format!("notified-reconnect-{suffix}"),
                size,
                window.look(),
                window.view(),
            );

            // S20: a reply refused while the window was closed; its click.
            let bench = Bench::new();
            let (mut window, _fake, _link, _new, reply, _) =
                with_drafts(&bench, lang, scheme).await;
            let mut pump = Pump::new();
            let quiet = Duration::from_millis(300);
            let entry = {
                let reader =
                    StoreReader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
                let fields = reader.draft(reply).unwrap().unwrap().fields;
                drop(reader);
                let recipients = vec!["gerard.lenoir@verrieres-lenoir.example".to_owned()];
                let mut store = bench.writer("travail");
                let (entry, _) = store
                    .enqueue(
                        reply,
                        &NewSend {
                            fields: &fields,
                            message_id: "reply-1@ondine.example",
                            bytes: b"the bytes",
                            with_bcc: None,
                            from: "alex.martin@ondine.example",
                            recipients: &recipients,
                            sent_copy: SentCopy::ServerSaves,
                        },
                    )
                    .unwrap();
                entry.0
            };
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Changed {
                    account: id("travail"),
                    seq: 1,
                    kinds: owl_link::Kinds::all(),
                }))),
            );
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Outbox(Box::new(
                    OutboxEvent {
                        account: id("travail"),
                        entry,
                        draft: reply.0,
                        state: OutboxState::Rejected,
                        hold_ms: None,
                        sent_copy: None,
                        from: None,
                        copy_from: None,
                        words: Some(
                            "550 5.1.1 The email account that you tried to reach does not exist."
                                .to_owned(),
                        ),
                    },
                ))))),
            );
            pump.settle(&mut window, quiet).await;
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Show {
                    account: Some(id("travail")),
                    conversation: None,
                    message: None,
                    activation_token: None,
                    sheet: None,
                    place: Some(ShowPlace::Outbox),
                    outbox: Some(OutboxId(entry)),
                    mailto: None,
                }))),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("notified-outbox-{suffix}"),
                size,
                window.look(),
                window.view(),
            );
        }
    }
}

/// `mailto:` links (daily-use.md, section 6; the mockup's "Au Sprint 8",
/// S34): the club's link in Perso's mail, its composer saying the Bcc it
/// asked was not taken; a link from the desktop, De a choice, its menu
/// open.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_mailto_links() {
    use std::time::Duration;

    use owl_window::composer::{Msg, Open};

    use crate::common::linked_in;
    use crate::composer::Pump;

    const CLUB: &str = "mailto:secretariat@cvlac.example?subject=Pouvoir%20AG%2012%20d%C3%A9cembre\
                        &body=Je%20donne%20pouvoir%20%C3%A0%20&bcc=bureau@cvlac.example";
    const REGATE: &str = "mailto:inscriptions@regates-du-lac.example\
                          ?subject=Inscription%20r%C3%A9gate%20du%2013%20d%C3%A9cembre";
    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            bench.seed_world("travail", "alex.martin@ondine.example");
            bench.seed_world("perso", "alex.martin@example.com");
            let (mut window, _fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date()), (id("perso"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let mut pump = Pump::new();
            let quiet = Duration::from_millis(300);

            // From the club's mail, in Perso.
            pump.send(&mut window, Message::Nth(1));
            pump.settle(&mut window, quiet).await;
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::mailto(id("perso"), CLUB.to_owned(), false))),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("mailto-from-a-mail-{suffix}"),
                (1280.0, 800.0),
                window.look(),
                window.view(),
            );

            // From the desktop, the window on Travail: De to choose.
            pump.send(&mut window, Message::Composer(Msg::Close));
            pump.send(&mut window, Message::Nth(0));
            pump.settle(&mut window, quiet).await;
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Show {
                    account: None,
                    conversation: None,
                    message: None,
                    activation_token: None,
                    sheet: None,
                    place: None,
                    outbox: None,
                    mailto: Some(REGATE.to_owned()),
                }))),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("mailto-from-the-desktop-{suffix}"),
                (1280.0, 800.0),
                window.look(),
                window.view(),
            );
            pump.send(&mut window, Message::Composer(Msg::FromMenu));
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("mailto-de-to-choose-{suffix}"),
                (1280.0, 800.0),
                window.look(),
                window.view(),
            );
        }
    }
}

/// The name (opening.md, section 1; the mockup's "Au Sprint 9", S36's
/// "La tête de la fenêtre"): the pointer on the header's owl, Hocus Owl
/// under it.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_name() {
    let dir = shots();
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    let size = (1280.0, 800.0);
    // The owl's centre: the strip's 14 px of padding, half its 28, half
    // the strip's 46.
    let owl = iced::Point::new(28.0, 23.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let window = crate::common::travail_window(&bench, lang, scheme).await;
            shoot_at(
                &dir,
                &format!("name-header-{suffix}"),
                size,
                window.look(),
                window.view(),
                Some(owl),
            );
        }
    }
}

/// Tips (daily-use.md, section 9; the mockup's "Au Sprint 8", S27's
/// "Les infobulles"): the pointer over the reader's Transférer, a row's
/// Plus tard, "Ajouter un compte", the composer's Fermer (its key only),
/// a chip's ✕; and a button Tab brought the focus to, ringed.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn tips() {
    use std::time::Duration;

    use owl_link::DraftFieldsLine;
    use owl_types::DraftMode;
    use owl_window::composer::{Msg, Open};
    use owl_window::list::{self, Spot};

    use crate::common::{linked_in, new_draft};
    use crate::composer::{Pump, person};

    let dir = shots();
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            bench.seed_world("travail", "alex.martin@ondine.example");
            let (mut window, fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let mut pump = Pump::new();
            let quiet = Duration::from_millis(300);
            let look = window.look();
            let at = |window: &Window, words: &str| {
                let mut ui = crate::common::simulator(window, size);
                ui.find(words)
                    .unwrap_or_else(|e| panic!("no {words}: {e}"))
                    .visible_bounds()
                    .unwrap()
            };

            // "Ajouter un compte", by the sidebar's section.
            let accounts = at(&window, owl_words::sidebar::ACCOUNTS.get(lang));
            let plus = iced::Point::new(201.0, accounts.center_y());
            shoot_at(
                &dir,
                &format!("tips-add-account-{suffix}"),
                size,
                look,
                window.view(),
                Some(plus),
            );

            // A row's Plus tard, its actions shown on hover.
            let time = at(&window, "8:31");
            let later = iced::Point::new(time.x + time.width - 44.0, time.y + 15.0);
            shoot_at(
                &dir,
                &format!("tips-row-later-{suffix}"),
                size,
                look,
                window.view(),
                Some(later),
            );

            // The reader's Transférer, after À tous.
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
            pump.send(
                &mut window,
                Message::List(list::Message::Press(Spot::Conversation(first))),
            );
            pump.settle(&mut window, quiet).await;
            // Transférer, at the reader's foot: its key in its tip.
            let forward = at(&window, owl_words::reader::FORWARD.get(lang)).center();
            shoot_at(
                &dir,
                &format!("tips-forward-{suffix}"),
                size,
                look,
                window.view(),
                Some(forward),
            );

            // The composer: a chip's ✕, then Fermer, its key only.
            fake.open_as(owl_link::DraftAnswer {
                fields: DraftFieldsLine {
                    to: vec![person("Claire Dumas", "claire.dumas@ondine.example")],
                    subject: say(lang, "Salle pour jeudi", "Room for Thursday"),
                    ..DraftFieldsLine::default()
                },
                ..new_draft(DraftMode::New)
            });
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            let chip = at(&window, "Claire Dumas");
            let remove = iced::Point::new(chip.x + chip.width + 14.0, chip.center_y());
            shoot_at(
                &dir,
                &format!("tips-chip-remove-{suffix}"),
                size,
                look,
                window.view(),
                Some(remove),
            );
            let close = at(&window, owl_words::composer::CLOSE.get(lang)).center();
            shoot_at(
                &dir,
                &format!("tips-composer-close-{suffix}"),
                size,
                look,
                window.view(),
                Some(close),
            );

            // Tab past the text and Joindre: Supprimer ringed (section 10).
            for focused in [Some(owl_window::composer::text_id()), None] {
                pump.send(
                    &mut window,
                    Message::Composer(Msg::Tab {
                        back: false,
                        focused,
                    }),
                );
                pump.settle(&mut window, quiet).await;
            }
            shoot(
                &dir,
                &format!("tab-ringed-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}

mod opening {
    //! Sprint 9's "Un serveur de courrier" and a plain account's settings
    //! (opening.md section 3.3; the mockup's "Au Sprint 9", S37): the club's
    //! address at Fastmail, its servers found, then behind "Modifier"; an
    //! address at Microsoft refused; Gmail where GNOME's accounts are
    //! absent; the club's settings with its servers line and where its mail
    //! goes, "Modifier les serveurs" and a refusal there; a server that
    //! takes nothing, said by its banner. The daemon's answers are the
    //! test's own.

    use owl_config::{Colour, Presence, Provider, SignInMethod, SmtpTls};
    use owl_link::{
        AccountStatus, DesktopAccountsAnswer, Event, FoundBy, FoundServer, FoundSmtp, Problem,
        StatusAnswer,
    };
    use owl_window::link::LinkEvent;
    use owl_window::sheets::{Answer, Folders, Msg, Setting, add, settings};
    use owl_window::theme::Scheme;
    use owl_window::{Message, Window, sidebar};
    use owl_words::Lang;

    use super::sheets::{answer, send, sheet, window};
    use super::{scheme_name, shoot, shots};
    use crate::common::{accounts_with, id, up_to_date};

    const SIZE: (f32, f32) = (1280.0, 800.0);
    /// Tall enough for the whole settings sheet.
    const TALL: (f32, f32) = (1280.0, 1400.0);
    const CLUB: &str = "tresorier@club-voile-du-lac.example";

    fn found(imap: &str, smtp: &str, by: FoundBy) -> FoundServer {
        FoundServer {
            server: imap.to_owned(),
            found_by: by,
            answered: true,
            smtp: Some(FoundSmtp {
                server: smtp.to_owned(),
                tls: SmtpTls::Implicit,
                found_by: by,
                answered: true,
            }),
        }
    }

    /// "Un serveur de courrier" open, `address` typed, GNOME's accounts
    /// there or not.
    fn mail_server(lang: Lang, scheme: Scheme, gnome: bool, address: &str) -> Window {
        let mut w = window(lang, scheme, true);
        sheet(&mut w, Msg::OpenAdd);
        answer(
            &mut w,
            Answer::Desktop(Ok(DesktopAccountsAnswer {
                available: gnome,
                accounts: Vec::new(),
            })),
        );
        sheet(&mut w, Msg::Add(add::Msg::MailServer));
        sheet(&mut w, Msg::Add(add::Msg::Address(address.to_owned())));
        sheet(
            &mut w,
            Msg::Add(add::Msg::Password(owl_link::AppPassword::new(
                "abcdabcdabcdabcd",
            ))),
        );
        w
    }

    /// Léo's account told as the club's, at Fastmail, on its own domain.
    pub(super) fn club(window: &mut Window) {
        let accounts = accounts_with(|accounts| {
            let leo = accounts.iter_mut().find(|a| a.id == id("leo")).unwrap();
            leo.name = "Club".to_owned();
            let s = leo.settings.as_mut().unwrap();
            s.address = CLUB.to_owned();
            s.colour = Colour::try_from("#F5B44A".to_owned()).unwrap();
            s.presence = Presence::Window;
            s.provider = Provider::Imap;
            s.sign_in = SignInMethod::AppPassword;
            s.server = Some("imap.fastmail.com:993".to_owned());
            s.smtp = "smtp.fastmail.com:465".to_owned();
            s.smtp_tls = SmtpTls::Implicit;
        });
        send(window, Message::Link(LinkEvent::Event(Box::new(accounts))));
        send(
            window,
            Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                account: id("leo"),
                sync: Box::new(up_to_date()),
            }))),
        );
    }

    /// The club's settings open, its size and folders as the daemon and
    /// the store would say.
    fn settings_of_club(window: &mut Window) {
        sheet(window, Msg::OpenSettings(id("leo")));
        let status = StatusAnswer {
            accounts: vec![AccountStatus {
                id: id("leo"),
                name: "Club".to_owned(),
                state: "ready".to_owned(),
                words: None,
                messages: 2_310,
                size: 900_000_000,
                address: None,
                sync: None,
                wire: None,
                pruned: None,
            }],
            ..StatusAnswer::default()
        };
        answer(window, Answer::Status(Ok(status)));
        answer(
            window,
            Answer::Folders(
                id("leo"),
                Folders {
                    archive: Some("Archive".to_owned()),
                    sent: Some("Sent".to_owned()),
                    drafts: Some(Some("Drafts".to_owned())),
                },
            ),
        );
    }

    #[test]
    #[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
    fn the_mail_servers() {
        let dir = shots();
        for scheme in [Scheme::Light, Scheme::Dark] {
            for lang in Lang::ALL {
                let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
                let shot = |name: &str, window: &Window, size: (f32, f32)| {
                    shoot(
                        &dir,
                        &format!("mail-{name}-{suffix}"),
                        size,
                        window.look(),
                        window.view(),
                    );
                };

                // S37 step 1: the club's servers found from its DNS.
                let mut w = mail_server(lang, scheme, true, CLUB);
                answer(
                    &mut w,
                    Answer::Found(
                        CLUB.to_owned(),
                        Ok(found(
                            "imap.fastmail.com:993",
                            "smtp.fastmail.com:465",
                            FoundBy::Srv,
                        )),
                    ),
                );
                shot("1-found", &w, SIZE);
                // Step 2: "Modifier".
                sheet(&mut w, Msg::Add(add::Msg::Edit));
                shot("2-modifier", &w, SIZE);

                // Step 9: an address whose mail is at Microsoft.
                let address = "alex@cabinet-durand.example";
                let mut w = mail_server(lang, scheme, true, address);
                answer(
                    &mut w,
                    Answer::Found(address.to_owned(), Err(Problem::new("microsoft", "x"))),
                );
                shot("9-microsoft", &w, SIZE);

                // Step 12: Gmail where GNOME's accounts are absent.
                let mut w = window(lang, scheme, true);
                sheet(&mut w, Msg::OpenAdd);
                answer(
                    &mut w,
                    Answer::Desktop(Ok(DesktopAccountsAnswer {
                        available: false,
                        accounts: Vec::new(),
                    })),
                );
                shot("12-which-no-gnome", &w, SIZE);
                let gmail = "alex.martin@example.com";
                let mut w = mail_server(lang, scheme, false, gmail);
                answer(
                    &mut w,
                    Answer::Found(
                        gmail.to_owned(),
                        Ok(found(
                            "imap.gmail.com:993",
                            "smtp.gmail.com:465",
                            FoundBy::Mx,
                        )),
                    ),
                );
                shot("12-gmail-no-gnome", &w, SIZE);

                // Step 10: the club's settings, its servers and its folders.
                let mut w = window(lang, scheme, true);
                club(&mut w);
                settings_of_club(&mut w);
                shot("10-settings", &w, TALL);
                // Step 11: "Modifier les serveurs", then a refusal there.
                sheet(&mut w, Msg::Settings(settings::Msg::EditServers));
                shot("11-servers", &w, SIZE);
                sheet(&mut w, Msg::Settings(settings::Msg::KeepServers));
                answer(
                    &mut w,
                    Answer::Setting(
                        Setting::Servers {
                            imap: "imap.fastmail.com:993".to_owned(),
                            smtp: "smtp.fastmail.com:465".to_owned(),
                            smtp_tls: Some(SmtpTls::Implicit),
                            user: CLUB.to_owned(),
                        },
                        Err(Problem::new("smtp_no_plain", "x")),
                    ),
                );
                shot("11-servers-refused", &w, SIZE);

                // A server that takes nothing: the club's banner.
                let mut w = window(lang, scheme, true);
                club(&mut w);
                let mut troubled = up_to_date();
                troubled.warnings = vec!["smtp_no_tls".to_owned()];
                send(
                    &mut w,
                    Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                        account: id("leo"),
                        sync: Box::new(troubled),
                    }))),
                );
                send(&mut w, Message::Sidebar(sidebar::Message::Room(id("leo"))));
                shot("cannot-send", &w, SIZE);
            }
        }
    }
}

/// A plain account's outbox bars (opening.md section 3.2; S37's steps 7 and
/// 8): Travail told as the club's account at Fastmail, its reply sent:
/// uncertain, asking at once; its copy refused for now; sent, its copy in
/// Envoyés; waiting on a server without TLS.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_outbox_on_a_plain_server() {
    use std::time::Duration;

    use owl_config::{Colour, Provider, SignInMethod, SmtpTls};
    use owl_link::OutboxEvent;
    use owl_store::{NewSend, Reader as StoreReader};
    use owl_types::{OutboxState, SentCopy};
    use owl_window::list::{self, Place, Spot};

    use crate::composer::Pump;
    use crate::writing::with_drafts;

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            let (mut window, _fake, _link, _new, reply, conversation) =
                with_drafts(&bench, lang, scheme).await;
            let mut pump = Pump::new();
            let quiet = Duration::from_millis(300);
            let club = crate::common::accounts_with(|accounts| {
                let travail = accounts.iter_mut().find(|a| a.id == id("travail")).unwrap();
                travail.name = "Club".to_owned();
                let s = travail.settings.as_mut().unwrap();
                s.colour = Colour::try_from("#F5B44A".to_owned()).unwrap();
                s.provider = Provider::Imap;
                s.sign_in = SignInMethod::AppPassword;
                s.server = Some("imap.fastmail.com:993".to_owned());
                s.smtp = "smtp.fastmail.com:465".to_owned();
                s.smtp_tls = SmtpTls::Implicit;
            });
            pump.send(&mut window, Message::Link(LinkEvent::Event(Box::new(club))));
            pump.settle(&mut window, quiet).await;
            let look = window.look();
            let shot = |window: &Window, name: &str| {
                shoot(
                    &dir,
                    &format!("plain-{name}-{suffix}"),
                    (1280.0, 800.0),
                    look,
                    window.view(),
                );
            };

            // The reply sent, its copy the account's to append.
            let entry = {
                let reader =
                    StoreReader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
                let fields = reader.draft(reply).unwrap().unwrap().fields;
                drop(reader);
                let recipients = vec!["gerard.lenoir@verrieres-lenoir.example".to_owned()];
                let mut store = bench.writer("travail");
                let (entry, _) = store
                    .enqueue(
                        reply,
                        &NewSend {
                            fields: &fields,
                            message_id: "reply-1@ondine.example",
                            bytes: b"the bytes",
                            with_bcc: None,
                            from: "alex.martin@ondine.example",
                            recipients: &recipients,
                            sent_copy: SentCopy::Pending,
                        },
                    )
                    .unwrap();
                entry.0
            };
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Changed {
                    account: id("travail"),
                    seq: 1,
                    kinds: owl_link::Kinds::all(),
                }))),
            );
            pump.send(&mut window, Message::Show(Place::Inbox));
            pump.settle(&mut window, quiet).await;
            pump.send(
                &mut window,
                Message::List(list::Message::Press(Spot::Conversation(conversation))),
            );
            pump.settle(&mut window, quiet).await;
            let moved = |state: OutboxState, words: Option<&str>, copy: SentCopy| {
                Message::Link(LinkEvent::Event(Box::new(Event::Outbox(Box::new(
                    OutboxEvent {
                        account: id("travail"),
                        entry,
                        draft: reply.0,
                        state,
                        hold_ms: None,
                        words: words.map(str::to_owned),
                        sent_copy: Some(copy),
                        from: None,
                        copy_from: None,
                    },
                )))))
            };
            pump.send(
                &mut window,
                moved(OutboxState::Unknown, None, SentCopy::Pending),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-unsure");

            pump.send(
                &mut window,
                moved(
                    OutboxState::Accepted,
                    Some("NO [OVERQUOTA] Quota exceeded (mailbox for user is full)"),
                    SentCopy::Pending,
                ),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-copy-refused");

            pump.send(
                &mut window,
                moved(OutboxState::Sent, None, SentCopy::Appended),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-sent");

            // Waiting on a server that offers no TLS: said on the bar and
            // the banner.
            let mut troubled = up_to_date();
            troubled.warnings = vec!["smtp_no_tls".to_owned()];
            pump.send(
                &mut window,
                Message::Link(LinkEvent::Event(Box::new(Event::Sync {
                    account: id("travail"),
                    sync: Box::new(troubled),
                }))),
            );
            pump.send(
                &mut window,
                moved(OutboxState::Queued, None, SentCopy::Pending),
            );
            pump.settle(&mut window, quiet).await;
            shot(&window, "bar-no-tls");
        }
    }
}

/// A draft and the server's Drafts (writing.md, section 4), beside the
/// mockup's "Au Sprint 7": the conflict sheet (changed here and on the
/// phone), "supprimé ou envoyé ailleurs" over the foot, and the foot's
/// "Gardé ici" when Gmail is full.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn drafts_on_the_server() {
    use std::time::Duration;

    use owl_link::DraftFieldsLine;
    use owl_store::{DraftFields, DraftServer, KeptHere, OtherVersion};
    use owl_types::{DraftMode, DraftState};
    use owl_window::composer::{Msg, Open};

    use crate::common::{linked_in, new_draft};
    use crate::composer::{Pump, person};

    let at = |rfc: &str| {
        chrono::DateTime::parse_from_rfc3339(rfc)
            .unwrap()
            .timestamp()
    };
    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            bench.seed_world("travail", "alex.martin@ondine.example");
            let (mut window, fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);
            let mine = say(
                lang,
                "Bonjour à tous,\n\nLe point de la semaine :\n– La refonte du site part en recette lundi.\n– Les maquettes de l'appli sont validées.\n\nÀ surveiller\n– La CI de main est rouge depuis ce matin.\n\nBonne fin de semaine,\nAlex",
                "Hello all,\n\nThis week's update:\n– The site's redesign goes to testing on Monday.\n– The app's mockups are approved.\n\nTo watch\n– Main's CI has been red since this morning.\n\nHave a good weekend,\nAlex",
            );
            let theirs = say(
                lang,
                "Bonjour à tous,\n\nLe point de la semaine :\n– La refonte du site part en recette lundi.\n– Les maquettes de l'appli sont validées.\n\nÀ surveiller\n– Le devis Lenoir : réponse lundi.\n\nBonne fin de semaine,\nAlex",
                "Hello all,\n\nThis week's update:\n– The site's redesign goes to testing on Monday.\n– The app's mockups are approved.\n\nTo watch\n– The Lenoir quote: an answer on Monday.\n\nHave a good weekend,\nAlex",
            );
            let to = vec![person("Claire Dumas", "claire.dumas@ondine.example")];
            let subject = say(lang, "Le point de la semaine", "This week's update");
            let open = |state: DraftState| owl_link::DraftAnswer {
                state,
                fields: DraftFieldsLine {
                    to: to.clone(),
                    subject: subject.clone(),
                    text: mine.clone(),
                    ..DraftFieldsLine::default()
                },
                saved_at: "2026-11-26T07:47:00Z".to_owned(),
                ..new_draft(DraftMode::New)
            };
            let told = |server: DraftServer| {
                Message::Composer(Msg::Server {
                    draft: 1,
                    server: Box::new(server),
                    by: None,
                })
            };

            // Changed here and on the phone: the sheet asks.
            fake.open_as(open(DraftState::Conflict));
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            let other = OtherVersion {
                number: 2,
                fields: DraftFields {
                    to: Vec::new(),
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: subject.clone(),
                    text: theirs.clone(),
                    signed: false,
                    formats: None,
                },
                saved_at: at("2026-11-26T07:49:00Z"),
                words: theirs.split_whitespace().count() as u32,
                taken: false,
            };
            pump.send(
                &mut window,
                told(DraftServer {
                    kept_here: None,
                    elsewhere: Some(other),
                }),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("draft-conflict-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );

            // Gone from Gmail, no other version: the question over the foot.
            fake.open_as(open(DraftState::GoneElsewhere));
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("draft-gone-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );

            // Gmail full: the draft waits here, the foot says why.
            fake.open_as(open(DraftState::Open));
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            pump.send(
                &mut window,
                told(DraftServer {
                    kept_here: Some(KeptHere::Quota),
                    elsewhere: None,
                }),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("draft-kept-here-{suffix}"),
                (1280.0, 800.0),
                look,
                window.view(),
            );
        }
    }
}

/// S42, "Ta signature de Gmail" (richer-writing.md section 2): the writing
/// settings with a kept signature and its logo, the preview in the other
/// theme and as plain text; what Gmail's sent mail gave, its image named;
/// pasted HTML with what was removed; a new message with the block under
/// the text. The reader process draws each; nothing is fetched.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_signature() {
    use std::sync::Arc;

    use iced::widget::text_editor::{Action, Edit};
    use owl_link::{FoundSignature, GmailSignatureAnswer, SignatureRemote, SignatureRemoved};
    use owl_window::composer::{self, Open};
    use owl_window::reader::aside::Where;
    use owl_window::sheets::settings::{Msg as SettingsMsg, SigMsg};
    use owl_window::sheets::{Answer, Msg};

    use crate::common::{FakeDaemon, new_draft, world_boot};
    use crate::driven::Driven;
    use crate::reader::{picture, reader_desktop};

    let dir = shots();
    let size = (1280.0, 800.0);
    let address = "alex.martin@ondine.example";
    let table = |logo: &str| {
        format!(
            "<table><tr><td style=\"padding-right:12px\"><img src=\"{logo}\" alt=\"Ondine\" width=\"46\" height=\"46\"></td>\
             <td><b>Alex Martin</b><br><span style=\"color:#6B7385\">Directeur technique · Ondine, studio web</span><br>\
             <a href=\"https://ondine.example\">ondine.example</a> · 01 23 45 67 89</td></tr></table>"
        )
    };
    let plain = "Alex Martin\nDirecteur technique · Ondine, studio web\n[Ondine]\nondine.example <https://ondine.example>\n01 23 45 67 89";
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            bench.seed_world("travail", address);
            // Kept as the background process keeps it: the HTML naming
            // its image by `cid:`, the image beside.
            let kept = owl_store::signature_dir(&bench.paths.store_dir(&id("travail")), address);
            std::fs::create_dir_all(&kept).unwrap();
            std::fs::write(kept.join("logo.png"), picture(46, 46)).unwrap();
            std::fs::write(kept.join(owl_store::SIGNATURE_HTML), table("cid:logo.png")).unwrap();
            let fake = FakeDaemon::start(&bench, vec![(id("travail"), up_to_date())]);
            let (desktop, _started, web) = reader_desktop(&bench);
            let boot = world_boot(&bench, "travail", lang, desktop);
            let mut w = Driven::boot(&bench, Some(&bench.paths.socket()), boot);
            w.update(Message::Scheme(scheme));
            w.update(Message::Reader(owl_window::reader::Msg::Scale(2.0)));
            w.update(Message::Link(LinkEvent::Event(Box::new(accounts(
                "#8FB3FF",
            )))));
            w.until("a reader", |w| w.reader().pid().is_some()).await;
            let look = w.window.look();
            let shot = |w: &Driven, name: &str| {
                shoot(
                    &dir,
                    &format!("signature-{name}-{suffix}"),
                    size,
                    look,
                    w.window.view(),
                );
            };
            let sig = |m: SigMsg| Message::Sheet(Msg::Settings(SettingsMsg::Sig(m)));
            let drawn = |w: &Window| w.reader().asides().ready(Where::Settings);
            let (other, back) = match scheme {
                Scheme::Light => (owl_reader::Theme::Dark, owl_reader::Theme::Light),
                Scheme::Dark => (owl_reader::Theme::Light, owl_reader::Theme::Dark),
            };

            w.update(Message::Sheet(Msg::OpenSettings(id("travail"))));
            w.update(Message::Sheet(Msg::Settings(SettingsMsg::Part(
                owl_window::sheets::settings::Part::Writing,
            ))));
            w.until("the kept signature drawn", drawn).await;
            shot(&w, "kept");

            w.update(sig(SigMsg::Theme(other)));
            w.update(sig(SigMsg::Plain));
            w.until("drawn in the other theme", drawn).await;
            shot(&w, "other-theme");
            w.update(sig(SigMsg::Plain));
            w.update(sig(SigMsg::Theme(back)));

            // "Reprendre ta signature de Gmail": the fake knows nothing of
            // it; what the background process would find is given.
            w.update(sig(SigMsg::FromGmail));
            w.until("the fake's answer", |w| {
                w.sheets().settings().is_some_and(|s| !s.sig_looking())
            })
            .await;
            let logo = "https://lh3.googleusercontent.com/a/logo-ondine.png";
            let found = GmailSignatureAnswer {
                found: Some(FoundSignature {
                    html: table(logo),
                    removed: SignatureRemoved::default(),
                    remote: vec![SignatureRemote {
                        url: logo.to_owned(),
                        name: "logo-ondine.png".to_owned(),
                        host: "googleusercontent.com".to_owned(),
                    }],
                    date: 1_795_689_600,
                    to: Some("Gérard Lenoir".to_owned()),
                    next: 1,
                    plain: plain.to_owned(),
                }),
                looked_at: 200,
            };
            let msg = w
                .window
                .sheets()
                .answering(Answer::GmailSignature(Ok(found)));
            w.update(Message::Sheet(msg));
            w.until("what Gmail gave drawn", drawn).await;
            shot(&w, "gmail");
            assert!(web.asked().is_empty(), "nothing fetched before La garder");

            // Pasted HTML: a script, a form, an event attribute removed and
            // said; the remote banner named.
            w.update(Message::Sheet(Msg::Settings(SettingsMsg::Back)));
            w.update(sig(SigMsg::Html));
            let pasted = "<div><b style=\"color:#2F6FEB\">Alex Martin</b> — Ondine, studio web<br>\n\
                <span style=\"color:#6B7385\">Studio web à Nantes</span><br>\n\
                <a href=\"https://ondine.example/contact\" onclick=\"track()\">ondine.example/contact</a></div>\n\
                <script src=\"https://t.example/sig.js\"></script>\n\
                <form action=\"https://t.example/rdv\"><input name=\"mail\"></form>\n\
                <img src=\"https://cdn.example/banniere.png\" alt=\"Ondine\">";
            w.update(sig(SigMsg::Paste(Action::Edit(Edit::Paste(Arc::new(
                pasted.to_owned(),
            ))))));
            w.until("the paste drawn", drawn).await;
            shot(&w, "pasted");
            w.update(Message::Sheet(Msg::Settings(SettingsMsg::Back)));
            w.update(Message::Sheet(Msg::Close));

            // A new message: the block under the text, as the reader draws it.
            let mut draft = new_draft(owl_types::DraftMode::New);
            draft.fields.signed = true;
            draft.fields.to = vec![owl_link::Person {
                name: Some("Claire Dumas".to_owned()),
                address: "claire.dumas@ondine.example".to_owned(),
            }];
            draft.fields.subject = say(lang, "Atelier de lancement", "Kick-off workshop");
            draft.fields.text = say(
                lang,
                "Bonjour Claire,\n\nJe te propose l'atelier de lancement mardi à 10 h, dans nos locaux.\n",
                "Hello Claire,\n\nHow about the kick-off workshop on Tuesday at 10, at our office?\n",
            );
            draft.signature = plain.to_owned();
            fake.open_as(draft);
            w.update(Message::Composer(composer::Msg::Open(Open::new(id(
                "travail",
            )))));
            w.until("the block drawn", |w| {
                w.reader().asides().ready(Where::Composer)
            })
            .await;
            shot(&w, "composer");
            // ✕ leaves it out; Ctrl+Z brings it back.
            w.update(Message::Composer(composer::Msg::Signed));
            assert!(!w.window.composer().draft().unwrap().signed);
            w.update(Message::Composer(composer::Msg::Undo));
            assert!(w.window.composer().draft().unwrap().signed);
        }
    }
}

/// De among Travail's addresses (richer-writing.md section 3.2), beside
/// the mockup's "Au Sprint 10", scenario 43: Gérard's mail answered from
/// contact@, the address it was written to, the menu open on it ("reçu
/// ici"); then factures@ chosen, its name and signature swapped.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn de_among_the_account_s_addresses() {
    use std::time::Duration;

    use owl_types::DraftMode;
    use owl_window::composer::{Msg, Open};
    use owl_window::list::{self, Spot};

    use crate::common::{accounts_with, alias_name, linked_in, new_draft, with_aliases};
    use crate::composer::{Pump, conversation_of, mail, person};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            let ids = bench.seed_world("travail", "alex.martin@ondine.example");
            let names: Vec<(String, owl_types::LocalId)> =
                owl_bench::fixture_messages("world/travail")
                    .iter()
                    .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                    .zip(ids)
                    .collect();
            let (mut window, fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let task = window.update(Message::Link(LinkEvent::Event(Box::new(accounts_with(
                |a| with_aliases(a),
            )))));
            run(&mut window, task).await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);

            let lenoir = mail(&names, "inbox-01-");
            let conversation = conversation_of(&window, lenoir).await;
            pump.send(
                &mut window,
                Message::List(list::Message::Press(Spot::Conversation(conversation))),
            );
            pump.settle(&mut window, quiet).await;
            let contact = "contact@ondine.example";
            let mut answer = new_draft(DraftMode::Reply);
            answer.conversation = Some(conversation);
            answer.answered = Some(lenoir);
            answer.from = person(alias_name(contact), contact);
            answer.received = Some(contact.to_owned());
            answer.fields.to = vec![person(
                "Gérard Lenoir",
                "gerard.lenoir@verrieres-lenoir.example",
            )];
            answer.fields.subject = "Re: Devis refonte du site".to_owned();
            answer.fields.text = say(lang, "Bonjour Gérard,", "Hello Gérard,");
            answer.fields.signed = true;
            answer.signature = format!("{}\nOndine, studio web", alias_name(contact));
            fake.open_as(answer);
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::reply(
                    id("travail"),
                    conversation,
                    Some(lenoir),
                ))),
            );
            pump.settle(&mut window, quiet).await;
            pump.send(&mut window, Message::Composer(Msg::FromMenu));
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("de-menu-{suffix}"),
                (1280.0, 900.0),
                look,
                window.view(),
            );
            pump.send(
                &mut window,
                Message::Composer(Msg::FromAddress("factures@ondine.example".to_owned())),
            );
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("de-chosen-{suffix}"),
                (1280.0, 900.0),
                look,
                window.view(),
            );
        }
    }
}

/// S44, "Mettre en forme" (richer-writing.md section 4), beside the
/// mockup's "Au Sprint 10": a new message with bold, underline in a
/// colour, a list, a link and a quote, the bar saying what is at the
/// caret; the palette open; the same mail in "Texte brut".
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn formats_in_the_composer() {
    use std::time::Duration;

    use iced::widget::text_editor::{Action, Edit, Motion};
    use owl_compose::rich::{Colour, Mark};
    use owl_types::DraftMode;
    use owl_window::composer::rich::Format;
    use owl_window::composer::{Msg, Open};

    use crate::common::{linked_in, new_draft};
    use crate::composer::Pump;

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            bench.seed_world("travail", "alex.martin@ondine.example");
            let (mut window, fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);
            let mut answer = new_draft(DraftMode::New);
            answer.fields.text = String::new();
            answer.fields.formats = Some("[]".to_owned());
            fake.open_as(answer);
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            let send = |window: &mut Window, msg: Msg| {
                let _ = window.update(Message::Composer(msg));
            };
            let typed = |window: &mut Window, words: &str| {
                for c in words.chars() {
                    let edit = if c == '\n' {
                        Edit::Enter
                    } else {
                        Edit::Insert(c)
                    };
                    let _ = window.update(Message::Composer(Msg::Edit(Action::Edit(edit))));
                }
            };
            send(&mut window, Msg::Format(Format::Mark(Mark::Bold)));
            typed(&mut window, &say(lang, "Bonjour Gérard,", "Hello Gérard,"));
            send(&mut window, Msg::Format(Format::Mark(Mark::Bold)));
            typed(
                &mut window,
                &say(lang, "\nVoici le point ", "\nHere is where we stand "),
            );
            send(&mut window, Msg::Format(Format::Mark(Mark::Underline)));
            send(&mut window, Msg::Format(Format::Colour(Some(Colour::Red))));
            typed(&mut window, &say(lang, "avant jeudi", "before Thursday"));
            send(&mut window, Msg::Format(Format::Mark(Mark::Underline)));
            send(&mut window, Msg::Format(Format::Colour(None)));
            typed(&mut window, " :\n");
            send(&mut window, Msg::Format(Format::Bullets));
            typed(
                &mut window,
                &say(
                    lang,
                    "le devis signé\nle planning\n\n",
                    "the signed quote\nthe schedule\n\n",
                ),
            );
            typed(
                &mut window,
                &say(
                    lang,
                    "Le détail est sur la page.\n",
                    "The detail is on the page.\n",
                ),
            );
            send(&mut window, Msg::Format(Format::Quote));
            typed(
                &mut window,
                &say(
                    lang,
                    "Tout est prêt de notre côté.",
                    "Everything is ready on our side.",
                ),
            );
            // A link on "page", made with Ctrl+K.
            send(&mut window, Msg::Edit(Action::Move(Motion::Up)));
            send(&mut window, Msg::Edit(Action::Move(Motion::End)));
            send(&mut window, Msg::Edit(Action::Move(Motion::Left)));
            for _ in 0..4 {
                send(&mut window, Msg::Edit(Action::Select(Motion::Left)));
            }
            send(&mut window, Msg::Format(Format::Link));
            send(
                &mut window,
                Msg::LinkTyped("www.ondine.example/projet".to_owned()),
            );
            send(&mut window, Msg::LinkKeep);
            // The caret back in the underlined words of the second line,
            // "…jeu|di :", past " :": the bar says them.
            send(&mut window, Msg::Edit(Action::Move(Motion::DocumentStart)));
            send(&mut window, Msg::Edit(Action::Move(Motion::Down)));
            send(&mut window, Msg::Edit(Action::Move(Motion::End)));
            for _ in 0..3 {
                send(&mut window, Msg::Edit(Action::Move(Motion::Left)));
            }
            pump.settle(&mut window, quiet).await;
            let draft = window.composer().draft().unwrap();
            let marks = owl_window::composer::rich::marks(draft.content(), &draft.rich);
            assert!(
                marks.underline && marks.colour == Some(Colour::Red),
                "{marks:?} at {:?} in {:?}",
                draft.content().cursor(),
                draft.text()
            );
            let draft = window.composer().draft().unwrap();
            assert!(draft.fields().formats.is_some());
            let size = (1280.0, 800.0);
            shoot(
                &dir,
                &format!("formats-composer-{suffix}"),
                size,
                look,
                window.view(),
            );
            send(&mut window, Msg::Palette);
            // → stands on the next colour; the one at the caret stays ticked.
            send(&mut window, Msg::Across { right: true });
            shoot(
                &dir,
                &format!("formats-palette-{suffix}"),
                size,
                look,
                window.view(),
            );
            send(&mut window, Msg::Palette);
            send(&mut window, Msg::Plain(true));
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("formats-plain-{suffix}"),
                size,
                look,
                window.view(),
            );
            send(&mut window, Msg::Undo);
            assert!(!window.composer().draft().unwrap().rich.plain);
            // A draft changed on the phone: what it lost, said over the text.
            send(&mut window, Msg::Close);
            pump.settle(&mut window, quiet).await;
            let mut phone = new_draft(DraftMode::New);
            phone.fields.text = say(
                lang,
                "Je t’appelle demain pour la recette.",
                "I will call you tomorrow about the tests.",
            );
            let dropped = owl_compose::rich::Dropped {
                highlight: true,
                colours: true,
                ..Default::default()
            };
            phone.fields.formats = Some(
                owl_compose::rich::Formats::of_text(&phone.fields.text).to_json_dropped(dropped),
            );
            fake.open_as(phone);
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            assert_eq!(window.composer().draft().unwrap().rich.dropped, dropped);
            shoot(
                &dir,
                &format!("formats-elsewhere-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}

/// S60, the spell-check (gmail-misses.md section 5), beside the mockup's
/// "Au Sprint 15": the mockup's mail with its three misspelt words marked
/// (a French one, a name, an English one); the menu on « accompte », on
/// « recieve »; "abc" off. The dictionaries are ours, written here from
/// the mail's own words, never the machine's.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn spell_check_in_the_composer() {
    use std::time::Duration;

    use owl_types::DraftMode;
    use owl_window::composer::{Msg, Open};

    use crate::common::{linked_in, new_draft};
    use crate::composer::Pump;

    const MAIL: &str = "Bonjour Gérard,\n\nOui aux deux : le délai de huit semaines tient, et \
                        l'accompte de 30 % peut partir à la signature. Les maquettes seront sur \
                        Kanbo dès lundi.\n\nPS pour Claire : you will recieve the mockups on \
                        Monday, as agreed.\n\nBien à vous,\nAlex";
    const WRONG: [&str; 3] = ["accompte", "Kanbo", "recieve"];
    // A sandbox of its own holds them.
    let words = Bench::new();
    let mut known: Vec<String> = owl_spell::words(MAIL)
        .into_iter()
        .map(|r| MAIL[r].to_owned())
        .filter(|w| !WRONG.contains(&w.as_str()))
        .chain(
            [
                "acompte",
                "décompte",
                "Kanban",
                "Cambo",
                "receive",
                "relieve",
                "reprieve",
            ]
            .map(str::to_owned),
        )
        .collect();
    known.sort();
    known.dedup();
    let aff = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwzéèàçêâîôû'\nICONV 1\nICONV ’ '\n";
    for name in ["fr", "en_US"] {
        let dir = words.sandbox.root();
        std::fs::write(dir.join(format!("{name}.aff")), aff).unwrap();
        std::fs::write(
            dir.join(format!("{name}.dic")),
            format!("{}\n{}\n", known.len(), known.join("\n")),
        )
        .unwrap();
    }
    owl_window::composer::spell::install(owl_spell::Speller::load(&[words
        .sandbox
        .root()
        .to_owned()]));

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        for lang in Lang::ALL {
            let suffix = format!("{}-{}", scheme_name(scheme), lang.code());
            let bench = Bench::new();
            bench.configure_world();
            bench.seed_world("travail", "alex.martin@ondine.example");
            let (mut window, fake, _link) = linked_in(
                &bench,
                lang,
                scheme,
                owl_window::desktop::Desktop::none(),
                vec![(id("travail"), up_to_date())],
                owl_window::clock::Clock::mockup(),
            )
            .await;
            let mut pump = Pump::new();
            let look = window.look();
            let quiet = Duration::from_millis(300);
            let mut answer = new_draft(DraftMode::New);
            answer.fields.text = MAIL.to_owned();
            answer.fields.formats = None;
            fake.open_as(answer);
            pump.send(
                &mut window,
                Message::Composer(Msg::Open(Open::new(id("travail")))),
            );
            pump.settle(&mut window, quiet).await;
            let size = (1280.0, 800.0);
            shoot(
                &dir,
                &format!("spell-composer-{suffix}"),
                size,
                look,
                window.view(),
            );
            let marks: Vec<(String, iced::Point)> = {
                let draft = window.composer().draft().unwrap();
                let under = draft.rich.under.borrow();
                under
                    .segs
                    .iter()
                    .filter_map(|s| {
                        let (line, range) = s.word.clone()?;
                        let text = draft.content().line(line)?.text.into_owned();
                        Some((
                            text[range].to_owned(),
                            iced::Point::new(s.x + s.w / 2.0, s.y - 6.0),
                        ))
                    })
                    .collect()
            };
            let names: Vec<&str> = marks.iter().map(|(w, _)| w.as_str()).collect();
            assert_eq!(names, WRONG, "the three misspelt words marked");
            for (n, word) in [(0, "accompte"), (2, "recieve")] {
                pump.send(&mut window, Message::Composer(Msg::SpellAt(marks[n].1)));
                pump.settle(&mut window, quiet).await;
                shoot(
                    &dir,
                    &format!("spell-{word}-{suffix}"),
                    size,
                    look,
                    window.view(),
                );
                pump.send(&mut window, Message::Composer(Msg::SpellClose));
            }
            pump.send(&mut window, Message::Composer(Msg::SpellSwitch));
            pump.settle(&mut window, quiet).await;
            shoot(
                &dir,
                &format!("spell-off-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}
