//! `mailto:` links (daily-use.md, section 6): one in a mail opens a new
//! message from the mail's account, "Écrire à …" said first, a deceptive
//! one asking before; one from the desktop (`show {mailto}`, `--mailto`)
//! opens from the account shown, De a choice until a key is typed, another
//! account taking the same link and the untouched draft discarded; what a
//! link asked and did not get said by kind; one that does not decode
//! refused whole.

use std::time::Duration;

use owl_link::{DraftRequest, Event, Request};
use owl_store::Audience;
use owl_types::{AccountId, ConversationId, DraftMode, LocalId};
use owl_window::composer::{Msg, Sender};
use owl_window::desktop::Desktop;
use owl_window::link::LinkEvent;
use owl_window::list::{self, Spot};
use owl_window::reader::{Key, Msg as ReaderMsg};
use owl_window::{Message, Restart, Window};
use owl_words::{Lang, composer as words, reader as said};

use crate::common::{Bench, FakeDaemon, Linked, id, linked, put_mail, run, up_to_date, world_boot};
use crate::composer::{Pump, apply, shows};
use crate::driven::Driven;
use crate::reader::{reader_desktop, settled};

const FR: Lang = Lang::French;
const TRAVAIL: &str = "alex.martin@ondine.example";
/// The club's link, as the desktop hands it.
const LINK: &str = "mailto:secretariat@cvlac.example?subject=Pouvoir%20AG&body=Je%20donne%20pouvoir\
                    &bcc=bureau@cvlac.example";
/// The fixture's links, in the mail's order.
const HONEST: &str = "mailto:inscriptions@regates-du-lac.example?subject=Inscription&attach=/etc/passwd&in-reply-to=%3Cx@y%3E";
const DECEPTIVE: &str = "mailto:recus@collecte-paiement.example";

/// The `draft_open`s the fake was asked, with their account and link.
fn opened(fake: &FakeDaemon) -> Vec<(AccountId, DraftMode, Option<String>)> {
    fake.drafts()
        .into_iter()
        .filter_map(|(_, r)| match r {
            Request::Draft(DraftRequest::DraftOpen {
                account,
                mode,
                mailto,
                ..
            }) => Some((account, mode, mailto)),
            _ => None,
        })
        .collect()
}

fn discarded(fake: &FakeDaemon) -> Vec<(AccountId, i64)> {
    fake.drafts()
        .into_iter()
        .filter_map(|(_, r)| match r {
            Request::Draft(DraftRequest::DraftDiscard { account, draft }) => {
                Some((account, draft.0))
            }
            _ => None,
        })
        .collect()
}

fn show(mailto: &str) -> Message {
    Message::Link(LinkEvent::Event(Box::new(Event::Show {
        account: None,
        conversation: None,
        message: None,
        activation_token: None,
        sheet: None,
        place: None,
        outbox: None,
        mailto: Some(mailto.to_owned()),
    })))
}

/// What the reader's status line says, as screen readers get it.
fn status(window: &Window) -> String {
    let (tree, _) = window.accessible();
    tree.find("reader:status")
        .map(|n| n.name.clone())
        .unwrap_or_default()
}

async fn conversation_of(window: &Window, message: LocalId) -> ConversationId {
    let store = window.store(&id("travail")).cloned().unwrap();
    store
        .read(move |r| r.briefs(&[message], &Audience::User).unwrap())
        .await
        .unwrap()[0]
        .conversation
}

