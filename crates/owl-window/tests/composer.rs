//! The composer (writing.md, sections 2, 5 and 14), through iced's
//! simulator over the world's seeded Travail and a fake background process
//! that keeps every request with when it came: the lines of each mode,
//! chips from a pasted list, an incomplete address holding Envoyer back,
//! undo and redo by word, the saves paced to one a second and sent at
//! once on Fermer, the quote folded and unfolded, a file through the
//! file chooser, Échap, Supprimer and its toast, the window's close (its
//! draft saved before it ends), and the composer's fields for screen
//! readers; the attachment check's question, a dropped file, a reply's
//! lines that say why. Nothing is sent but on Envoyer.

use std::time::{Duration, Instant};

use iced::Task;
use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use iced::keyboard::{Key, Location, Modifiers, key};
use owl_link::{DraftAnswer, DraftFieldsLine, DraftFile, Event, Person, Request};
use owl_store::Audience;
use owl_types::{ConversationId, DraftMode, LocalId};
use owl_window::app::Link;
use owl_window::composer::{Line, Msg, Open, subject_id, text_id};
use owl_window::desktop::Desktop;
use owl_window::link::LinkEvent;
use owl_window::{Message, Window};

use crate::common::{Bench, FakeDaemon, Linked, id, linked, new_draft, simulator, up_to_date};

const TRAVAIL: &str = "alex.martin@ondine.example";

/// The window's tasks run in the test's runtime, side by side, as iced's
/// would: their messages come back to the window in the order they come.
pub struct Pump {
    tx: mpsc::UnboundedSender<Message>,
    rx: mpsc::UnboundedReceiver<Message>,
}

impl Pump {
    pub fn new() -> Pump {
        let (tx, rx) = mpsc::unbounded();
        Pump { tx, rx }
    }

    fn spawn(&self, task: Task<Message>) {
        let Some(mut actions) = iced_runtime::task::into_stream(task) else {
            return;
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            while let Some(action) = actions.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    let _ = tx.unbounded_send(message);
                }
            }
        });
    }

    pub fn send(&self, window: &mut Window, message: Message) {
        let task = window.update(message);
        self.spawn(task);
    }

    /// Messages handled until none came for `quiet`.
    pub async fn settle(&mut self, window: &mut Window, quiet: Duration) {
        while let Ok(Some(message)) = tokio::time::timeout(quiet, self.rx.next()).await {
            self.send(window, message);
        }
    }
}

/// The world, linked to a fake; Travail's seeded mail by file name.
pub async fn world(
    bench: &Bench,
    desktop: Desktop,
) -> (Window, FakeDaemon, Linked, Vec<(String, LocalId)>) {
    bench.configure_world();
    let ids = bench.seed_world("travail", TRAVAIL);
    let names = owl_bench::fixture_messages("world/travail")
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .zip(ids)
        .collect();
    let (window, fake, link) = linked(bench, desktop, vec![(id("travail"), up_to_date())]).await;
    (window, fake, link, names)
}

pub fn mail(names: &[(String, LocalId)], prefix: &str) -> LocalId {
    names
        .iter()
        .find(|(n, _)| n.starts_with(prefix))
        .map(|(_, id)| *id)
        .unwrap()
}

pub async fn conversation_of(window: &Window, message: LocalId) -> ConversationId {
    let store = window.store(&id("travail")).cloned().unwrap();
    store
        .read(move |r| r.briefs(&[message], &Audience::User).unwrap())
        .await
        .unwrap()[0]
        .conversation
}

/// The composer opened on `open`, its draft read.
async fn open(pump: &mut Pump, window: &mut Window, open: Open) {
    pump.send(window, Message::Composer(Msg::Open(open)));
    pump.settle(window, Duration::from_millis(300)).await;
    assert!(window.composer().draft().is_some(), "the composer opened");
}

/// What pressing `what` gives, in the window drawn now.
pub fn clicked(window: &Window, what: &str) -> Vec<Message> {
    let mut ui = simulator(window, (1280.0, 800.0));
    ui.click(what)
        .unwrap_or_else(|e| panic!("nothing to press: {e}"));
    ui.into_messages().collect()
}

/// `words` typed in the field `field`, once pressed.
fn typed(window: &Window, field: iced::widget::Id, words: &str) -> Vec<Message> {
    let mut ui = simulator(window, (1280.0, 800.0));
    ui.click(field).expect("the field");
    ui.typewrite(words);
    ui.into_messages().collect()
}

/// Ctrl and `c` pressed in the field `field`, Shift too when `shift`.
fn ctrl(window: &Window, field: iced::widget::Id, c: &str, shift: bool) -> Vec<Message> {
    let mut ui = simulator(window, (1280.0, 800.0));
    ui.click(field).expect("the field");
    let modifiers = if shift {
        Modifiers::CTRL | Modifiers::SHIFT
    } else {
        Modifiers::CTRL
    };
    ui.simulate([iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
        key: Key::Character(c.into()),
        modified_key: Key::Character(c.into()),
        // The composer's format keys go by their place (richer-writing.md
        // 4.1).
        physical_key: match c {
            "b" => key::Physical::Code(key::Code::KeyB),
            "8" => key::Physical::Code(key::Code::Digit8),
            _ => key::Physical::Unidentified(key::NativeCode::Unidentified),
        },
        location: Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })]);
    ui.into_messages().collect()
}

