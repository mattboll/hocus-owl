//! "Se désabonner" in the window (gmail-misses.md section 1.5, the
//! mockup's S57), on Travail's world with the fake background process: on
//! an opened fold, a plain row of automated mail and a mail's head; never
//! in Spam; the press asks `unsubscribe`, the toast says what will leave,
//! Annuler takes it back; then what happened, in words; the sender's page
//! is opened in the browser, nothing asked. Its screenshots, both themes.

use std::path::Path;

use owl_link::{GestureRequest, Request, UnsubscribeAnswer};
use owl_store::UnsubscribeState;
use owl_types::{ConversationId, LocalId};
use owl_window::app::UnsubscribeMsg;
use owl_window::desktop::{Desktop, Program};
use owl_window::list::{self, Spot};
use owl_window::theme::Scheme;
use owl_window::{Message, Window};
use owl_words::Lang;

use crate::common::{Bench, FakeDaemon, id, linked_in, press, run, up_to_date, update};
use crate::shots::{scheme_name, shoot, shoot_at, shots};

const GITLAB: &str = "portail-client.gitlab.ondine.example";
const GITHUB: &str = "atelier-api.ondine.github.example";
const LETTRE: &str = "lettre.batiment-numerique.example";
const ONE_CLICK: &str = r#"{"way":"one_click","uri":"https://gitlab.ondine.example/u?t=k1"}"#;
const BY_MAIL: &str =
    r#"{"way":"mail","to":"desinscription@batiment-numerique.example","subject":null,"body":null}"#;
/// Where the list's rows start in a 1280×800 window, under its head.
const LIST_TOP: f32 = 104.0;
/// The middle of the letter's row in the world's inbox, folds closed.
const LETTER_Y: f32 = 493.0;
const PAGE: &str = "https://github.example/notifications/unsubscribe";

/// Travail's world, GitLab's fold by one click, the letter by mail;
/// GitHub's fold keeps its page.
fn world(bench: &Bench) {
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    let db = bench.sql("travail");
    for (source, way) in [(GITLAB, ONE_CLICK), (LETTRE, BY_MAIL)] {
        db.execute(
            "UPDATE messages SET unsubscribe = ?1 WHERE fold_source = ?2",
            [way, source],
        )
        .unwrap();
    }
}

/// A browser that notes the pages it is given in `noted`.
pub(crate) fn noting(noted: &Path) -> Desktop {
    Desktop {
        browser: Program {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                format!("echo \"$*\" >> '{}'", noted.display()).into(),
                "sh".into(),
            ],
            env: Some(Vec::new()),
            set: Vec::new(),
        },
        ..Desktop::none()
    }
}

async fn window_in(
    bench: &Bench,
    lang: Lang,
    scheme: Scheme,
    desktop: Desktop,
) -> (Window, FakeDaemon, crate::common::Linked) {
    linked_in(
        bench,
        lang,
        scheme,
        desktop,
        vec![(id("travail"), up_to_date())],
        owl_window::clock::Clock::mockup(),
    )
    .await
}

fn fold<'w>(window: &'w Window, source: &str) -> &'w owl_store::Fold {
    window
        .list()
        .listing()
        .folds
        .iter()
        .find(|f| f.source == source)
        .unwrap_or_else(|| panic!("no fold {source}"))
}

fn letter(window: &Window) -> ConversationId {
    crate::common::conversations(window)
        .into_iter()
        .find(|c| {
            window
                .list()
                .row_of(*c)
                .is_some_and(|r| r.who.contains("Bâtiment"))
        })
        .expect("the letter's row")
}

fn unsubscribes(fake: &FakeDaemon) -> Vec<String> {
    fake.gestures()
        .into_iter()
        .filter_map(|r| match r {
            Request::Gesture(GestureRequest::Unsubscribe { message, .. }) => {
                Some(format!("unsubscribe {}", message.0))
            }
            Request::Gesture(GestureRequest::UnsubscribeCancel { record, .. }) => {
                Some(format!("cancel {record}"))
            }
            _ => None,
        })
        .collect()
}

fn toast(window: &Window) -> (String, bool) {
    let toast = window.toast().expect("a toast");
    (toast.words.clone(), toast.undoes())
}

/// Held as the background process answers, its task left: the hold's end
/// is the test's.
fn held(window: &mut Window, message: LocalId, way: &str, to: Option<&str>, title: &str) {
    let _ = window.update(Message::Unsubscribe(UnsubscribeMsg::Held {
        account: id("travail"),
        message,
        answer: Ok(UnsubscribeAnswer {
            record: 9,
            way: way.to_owned(),
            title: title.to_owned(),
            to: to.map(str::to_owned),
            entry: None,
            hold_ms: 10_000,
        }),
    }));
}

/// Whether screen readers are offered the button of `key`.
fn offered(window: &Window, key: &str) -> bool {
    window.accessible().0.find(key).is_some()
}

fn settled(window: &mut Window, state: UnsubscribeState) {
    let _ = window.update(Message::Unsubscribe(UnsubscribeMsg::State {
        account: id("travail"),
        record: 9,
        looks: 0,
        state: Some(state),
    }));
}