/// Section 6.2: Travail's mail with three `mailto:` links, read by the
/// reader process. Focused, the first says "Écrire à …"; Enter opens a new
/// message from Travail on it, what it asked and did not get on a line;
/// the deceptive one asks first, "Écrire quand même" writing; one that does
/// not decode says so and opens nothing.
#[tokio::test]
async fn a_mail_s_link_writes_from_its_account_and_a_deceptive_one_asks_first() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let path = owl_bench::fixture_messages("mailto").remove(0);
    let mail = {
        let mut store = bench.writer("travail");
        let raw = std::fs::read(&path).unwrap();
        put_mail(&mut store, TRAVAIL, &raw, 2000, "inbox-26-regate.eml")
    };
    let fake = FakeDaemon::start(&bench, vec![(id("travail"), up_to_date())]);
    let (desktop, _, _) = reader_desktop(&bench);
    let boot = world_boot(&bench, "travail", FR, desktop);
    let socket = bench.paths.socket();
    let mut w = Driven::boot(&bench, Some(&socket), boot);
    w.until("Travail's inbox, linked, and a reader", |w| {
        !w.list().listing().entries.is_empty() && w.reader().pid().is_some()
    })
    .await;
    let conversation = conversation_of(&w.window, mail).await;
    w.update(Message::List(list::Message::Press(Spot::Conversation(
        conversation,
    ))));
    w.until("the mail laid out", move |w| {
        w.reader().shown().is_some_and(|s| {
            s.mails
                .iter()
                .any(|m| m.read.id == mail && settled(&m.body))
        })
    })
    .await;

    // The first link, focused: the status line says whom it writes to.
    w.update(Message::Reader(ReaderMsg::Key(Key::Next)));
    assert_eq!(
        status(&w.window),
        said::write_to(FR, "inscriptions@regates-du-lac.example")
    );
    w.update(Message::List(list::Message::Key(list::Key::Open)));
    w.until("the composer on the link", |w| {
        w.composer().draft().is_some()
    })
    .await;
    assert_eq!(
        opened(&fake),
        [(id("travail"), DraftMode::New, Some(HONEST.to_owned()))]
    );
    let left = words::left_out(FR, "une pièce jointe, d’autres en-têtes".to_owned());
    assert!(w.shows(&left), "\"{left}\" above the text");
    // From the mail's account, De fixed.
    let link = w.window.composer().draft().and_then(|d| d.link()).unwrap();
    assert_eq!(link.sender, Sender::Fixed);
    assert!(w.shows(&words::only_from(FR, "Travail")));
    w.update(Message::Composer(Msg::Close));
    w.until("the composer closed", |w| !w.composer().is_open())
        .await;

    // The deceptive one: the sheet first, then writing all the same.
    w.update(Message::Reader(ReaderMsg::Key(Key::Next)));
    w.update(Message::List(list::Message::Key(list::Key::Open)));
    w.until("the deceptive link's sheet", |w| {
        w.reader().sheet().is_some()
    })
    .await;
    assert_eq!(opened(&fake).len(), 1, "nothing opened before the sheet");
    w.click(said::WRITE_ANYWAY.get(FR));
    w.until("the composer on the deceptive link", |w| {
        w.composer().draft().is_some()
    })
    .await;
    assert_eq!(
        opened(&fake).last(),
        Some(&(id("travail"), DraftMode::New, Some(DECEPTIVE.to_owned())))
    );
    w.update(Message::Composer(Msg::Close));
    w.until("the composer closed", |w| !w.composer().is_open())
        .await;

    // One that does not decode: said, and nothing opens.
    w.update(Message::Reader(ReaderMsg::Key(Key::Next)));
    assert_eq!(status(&w.window), said::MAILTO_MALFORMED.get(FR));
    w.update(Message::List(list::Message::Key(list::Key::Open)));
    tokio::time::sleep(Duration::from_millis(300)).await;
    w.until("nothing more", |_| true).await;
    assert!(!w.window.composer().is_open());
    assert_eq!(opened(&fake).len(), 2);
}