pub fn shows(window: &Window, words: &str) -> bool {
    simulator(window, (1280.0, 800.0)).find(words).is_ok()
}

pub async fn apply(pump: &mut Pump, window: &mut Window, messages: Vec<Message>) {
    for message in messages {
        pump.send(window, message);
    }
    pump.settle(window, Duration::from_millis(200)).await;
}

/// The composer's requests' names, in order.
pub fn asked(fake: &FakeDaemon) -> Vec<String> {
    fake.drafts()
        .iter()
        .map(|(_, r)| {
            match r {
                Request::DraftOpen { .. } => "open",
                Request::DraftSave { .. } => "save",
                Request::DraftAttach { .. } => "attach",
                Request::DraftDetach { .. } => "detach",
                Request::DraftClose { .. } => "close",
                Request::DraftDiscard { .. } => "discard",
                Request::Send { .. } => "send",
                Request::Outbox { .. } => "outbox",
                _ => "other",
            }
            .to_owned()
        })
        .collect()
}

pub fn person(name: &str, address: &str) -> Person {
    Person {
        name: Some(name.to_owned()),
        address: address.to_owned(),
    }
}

/// Gérard's reply to all, as the background process resolves it: Claire
/// in copy, a PDF, the text of the mockup.
pub fn reply_all(conversation: ConversationId, answered: LocalId) -> DraftAnswer {
    DraftAnswer {
        fields: DraftFieldsLine {
            to: vec![person(
                "Gérard Lenoir",
                "gerard.lenoir@verrieres-lenoir.example",
            )],
            cc: vec![person("Claire Dumas", "claire.dumas@ondine.example")],
            bcc: Vec::new(),
            subject: "Re: Devis pour la refonte du portail client".to_owned(),
            text: String::new(),
            formats: Some("[]".to_owned()),
            signed: false,
        },
        attachments: vec![DraftFile {
            id: 3,
            name: "devis-portail-v3.pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            size: 1_258_291,
        }],
        conversation: Some(conversation),
        answered: Some(answered),
        ..new_draft(DraftMode::ReplyAll)
    }
}

#[tokio::test]
async fn each_mode_opens_its_draft_and_shows_its_lines() {
    let bench = Bench::new();
    let (mut window, fake, _link, names) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let lenoir = mail(&names, "inbox-01-");
    let conversation = conversation_of(&window, lenoir).await;

    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    for words in [
        "Nouveau message · Travail",
        "De",
        "À",
        "Objet",
        "Cc Cci",
        "Envoyer",
    ] {
        assert!(shows(&window, words), "{words}");
    }
    assert!(!shows(&window, "Cci"), "Cci waits for « Cc Cci »");
    let pressed = clicked(&window, "Cc Cci");
    apply(&mut pump, &mut window, pressed).await;
    assert!(shows(&window, "Cci"));

    // Another opened: the first closes, its draft kept.
    fake.open_as(reply_all(conversation, lenoir));
    open(
        &mut pump,
        &mut window,
        Open::reply_all(id("travail"), conversation, Some(lenoir)),
    )
    .await;
    assert!(
        shows(&window, "Claire Dumas"),
        "Cc shows when it holds some"
    );
    assert!(shows(&window, "devis-portail-v3.pdf"));
    assert!(shows(&window, "Le jeu. 26 nov., Gérard Lenoir a écrit…"));
    assert!(!shows(&window, "Nouveau message · Travail"));

    open(
        &mut pump,
        &mut window,
        Open::forward(id("travail"), conversation, Some(lenoir)),
    )
    .await;
    assert!(shows(
        &window,
        "Message transféré de Gérard Lenoir, jeu. 26 nov."
    ));
    open(
        &mut pump,
        &mut window,
        Open::draft(id("travail"), owl_types::DraftId(1)),
    )
    .await;

    let opens: Vec<_> = fake
        .drafts()
        .into_iter()
        .filter_map(|(_, r)| match r {
            Request::DraftOpen {
                mode,
                conversation,
                message,
                draft,
                ..
            } => Some((mode, conversation, message, draft)),
            _ => None,
        })
        .collect();
    assert_eq!(
        opens,
        [
            (DraftMode::New, None, None, None),
            (DraftMode::ReplyAll, Some(conversation), Some(lenoir), None),
            (DraftMode::Forward, Some(conversation), Some(lenoir), None),
            (DraftMode::New, None, None, Some(owl_types::DraftId(1))),
        ]
    );
    // Each one opened after closed the one before; nothing was sent.
    assert_eq!(
        asked(&fake),
        ["open", "close", "open", "close", "open", "close", "open"]
    );
}