#[tokio::test]
async fn a_fold_a_row_and_a_head_offer_it_spam_never_and_annuler_takes_it_back() {
    let bench = Bench::new();
    world(&bench);
    let noted = bench.store_dir("travail").with_file_name("pages");
    let (mut window, fake, _link) =
        window_in(&bench, Lang::French, Scheme::Light, noting(&noted)).await;

    // What the store says: GitLab's newest mail by one click, GitHub's
    // page, the letter's row by mail.
    let gitlab = fold(&window, GITLAB).clone();
    assert!(matches!(
        gitlab.unsubscribe.way,
        Some(owl_facts::Unsubscribe::OneClick { .. })
    ));
    assert!(matches!(
        fold(&window, GITHUB).unsubscribe.way,
        Some(owl_facts::Unsubscribe::Page { .. })
    ));
    let letter = letter(&window);
    assert!(matches!(
        window
            .list()
            .row_of(letter)
            .and_then(|r| r.unsubscribe.clone()),
        Some(owl_facts::Unsubscribe::Mail { .. })
    ));

    // GitHub's: its button on hover opens its page in the browser,
    // nothing asked of the background process.
    update(
        &mut window,
        Message::List(list::Message::Hover(Some(GITHUB.to_owned()))),
    )
    .await;
    press(&mut window, "Se désabonner").await;
    assert!(unsubscribes(&fake).is_empty());
    assert_eq!(
        toast(&window).0,
        "Page de désabonnement ouverte dans le navigateur"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !std::fs::read_to_string(&noted).is_ok_and(|n| n.contains(PAGE)) {
        assert!(
            std::time::Instant::now() < deadline,
            "the page never opened"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    // GitLab's: the press asks for its newest mail, and the toast holds it
    // with Annuler; while held, its button is gone for screen readers too.
    let newest = gitlab.mails[0].message;
    let gitlab_button = format!("fold:{GITLAB}:unsubscribe");
    assert!(offered(&window, &gitlab_button));
    let task = window.update(Message::List(list::Message::Unsubscribe(
        newest,
        gitlab.unsubscribe.way.clone().unwrap(),
    )));
    assert!(!offered(&window, &gitlab_button));
    run(&mut window, task).await;
    assert_eq!(unsubscribes(&fake), [format!("unsubscribe {}", newest.0)]);
    assert_eq!(
        toast(&window),
        ("Désabonnement de GitLab dans 1 s".to_owned(), true)
    );
    press(&mut window, "Annuler").await;
    assert_eq!(unsubscribes(&fake)[1], "cancel 7");
    assert!(offered(&window, &gitlab_button));
    assert_eq!(
        toast(&window),
        ("Annulé\u{202f}: Désabonnement de GitLab".to_owned(), false)
    );

    // After the hold, what happened.
    held(&mut window, newest, "one_click", None, "GitLab");
    assert_eq!(
        toast(&window),
        ("Désabonnement de GitLab dans 10 s".to_owned(), true)
    );
    settled(&mut window, UnsubscribeState::Done);
    assert_eq!(
        toast(&window).0,
        "Désabonné de GitLab\u{202f}: il faut parfois quelques jours à l’expéditeur"
    );
    held(&mut window, newest, "one_click", None, "GitLab");
    settled(&mut window, UnsubscribeState::Refused(410));
    assert_eq!(
        toast(&window).0,
        "Pas désabonné de GitLab\u{202f}: l’expéditeur a refusé (erreur 410)"
    );
    held(&mut window, newest, "one_click", None, "GitLab");
    settled(&mut window, UnsubscribeState::Failed);
    assert_eq!(
        toast(&window).0,
        "Pas de réseau\u{202f}: réessaie plus tard"
    );
    let message = window.list().row_of(letter).unwrap().message;
    held(
        &mut window,
        message,
        "mail",
        Some("desinscription@batiment-numerique.example"),
        "La Lettre",
    );
    assert_eq!(
        toast(&window).0,
        "Mail de désabonnement à desinscription@batiment-numerique.example dans 10 s"
    );
    // The letter's row, held: its button gone for screen readers too.
    let row_button = format!("row:{letter}:unsubscribe");
    assert!(offered(&window, &row_button));
    let way = window.list().row_of(letter).unwrap().unsubscribe.clone();
    let task = window.update(Message::List(list::Message::Unsubscribe(
        message,
        way.unwrap(),
    )));
    assert!(!offered(&window, &row_button));
    run(&mut window, task).await;
    press(&mut window, "Annuler").await;
    assert!(offered(&window, &row_button));

    // In the reader, next to the sender of the letter.
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(letter))),
    )
    .await;
    let shown = window
        .reader()
        .shown()
        .and_then(|s| s.read.as_ref())
        .unwrap();
    assert_eq!(shown.unsubscribe.0, message);
    assert!(shown.unsubscribe.1.way.is_some());

    // In Spam, never: the letter moved there offers nothing.
    bench.mailbox("travail", "[Gmail]/Spam", "\\Junk");
    bench
        .sql("travail")
        .execute(
            "INSERT INTO locations (message, mailbox, uid)
             SELECT ?1, id, 1 FROM mailboxes WHERE name = '[Gmail]/Spam'",
            [message.0],
        )
        .unwrap();
    let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    let row = reader
        .rows(&[(letter, message)], None)
        .unwrap()
        .pop()
        .unwrap();
    assert!(row.spam && row.unsubscribe.is_none(), "{row:?}");
    assert_eq!(reader.unsubscribe_shown(message).unwrap().way, None);
}