/// Section 6.3: `show {mailto}` to a running window opens a new message
/// from the account shown, De a choice; another account discards the
/// untouched draft and opens the same link there (the window shows it); a
/// key typed fixes De. A link that does not decode: a banner, no draft.
#[tokio::test]
async fn a_desktop_s_link_lets_de_be_chosen_until_a_key_is_typed() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    bench.seed_world("perso", "alex.martin@example.com");
    let states = vec![(id("travail"), up_to_date()), (id("perso"), up_to_date())];
    let (mut window, fake, _link) = linked(&bench, Desktop::none(), states).await;
    let mut pump = Pump::new();
    apply(&mut pump, &mut window, vec![show(LINK)]).await;
    assert_eq!(
        opened(&fake),
        [(id("travail"), DraftMode::New, Some(LINK.to_owned()))]
    );
    let draft = window.composer().draft().expect("the composer opened");
    assert!(draft.link().is_some_and(|l| l.sender == Sender::Choice));
    assert_eq!(draft.subject, "Pouvoir AG");
    assert!(shows(
        &window,
        &words::left_out(FR, "une copie cachée".to_owned())
    ));
    // De: the account's name, a choice, its menu the accounts that send.
    assert!(!shows(&window, &words::only_from(FR, "Travail")));
    let (tree, _) = window.accessible();
    let from = tree.find("composer:from").expect("De's node");
    assert_eq!(from.name, words::from_choice(FR, "Travail"));
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::FromMenu)],
    )
    .await;
    assert!(shows(&window, words::WRITE_FROM.get(FR)));
    let (tree, _) = window.accessible();
    let from = tree.find("composer:from").expect("De's node");
    let choices: Vec<&str> = from.children.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        choices,
        [
            "Travail, alex.martin@ondine.example",
            "Perso, alex.martin@example.com"
        ],
        "Léo, on its school's server, does not send"
    );
    let first = window.composer().draft().map(|d| d.id.0).unwrap();
    // Perso chosen (the menu hangs in an overlay the simulator does not
    // press: its screen readers' node gives the same).
    let (_, acts) = window.accessible();
    let choose = acts
        .on
        .into_iter()
        .find_map(|(key, m)| (key == "composer:from:perso").then_some(m))
        .expect("Perso's choice is pressable");
    assert!(matches!(choose, Message::Composer(Msg::From(_))));
    apply(&mut pump, &mut window, vec![choose]).await;
    assert_eq!(discarded(&fake), [(id("travail"), first)]);
    assert_eq!(
        opened(&fake).last(),
        Some(&(id("perso"), DraftMode::New, Some(LINK.to_owned())))
    );
    assert_eq!(window.current(), Some(&id("perso")));
    let composer = window.composer().get().unwrap();
    assert_eq!(composer.account, id("perso"));
    let draft = window.composer().draft().unwrap();
    assert!(draft.link().is_some_and(|l| l.sender == Sender::Choice));
    assert_eq!(draft.from.address, "alex.martin@example.com");

    // A key typed: De is fixed, the line gone.
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Msg::Subject(
            "Pouvoir AG du 12".to_owned(),
        ))],
    )
    .await;
    assert!(window.composer().draft().unwrap().link().is_none());
    assert!(shows(&window, &words::only_from(FR, "Perso")));
    assert!(!shows(
        &window,
        &words::left_out(FR, "une copie cachée".to_owned())
    ));

    // A link that does not decode: the banner, and nothing asked.
    let asked = opened(&fake).len();
    apply(
        &mut pump,
        &mut window,
        vec![show("mailto:x@y.example?body=%FF")],
    )
    .await;
    assert!(shows(&window, said::MAILTO_MALFORMED.get(FR)));
    assert_eq!(opened(&fake).len(), asked);
}

/// Section 6.3: the window started with `--mailto` opens the composer on
/// it once linked, from the account it shows.
#[tokio::test]
async fn a_window_started_with_a_link_opens_it_once_linked() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let fake = FakeDaemon::start(&bench, vec![(id("travail"), up_to_date())]);
    let boot = owl_window::Boot {
        restart: Restart {
            mailto: Some(LINK.to_owned()),
            ..Restart::default()
        },
        ..world_boot(&bench, "travail", FR, Desktop::none())
    };
    let (mut window, _) = Window::new(boot);
    let mut link = Linked::start(bench.setup());
    let connection = link
        .until(|e| match e {
            LinkEvent::Connected(connection) => Some(connection.clone()),
            _ => None,
        })
        .await;
    let task = window.update(Message::Link(LinkEvent::Connected(connection)));
    run(&mut window, task).await;
    assert_eq!(
        opened(&fake),
        [(id("travail"), DraftMode::New, Some(LINK.to_owned()))]
    );
    assert!(
        window
            .composer()
            .draft()
            .and_then(|d| d.link())
            .is_some_and(|l| l.sender.picks())
    );
}