#[tokio::test]
async fn a_pasted_list_gives_chips_and_an_incomplete_address_holds_envoyer_back() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    let draft = |w: &Window| w.composer().draft().unwrap().recipients(Line::To).to_vec();

    // A paste: one input holding several addresses.
    pump.send(
        &mut window,
        Message::Composer(Msg::Typed(
            Line::To,
            "Gérard Lenoir <gerard.lenoir@verrieres-lenoir.example>, claire.dumas@ondine.example"
                .to_owned(),
        )),
    );
    pump.settle(&mut window, Duration::from_millis(200)).await;
    assert_eq!(
        draft(&window),
        [
            person("Gérard Lenoir", "gerard.lenoir@verrieres-lenoir.example"),
            Person {
                name: None,
                address: "claire.dumas@ondine.example".to_owned()
            }
        ]
    );
    assert!(shows(&window, "Gérard Lenoir"));

    // Typed: a comma makes a chip; Enter the last; this one incomplete.
    // (Each piece in a frame of its own: iced draws the field again after
    // each letter, which the simulator does not.)
    let messages = typed(&window, Line::To.id(), "sophie@ondine.example,");
    apply(&mut pump, &mut window, messages).await;
    let messages = typed(&window, Line::To.id(), "gerard@verrieres");
    apply(&mut pump, &mut window, messages).await;
    assert_eq!(draft(&window).len(), 3);
    assert_eq!(
        window.composer().draft().unwrap().typing(Line::To),
        "gerard@verrieres"
    );
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::Enter(Line::To))],
    )
    .await;
    assert_eq!(draft(&window).len(), 4);
    assert!(shows(&window, "adresse incomplète"));
    let why = window
        .composer()
        .draft()
        .unwrap()
        .why_not(owl_words::Lang::French, true);
    assert_eq!(
        why.as_deref(),
        Some("«\u{202f}gerard@verrieres\u{202f}» n’est pas une adresse complète.")
    );
    // Envoyer pressed gives nothing; Ctrl+Enter says why, sends nothing.
    assert!(
        clicked(&window, "Envoyer")
            .iter()
            .all(|m| !matches!(m, Message::Composer(Msg::Send)))
    );
    apply(&mut pump, &mut window, vec![Message::Composer(Msg::Send)]).await;
    assert!(shows(
        &window,
        "«\u{202f}gerard@verrieres\u{202f}» n’est pas une adresse complète."
    ));
    assert!(!asked(&fake).contains(&"send".to_owned()));

    // Taken out, the subject given: Envoyer saves, then sends, then the
    // composer is gone.
    apply(
        &mut pump,
        &mut window,
        vec![
            Message::Composer(Msg::Remove(Line::To, 3)),
            Message::Composer(Msg::Subject("Salle pour jeudi".to_owned())),
        ],
    )
    .await;
    pump.settle(&mut window, Duration::from_millis(1300)).await;
    let before = fake.drafts().len();
    let pressed = clicked(&window, "Envoyer");
    apply(&mut pump, &mut window, pressed).await;
    let sent: Vec<String> = asked(&fake)[before..].to_vec();
    assert_eq!(sent, ["save", "send"]);
    let saved = fake.drafts()[before].1.clone();
    let Request::DraftSave { fields, .. } = saved else {
        panic!("a save first")
    };
    assert_eq!(fields.to.len(), 3);
    assert_eq!(fields.subject, "Salle pour jeudi");
    assert!(!window.composer().is_open());
}

#[tokio::test]
async fn undo_and_redo_go_by_word() {
    let bench = Bench::new();
    let (mut window, _fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    let text = |w: &Window| w.composer().draft().unwrap().text();

    let messages = typed(&window, text_id(), "Bonjour Gérard, voici");
    apply(&mut pump, &mut window, messages).await;
    assert_eq!(text(&window), "Bonjour Gérard, voici");
    let pressed = ctrl(&window, text_id(), "z", false);
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(text(&window), "Bonjour Gérard, ");
    let pressed = ctrl(&window, text_id(), "z", false);
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(text(&window), "Bonjour ");
    let pressed = ctrl(&window, text_id(), "z", true);
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(text(&window), "Bonjour Gérard, ");
    // Ctrl+Enter in the text is Envoyer; in a field, with Ctrl held.
    let enter = {
        let mut ui = simulator(&window, (1280.0, 800.0));
        ui.click(text_id()).expect("the text");
        ui.simulate([iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: Key::Named(key::Named::Enter),
            modified_key: Key::Named(key::Named::Enter),
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers: Modifiers::CTRL,
            text: None,
            repeat: false,
        })]);
        ui.into_messages().collect::<Vec<_>>()
    };
    assert!(
        enter
            .iter()
            .any(|m| matches!(m, Message::Composer(Msg::Send))),
        "{enter:?}"
    );
    assert_eq!(text(&window), "Bonjour Gérard, ", "no line broken");
    // Ctrl+Z out of the text (the subject's field) changes nothing.
    let pressed = ctrl(&window, subject_id(), "z", false);
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(text(&window), "Bonjour Gérard, ");
}