#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_unsubscribe_states() {
    let dir = shots();
    let size = (1280.0, 800.0);
    let bench = Bench::new();
    world(&bench);
    for scheme in [Scheme::Light, Scheme::Dark] {
        let suffix = scheme_name(scheme);
        let (mut window, _fake, _link) =
            window_in(&bench, Lang::French, scheme, Desktop::none()).await;
        let look = window.look();
        let gitlab = fold(&window, GITLAB).clone();
        let newest = gitlab.mails[0].message;

        // The fold, the pointer over its head.
        let y = fold_y(&window, GITLAB);
        update(
            &mut window,
            Message::List(list::Message::Hover(Some(GITLAB.to_owned()))),
        )
        .await;
        shoot_at(
            &dir,
            &format!("s57-fold-hover-{suffix}"),
            size,
            look,
            window.view(),
            Some(iced::Point::new(560.0, y)),
        );
        update(&mut window, Message::List(list::Message::Hover(None))).await;
        // The letter's row, the pointer over it (where the world puts it,
        // every fold closed).
        shoot_at(
            &dir,
            &format!("s57-letter-row-{suffix}"),
            size,
            look,
            window.view(),
            Some(iced::Point::new(560.0, LETTER_Y)),
        );
        // Opened.
        update(
            &mut window,
            Message::List(list::Message::Press(Spot::Fold(GITLAB.to_owned()))),
        )
        .await;
        shoot(
            &dir,
            &format!("s57-fold-open-{suffix}"),
            size,
            look,
            window.view(),
        );
        // In the reader.
        update(
            &mut window,
            Message::List(list::Message::Press(Spot::Mail(newest))),
        )
        .await;
        shoot(
            &dir,
            &format!("s57-reader-{suffix}"),
            size,
            look,
            window.view(),
        );
        // The toast, then what happened.
        held(&mut window, newest, "one_click", None, "GitLab");
        shoot(
            &dir,
            &format!("s57-toast-{suffix}"),
            size,
            look,
            window.view(),
        );
        settled(&mut window, UnsubscribeState::Done);
        shoot(
            &dir,
            &format!("s57-done-{suffix}"),
            size,
            look,
            window.view(),
        );
        held(&mut window, newest, "one_click", None, "GitLab");
        settled(&mut window, UnsubscribeState::Refused(410));
        shoot(
            &dir,
            &format!("s57-refused-{suffix}"),
            size,
            look,
            window.view(),
        );
        // The letter, by mail: its row under the pointer, its head, its toast.
        let letter = letter(&window);
        update(
            &mut window,
            Message::List(list::Message::Press(Spot::Conversation(letter))),
        )
        .await;
        let message = window.list().row_of(letter).unwrap().message;
        held(
            &mut window,
            message,
            "mail",
            Some("desinscription@batiment-numerique.example"),
            "La Lettre",
        );
        shoot(
            &dir,
            &format!("s57-letter-toast-{suffix}"),
            size,
            look,
            window.view(),
        );
    }

    // The mail keeps coming: GitLab left before its last mails.
    let oldest = {
        let (window, _fake, _link) =
            window_in(&bench, Lang::French, Scheme::Light, Desktop::none()).await;
        let mails = &fold(&window, GITLAB).mails;
        mails.last().unwrap().date
    };
    bench
        .sql("travail")
        .execute(
            "INSERT INTO unsubscribed (source, at, way) VALUES (?1, ?2, 'one_click')",
            rusqlite::params![GITLAB, oldest],
        )
        .unwrap();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let suffix = scheme_name(scheme);
        let (mut window, _fake, _link) =
            window_in(&bench, Lang::French, scheme, Desktop::none()).await;
        let look = window.look();
        update(
            &mut window,
            Message::List(list::Message::Press(Spot::Fold(GITLAB.to_owned()))),
        )
        .await;
        let newest = fold(&window, GITLAB).mails[0].message;
        update(
            &mut window,
            Message::List(list::Message::Press(Spot::Mail(newest))),
        )
        .await;
        shoot(
            &dir,
            &format!("s57-keeps-coming-{suffix}"),
            size,
            look,
            window.view(),
        );
    }
}

/// The middle of a fold's head, from the list's items and their heights.
fn fold_y(window: &Window, source: &str) -> f32 {
    let f = window
        .list()
        .listing()
        .folds
        .iter()
        .position(|f| f.source == source)
        .unwrap();
    let list = window.list();
    let i = list
        .items()
        .iter()
        .position(|item| *item == list::Item::Head(f))
        .expect("the fold's head");
    LIST_TOP + list.item_top(i) + 20.0
}