/// Richer-writing.md 4.3: each change of format is said once ("Gras
/// activé"), the toggle's state with it, until the next edit.
#[tokio::test]
async fn a_change_of_format_is_said_to_screen_readers() {
    use owl_compose::rich::Colour;
    use owl_window::a11y::Role;
    use owl_window::composer::rich::Format;

    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let mut answer = new_draft(DraftMode::New);
    answer.fields.formats = Some("[]".to_owned());
    fake.open_as(answer);
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    let said = |w: &Window| {
        let (tree, _) = w.accessible();
        let bold = tree.find("composer:format:bold").map(|n| n.checked);
        let node = tree.find("composer:format:said").map(|n| {
            assert_eq!(n.role, Role::Status);
            assert!(n.polite);
            n.name.clone()
        });
        (node, bold.flatten())
    };
    assert_eq!(said(&window), (None, Some(false)));

    let pressed = ctrl(&window, text_id(), "b", false);
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(said(&window), (Some("Gras activé".to_owned()), Some(true)));
    let messages = typed(&window, text_id(), "Bonjour");
    apply(&mut pump, &mut window, messages).await;
    assert_eq!(said(&window).0, None, "said once");
    // On the words typed, selected: on, then off.
    let bold = || Message::Composer(Msg::Format(Format::Mark(owl_compose::rich::Mark::Bold)));
    let all = Message::Composer(Msg::Edit(iced::widget::text_editor::Action::SelectAll));
    apply(&mut pump, &mut window, vec![all, bold()]).await;
    assert_eq!(said(&window), (Some("Gras activé".to_owned()), Some(true)));
    apply(&mut pump, &mut window, vec![bold()]).await;
    assert_eq!(
        said(&window),
        (Some("Gras désactivé".to_owned()), Some(false))
    );

    for (format, words) in [
        (Format::Bullets, "Liste à puces activée"),
        (Format::Bullets, "Liste à puces désactivée"),
        (
            Format::Colour(Some(Colour::Red)),
            "Couleur du texte\u{202f}: rouge",
        ),
    ] {
        apply(
            &mut pump,
            &mut window,
            vec![Message::Composer(Msg::Format(format))],
        )
        .await;
        assert_eq!(said(&window).0.as_deref(), Some(words));
    }
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::Plain(true))],
    )
    .await;
    assert_eq!(said(&window).0.as_deref(), Some("Texte brut activé"));
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::Plain(false))],
    )
    .await;
    assert_eq!(said(&window).0.as_deref(), Some("Mise en forme activée"));
}

#[tokio::test]
async fn saves_go_at_most_once_a_second_and_at_once_on_fermer() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;

    // A letter every 50 ms for 2.5 s.
    let started = Instant::now();
    for c in "Bonjour Claire, la salle est réservée jeudi"
        .chars()
        .take(50)
    {
        pump.send(
            &mut window,
            Message::Composer(Msg::Edit(iced::widget::text_editor::Action::Edit(
                iced::widget::text_editor::Edit::Insert(c),
            ))),
        );
        pump.settle(&mut window, Duration::from_millis(50)).await;
    }
    let typing = started.elapsed();
    let saves: Vec<Instant> = fake
        .drafts()
        .into_iter()
        .filter(|(_, r)| matches!(r, Request::DraftSave { .. }))
        .map(|(at, _)| at)
        .collect();
    assert!(saves.len() >= 2, "{} saves in {typing:?}", saves.len());
    assert!(
        saves.len() as u128 <= typing.as_millis() / 1000 + 1,
        "{} saves in {typing:?}",
        saves.len()
    );
    for pair in saves.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap >= Duration::from_millis(900), "two saves {gap:?} apart");
    }

    // Fermer at once after a letter: its save goes now, then the close.
    pump.settle(&mut window, Duration::from_millis(1300)).await;
    pump.send(
        &mut window,
        Message::Composer(Msg::Edit(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('.'),
        ))),
    );
    let before = fake.drafts().len();
    // From the press reaching the window: drawing the window to find
    // Fermer is the simulator's, slow under load, and no part of it.
    let pressed = clicked(&window, "Fermer");
    let closed_at = Instant::now();
    apply(&mut pump, &mut window, pressed).await;
    pump.settle(&mut window, Duration::from_millis(1300)).await;
    let after: Vec<(Instant, Request)> = fake.drafts()[before..].to_vec();
    let names: Vec<&str> = after
        .iter()
        .map(|(_, r)| match r {
            Request::DraftSave { .. } => "save",
            Request::DraftClose { .. } => "close",
            _ => "other",
        })
        .collect();
    assert_eq!(names, ["save", "close"]);
    assert!(after[0].0 - closed_at < Duration::from_millis(500));
    let Request::DraftSave { fields, .. } = &after[0].1 else {
        unreachable!()
    };
    assert!(fields.text.ends_with("jeudi."), "{:?}", fields.text);
    assert!(!window.composer().is_open());
}

/// The window's tasks run until it asks iced to end: its messages back to
/// the window meanwhile. Whether it asked.
async fn runs_to_its_end(pump: &mut Pump, window: &mut Window, task: Task<Message>) -> bool {
    let Some(mut actions) = iced_runtime::task::into_stream(task) else {
        return false;
    };
    loop {
        match tokio::time::timeout(crate::common::WAIT, actions.next()).await {
            Ok(Some(iced_runtime::Action::Exit)) => return true,
            Ok(Some(iced_runtime::Action::Output(message))) => pump.send(window, message),
            Ok(Some(_)) => {}
            Ok(None) => return false,
            Err(_) => panic!("the window's close did not end"),
        }
    }
}

/// #133: the tray's click on the window in front (the background
/// process's `close`) closes it as its frame's close does: the draft
/// saved at once, then closed, and only then the window ends.
/// The link back under a composer (writing.md section 4, #238): the
/// background process closed its draft with the connection that went, or
/// started since. The draft is opened again, named, before anything else
/// of it is asked, and what was typed meanwhile is saved then, not at the
/// next change.
#[tokio::test]
async fn the_link_back_takes_the_composer_s_draft_back_and_saves_what_was_typed() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    let draft = window.composer().draft().unwrap().id;
    let Link::Up(connection) = window.link() else {
        panic!("not linked");
    };
    let connection = connection.clone();

    // The link goes; a letter typed has nowhere to go.
    pump.send(&mut window, Message::Link(LinkEvent::Gone));
    pump.send(
        &mut window,
        Message::Composer(Msg::Edit(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('B'),
        ))),
    );
    pump.settle(&mut window, Duration::from_millis(300)).await;
    let before = fake.drafts().len();

    pump.send(&mut window, Message::Link(LinkEvent::Connected(connection)));
    pump.settle(&mut window, Duration::from_millis(300)).await;
    let after: Vec<Request> = fake.drafts()[before..]
        .iter()
        .map(|(_, r)| r.clone())
        .collect();
    match &after[..] {
        [
            Request::DraftOpen { draft: again, .. },
            Request::DraftSave { fields, .. },
        ] => {
            assert_eq!(*again, Some(draft));
            assert_eq!(fields.text, "B");
        }
        other => panic!("at the link's return: {other:?}"),
    }
    assert!(window.composer().draft().is_some(), "the composer stays");

    // No composer open: nothing of a draft is asked.
    pump.send(&mut window, Message::Composer(Msg::Close));
    pump.settle(&mut window, Duration::from_millis(300)).await;
    let Link::Up(connection) = window.link() else {
        panic!("not linked");
    };
    let connection = connection.clone();
    let before = fake.drafts().len();
    pump.send(&mut window, Message::Link(LinkEvent::Connected(connection)));
    pump.settle(&mut window, Duration::from_millis(300)).await;
    assert_eq!(fake.drafts().len(), before);
}

#[tokio::test]
async fn closing_the_window_saves_the_draft_first() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    pump.send(
        &mut window,
        Message::Composer(Msg::Edit(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('B'),
        ))),
    );
    pump.settle(&mut window, Duration::from_millis(1300)).await;
    // A letter, its save still waiting for the pace.
    pump.send(
        &mut window,
        Message::Composer(Msg::Edit(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('o'),
        ))),
    );
    let before = fake.drafts().len();
    let close = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Close))));
    assert!(runs_to_its_end(&mut pump, &mut window, close).await);
    let after: Vec<Request> = fake.drafts()[before..]
        .iter()
        .map(|(_, r)| r.clone())
        .collect();
    match &after[..] {
        [
            Request::DraftSave { fields, .. },
            Request::DraftClose { .. },
        ] => {
            assert_eq!(fields.text, "Bo");
        }
        other => panic!("before the end: {other:?}"),
    }
    assert!(!window.composer().is_open());

    // The frame's close, nothing open: the window ends at once.
    let before = fake.drafts().len();
    let close = window.update(Message::Close);
    assert!(runs_to_its_end(&mut pump, &mut window, close).await);
    assert_eq!(fake.drafts().len(), before);
}

#[tokio::test]
async fn the_quote_folds_and_unfolds() {
    let bench = Bench::new();
    let (mut window, fake, _link, names) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let lenoir = mail(&names, "inbox-01-");
    let conversation = conversation_of(&window, lenoir).await;
    fake.open_as(reply_all(conversation, lenoir));
    open(
        &mut pump,
        &mut window,
        Open::reply_all(id("travail"), conversation, None),
    )
    .await;
    let folded = "Le jeu. 26 nov., Gérard Lenoir a écrit…";
    assert!(shows(&window, folded));
    assert!(!window.composer().draft().unwrap().quote_open);
    let pressed = clicked(&window, folded);
    apply(&mut pump, &mut window, pressed).await;
    assert!(window.composer().draft().unwrap().quote_open);
    // (French puts a narrow no-break space before its colon.)
    let heading = "Le jeudi 26 novembre à 8:31, Gérard Lenoir a écrit\u{202f}:";
    assert!(shows(&window, heading));
    let quote = window.composer().draft().unwrap().quote.clone().unwrap();
    assert!(quote.text.starts_with("Bonjour Alex,"), "{}", quote.text);
    // The quote is not in the text the draft keeps.
    assert_eq!(window.composer().draft().unwrap().text(), "");
    let pressed = clicked(&window, heading);
    apply(&mut pump, &mut window, pressed).await;
    assert!(shows(&window, folded));
}

#[tokio::test]
async fn files_come_through_the_file_chooser_and_go_with_their_cross() {
    let bench = Bench::new();
    let pdf = bench.sandbox.home().join("devis-portail-v3.pdf");
    std::fs::write(&pdf, b"%PDF-1.4 a quote").unwrap();
    let desktop = Desktop {
        chosen: Some(vec![pdf.clone()]),
        ..Desktop::none()
    };
    let (mut window, fake, _link, _) = world(&bench, desktop).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;

    let pressed = clicked(&window, "Joindre");
    apply(&mut pump, &mut window, pressed).await;
    let attached = fake.drafts().into_iter().find_map(|(_, r)| match r {
        Request::DraftAttach { path, .. } => Some(path),
        _ => None,
    });
    assert_eq!(attached, Some(pdf));
    let files = window.composer().draft().unwrap().attachments.clone();
    assert_eq!(files.len(), 1);
    assert!(shows(&window, "devis-portail-v3.pdf"));

    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::Detach(files[0].id))],
    )
    .await;
    assert!(window.composer().draft().unwrap().attachments.is_empty());
    assert!(asked(&fake).contains(&"detach".to_owned()));
    assert!(!asked(&fake).contains(&"send".to_owned()));
}

#[tokio::test]
async fn escape_closes_and_supprimer_toasts_its_undo() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    // Escape out of a field: the list's key, which closes the composer.
    apply(
        &mut pump,
        &mut window,
        vec![Message::List(owl_window::list::Message::Key(
            owl_window::list::Key::Back,
        ))],
    )
    .await;
    assert!(!window.composer().is_open());
    assert_eq!(asked(&fake), ["open", "close"]);

    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    let pressed = clicked(&window, "Supprimer");
    apply(&mut pump, &mut window, pressed).await;
    assert!(!window.composer().is_open());
    let toast = window.toast().expect("a toast");
    assert_eq!(toast.words, "Brouillon supprimé");
    assert_eq!(toast.undo, [id("travail")]);
    assert_eq!(asked(&fake), ["open", "close", "open", "discard"]);
    apply(
        &mut pump,
        &mut window,
        vec![Message::Triage(owl_window::triage::Msg::Undo)],
    )
    .await;
    assert!(
        fake.gestures()
            .iter()
            .any(|r| matches!(r, Request::Undo { .. }))
    );
}

#[tokio::test]
async fn screen_readers_get_the_composer_s_fields_by_their_names() {
    let bench = Bench::new();
    let (mut window, fake, _link, names) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let lenoir = mail(&names, "inbox-01-");
    let conversation = conversation_of(&window, lenoir).await;
    fake.open_as(reply_all(conversation, lenoir));
    open(
        &mut pump,
        &mut window,
        Open::reply_all(id("travail"), conversation, Some(lenoir)),
    )
    .await;
    let (tree, acts) = window.accessible();
    let node = |key: &str| {
        tree.find(key)
            .unwrap_or_else(|| panic!("no node {key} in:\n{}", tree.dump()))
    };
    use owl_window::a11y::Role;
    assert_eq!(node("composer").name, "Brouillon");
    assert_eq!(node("composer:from").name, "De");
    assert_eq!(node("composer:to").name, "À");
    assert_eq!(node("composer:to:field").role, Role::TextField);
    assert_eq!(node("composer:to:field").name, "Ajouter un destinataire");
    assert_eq!(
        node("composer:to:0").name,
        "Retirer Gérard Lenoir, gerard.lenoir@verrieres-lenoir.example"
    );
    assert_eq!(node("composer:cc").name, "Cc");
    // Cci, empty, waits for « Cc Cci ».
    assert!(tree.find("composer:bcc").is_none());
    assert!(tree.find("composer:cc-bcc").is_some());
    assert_eq!(node("composer:subject").name, "Objet");
    assert_eq!(
        node("composer:subject").value.as_deref(),
        Some("Re: Devis pour la refonte du portail client")
    );
    assert_eq!(node("composer:text").name, "Le message");
    assert_eq!(node("composer:quote").expanded, Some(false));
    // Envoyer, with nothing wrong, is pressed as the pointer would.
    let send = acts
        .on
        .iter()
        .find(|(k, _)| k == "composer:send")
        .map(|(_, m)| m.clone());
    assert!(matches!(send, Some(Message::Composer(Msg::Send))));
}

/// Tab from the widget `from` has, or from the button Tab gave the focus
/// to (`None`), as the window asks it.
async fn tab(pump: &mut Pump, window: &mut Window, from: Option<iced::widget::Id>, back: bool) {
    let tab = Msg::Tab {
        back,
        focused: from,
    };
    apply(pump, window, vec![Message::Composer(tab)]).await;
}

fn at(window: &Window) -> Option<owl_window::composer::Spot> {
    window.composer().draft().and_then(|d| d.focused())
}

/// daily-use.md section 10: "claire@example.com" typed, Tab makes it a
/// chip and goes to Objet; Tab the text; Shift+Tab Objet again; with Cc
/// and Cci shown, À, Cc, Cci, Objet; Tab in the text inserts nothing;
/// past the text, the files' ✕ and the foot's buttons, Enter pressing
/// the one it reached; a focus out of the composer is not its own.
#[tokio::test]
async fn tab_goes_through_the_composer_in_its_order() {
    use owl_window::composer::Spot;

    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    open(&mut pump, &mut window, Open::new(id("travail"))).await;

    let typing = typed(&window, Line::To.id(), "claire@example.com");
    apply(&mut pump, &mut window, typing).await;
    assert_eq!(
        window.composer().draft().unwrap().typing(Line::To),
        "claire@example.com"
    );
    tab(&mut pump, &mut window, Some(Line::To.id()), false).await;
    let draft = window.composer().draft().unwrap();
    assert_eq!(draft.typing(Line::To), "");
    assert_eq!(
        draft
            .recipients(Line::To)
            .iter()
            .map(|p| p.address.as_str())
            .collect::<Vec<_>>(),
        ["claire@example.com"],
        "a chip"
    );
    assert_eq!(at(&window), Some(Spot::Subject));
    tab(&mut pump, &mut window, Some(subject_id()), false).await;
    assert_eq!(at(&window), Some(Spot::Text));
    tab(&mut pump, &mut window, Some(text_id()), true).await;
    assert_eq!(at(&window), Some(Spot::Subject));

    // Cc and Cci shown: À, Cc, Cci, Objet, and back.
    apply(&mut pump, &mut window, vec![Message::Composer(Msg::CcBcc)]).await;
    tab(&mut pump, &mut window, Some(Line::To.id()), false).await;
    assert_eq!(at(&window), Some(Spot::Line(Line::Cc)));
    tab(&mut pump, &mut window, Some(Line::Cc.id()), false).await;
    assert_eq!(at(&window), Some(Spot::Line(Line::Bcc)));
    tab(&mut pump, &mut window, Some(Line::Bcc.id()), false).await;
    assert_eq!(at(&window), Some(Spot::Subject));
    tab(&mut pump, &mut window, Some(subject_id()), true).await;
    assert_eq!(at(&window), Some(Spot::Line(Line::Bcc)));

    // Tab in the text inserts nothing.
    let before = window.composer().draft().unwrap().text();
    let pressed: Vec<Message> = {
        let mut ui = simulator(&window, (1280.0, 800.0));
        ui.click(text_id()).expect("the text");
        // Neither field takes Tab: the window's keys get it.
        assert_eq!(
            ui.tap_key(iced::keyboard::key::Named::Tab),
            iced::event::Status::Ignored
        );
        ui.click(Line::To.id()).expect("À");
        assert_eq!(
            ui.tap_key(iced::keyboard::key::Named::Tab),
            iced::event::Status::Ignored
        );
        ui.into_messages().collect()
    };
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(window.composer().draft().unwrap().text(), before);

    // Past the text: the foot's buttons, then round to À.
    tab(&mut pump, &mut window, Some(text_id()), false).await;
    assert_eq!(at(&window), Some(Spot::Attach));
    for spot in [Spot::Discard, Spot::Close, Spot::Send, Spot::Line(Line::To)] {
        tab(&mut pump, &mut window, None, false).await;
        assert_eq!(at(&window), Some(spot));
    }
    tab(&mut pump, &mut window, Some(Line::To.id()), true).await;
    assert_eq!(at(&window), Some(Spot::Send));
    tab(&mut pump, &mut window, None, true).await;
    assert_eq!(at(&window), Some(Spot::Close));

    // A focus elsewhere (the search's field) is not the composer's.
    tab(
        &mut pump,
        &mut window,
        Some(iced::widget::Id::new("search-field")),
        false,
    )
    .await;
    assert_eq!(at(&window), Some(Spot::Close), "unchanged");

    // Enter on Fermer: the draft kept, the composer closed.
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::PressFocused)],
    )
    .await;
    assert!(!window.composer().is_open());
    assert_eq!(asked(&fake).last().map(String::as_str), Some("close"));
}

/// A new message to Gérard holding `text`, as the background process
/// answers it.
fn to_gerard(text: &str) -> DraftAnswer {
    DraftAnswer {
        fields: DraftFieldsLine {
            to: vec![person(
                "Gérard Lenoir",
                "gerard.lenoir@verrieres-lenoir.example",
            )],
            subject: "Le rapport".to_owned(),
            text: text.to_owned(),
            ..DraftFieldsLine::default()
        },
        ..new_draft(DraftMode::New)
    }
}

#[tokio::test]
async fn cont_05_the_attachment_check_asks_once_then_envoyer_sends() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let ask = owl_words::composer::ATTACHMENT_ASK.get(owl_words::Lang::French);

    // "pièce jointe" in the signature only: no question.
    fake.open_as(to_gerard("Bonjour,\n\n-- \nAlex\nPièce jointe : aucune"));
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    let pressed = clicked(&window, "Envoyer");
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(asked(&fake)[1..], ["save", "send"]);

    // "en PJ" in the text, nothing attached: Envoyer asks, sends nothing.
    fake.open_as(to_gerard("Voir le rapport en PJ.\n\n-- \nAlex"));
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    let before = fake.drafts().len();
    let pressed = clicked(&window, "Envoyer");
    apply(&mut pump, &mut window, pressed).await;
    assert!(shows(&window, ask), "{ask}");
    assert!(shows(&window, "Joindre…"));
    assert!(!asked(&fake)[before..].contains(&"send".to_owned()));
    let spots = window
        .composer()
        .draft()
        .unwrap()
        .spots(owl_words::Lang::French);
    assert!(spots.contains(&owl_window::composer::Spot::AskAttach));

    // Asked once: its Envoyer sends.
    apply(&mut pump, &mut window, vec![Message::Composer(Msg::Send)]).await;
    assert_eq!(asked(&fake)[before..], ["save", "send"]);
    assert!(!window.composer().is_open());
}

#[tokio::test]
async fn cont_05_joindre_from_the_question_and_a_dropped_file_attach() {
    let bench = Bench::new();
    let pdf = bench.sandbox.home().join("rapport.pdf");
    std::fs::write(&pdf, b"%PDF-1.4 a report").unwrap();
    let dropped = bench.sandbox.home().join("annexe.pdf");
    std::fs::write(&dropped, b"%PDF-1.4 an annex").unwrap();
    let desktop = Desktop {
        chosen: Some(vec![pdf.clone()]),
        ..Desktop::none()
    };
    let (mut window, fake, _link, _) = world(&bench, desktop).await;
    let mut pump = Pump::new();
    let ask = owl_words::composer::ATTACHMENT_ASK.get(owl_words::Lang::French);
    let attached = |fake: &FakeDaemon| -> Vec<std::path::PathBuf> {
        fake.drafts()
            .into_iter()
            .filter_map(|(_, r)| match r {
                Request::DraftAttach { path, .. } => Some(path),
                _ => None,
            })
            .collect()
    };

    // No composer open: a file dropped is nobody's.
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::FileDropped(dropped.clone()))],
    )
    .await;
    assert!(fake.drafts().is_empty());

    fake.open_as(to_gerard("Le rapport ci-joint."));
    open(&mut pump, &mut window, Open::new(id("travail"))).await;
    apply(&mut pump, &mut window, vec![Message::Composer(Msg::Send)]).await;
    assert!(shows(&window, ask));
    let pressed = clicked(&window, "Joindre…");
    apply(&mut pump, &mut window, pressed).await;
    assert_eq!(attached(&fake), [pdf]);
    assert!(!shows(&window, ask), "a file attached answers it");

    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::FileDropped(dropped.clone()))],
    )
    .await;
    assert_eq!(attached(&fake)[1..], [dropped]);
    assert_eq!(window.composer().draft().unwrap().attachments.len(), 2);
    assert!(shows(&window, "annexe.pdf"));
    assert!(!asked(&fake).contains(&"send".to_owned()));
}

#[tokio::test]
async fn a_reply_says_why_it_goes_where_it_goes() {
    use owl_types::ReplyWhy;
    let bench = Bench::new();
    let (mut window, fake, _link, names) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let lenoir = mail(&names, "inbox-01-");
    let conversation = conversation_of(&window, lenoir).await;
    fake.open_as(DraftAnswer {
        why: vec![
            ReplyWhy::Bcc {
                to: "Gérard Lenoir".to_owned(),
            },
            ReplyWhy::ReplyTo {
                name: "Gérard Lenoir".to_owned(),
            },
            ReplyWhy::Removed {
                address: "_alex.martin@gmail.com".to_owned(),
            },
            ReplyWhy::ToMe {
                address: "alex@perso.example".to_owned(),
            },
        ],
        ..reply_all(conversation, lenoir)
    });
    open(
        &mut pump,
        &mut window,
        Open::reply_all(id("travail"), conversation, Some(lenoir)),
    )
    .await;
    for words in [
        "Tu étais en copie cachée\u{202f}: la réponse ne va qu’à Gérard Lenoir",
        "Réponse à l’adresse que Gérard Lenoir a demandée (Reply-To)",
        "Ton adresse _alex.martin@gmail.com est retirée de la réponse",
        "La réponse va à ton adresse alex@perso.example",
    ] {
        assert!(shows(&window, words), "{words}");
    }
}

/// De among Travail's addresses (richer-writing.md section 3.2; S43): a
/// reply to a mail written to contact@ leaves from it, "reçu ici" in the
/// menu; ↓ ↵ choose factures@, its name and signature swapped; Échap
/// closes the menu, not the composer; only offered addresses are listed.
#[tokio::test]
async fn de_offers_the_account_s_addresses_and_swaps_the_signature() {
    use owl_window::composer::Key as ComposerKey;
    use owl_window::theme::Scheme;
    use owl_words::Lang;

    use crate::common::{accounts_with, alias_name, linked_in, with_aliases};

    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", "alex.martin@ondine.example");
    let lang = Lang::French;
    let (mut window, fake, _link) = linked_in(
        &bench,
        lang,
        Scheme::Light,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), crate::common::up_to_date())],
        owl_window::clock::Clock::mockup(),
    )
    .await;
    let task = window.update(Message::Link(LinkEvent::Event(Box::new(accounts_with(
        |a| with_aliases(a),
    )))));
    crate::common::run(&mut window, task).await;
    let mut pump = Pump::new();
    let quiet = Duration::from_millis(300);
    let contact = "contact@ondine.example";
    let mut answer = new_draft(owl_types::DraftMode::New);
    answer.from = person(alias_name(contact), contact);
    answer.received = Some(contact.to_owned());
    answer.signature = "Alex Martin".to_owned();
    answer.fields.signed = true;
    fake.open_as(answer);
    pump.send(
        &mut window,
        Message::Composer(Msg::Open(Open::new(id("travail")))),
    );
    pump.settle(&mut window, quiet).await;
    let draft = window.composer().draft().unwrap();
    assert!(draft.picks_address());

    pump.send(&mut window, Message::Composer(Msg::FromMenu));
    pump.settle(&mut window, quiet).await;
    let (tree, _) = window.accessible();
    let from = tree.find("composer:from").expect("De's node");
    assert_eq!(from.name, "Écrire depuis Travail");
    let items: Vec<(&str, bool)> = from
        .children
        .iter()
        .filter(|n| n.key.starts_with("composer:from:"))
        .map(|n| (n.name.as_str(), n.checked == Some(true)))
        .collect();
    assert_eq!(
        items,
        [
            ("Alex Martin, alex.martin@ondine.example", false),
            ("Ondine, studio web, contact@ondine.example, reçu ici", true),
            ("Ondine, facturation, factures@ondine.example", false),
        ],
        "projets@, not offered, is not listed"
    );

    // ↓ then ↵: factures@, asked of the background process.
    pump.send(
        &mut window,
        Message::ComposerKey(ComposerKey::Step { down: true }, None),
    );
    pump.send(&mut window, Message::ComposerKey(ComposerKey::Press, None));
    pump.settle(&mut window, quiet).await;
    let draft = window.composer().draft().unwrap();
    assert_eq!(draft.from.address, "factures@ondine.example");
    assert_eq!(draft.signature, "Ondine, facturation\nOndine, studio web");
    assert!(draft.from_menu.is_none());
    assert!(fake.drafts().iter().any(|(_, r)| matches!(
        r,
        Request::DraftFrom { from, .. } if from == "factures@ondine.example"
    )));

    // Échap closes the menu, the composer stays.
    pump.send(&mut window, Message::Composer(Msg::FromMenu));
    pump.send(&mut window, Message::Composer(Msg::Close));
    pump.settle(&mut window, quiet).await;
    assert!(window.composer().is_open());
    assert!(window.composer().draft().unwrap().from_menu.is_none());
}
