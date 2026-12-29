//! An account's settings (window-reading.md, section 9; S32, S33),
//! through the simulator, against the bench's background process on the
//! mockup's world: each control asks its request and the sheet shows what
//! the daemon then has, the window's colour following; agents' rights and
//! the switch reach an MCP client at its next request; removing keeps a
//! copy readable and searchable that never connects, and erasing takes
//! the folder only at the second step.

use owl_config::{Appearance, Colour, Presence};
use owl_link::{Client, Hello, Speaker};
use owl_store::EntryKind;
use owl_types::{AgentName, AgentsDo, AgentsRead, ConversationId, Gesture, GestureKind};
use owl_window::sheets::settings::{self, At, Part};
use owl_window::sheets::{Msg, ids};
use owl_window::theme::{Accent, Scheme};
use owl_window::{Message, sidebar};
use owl_words::{Lang, settings as words, sheet};

use crate::common::{Bench, id, world_boot};
use crate::driven::{Driven, Recorder, noting_desktop};

const FR: Lang = Lang::French;
const TRAVAIL: &str = "alex.martin@ondine.example";
const PERSO: &str = "alex.martin@example.com";

/// What the settings sheet changes through the background process.
const ASKED: [&str; 8] = [
    "set_account",
    "set_apart_senders",
    "set_agents_rights",
    "set_agents",
    "set_appearance",
    "remove_account",
    "erase_copy",
    "reconnect",
];

/// The world's Travail and Perso seeded, its background process started,
/// the window on Travail through a recorder.
struct Scene {
    bench: Bench,
    w: Driven,
    recorder: Recorder,
    _daemon: owl_bench::Helper,
}

async fn scene() -> Scene {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    bench.seed_world("perso", PERSO);
    let daemon = bench.start_daemon_with(&[]).await;
    let recorder = Recorder::start(
        bench.sandbox.root().join("recorder.sock"),
        bench.paths.socket(),
    );
    let started = bench.sandbox.root().join("started");
    let boot = world_boot(&bench, "travail", FR, noting_desktop(&bench, &started));
    let mut w = Driven::boot(&bench, Some(recorder.socket()), boot);
    // The settings sheet whole on the screen.
    w.size = (1280.0, 2000.0);
    w.until("Travail's inbox", |w| {
        !w.list().listing().entries.is_empty()
    })
    .await;
    Scene {
        bench,
        w,
        recorder,
        _daemon: daemon,
    }
}

fn at(window: &owl_window::Window) -> Option<At> {
    window.sheets().settings().map(settings::Settings::at)
}

fn rights<'a>(window: &'a owl_window::Window, account: &str) -> &'a owl_link::AccountRights {
    window
        .accounts()
        .iter()
        .find(|a| a.id == id(account))
        .unwrap()
}

async fn open_settings(w: &mut Driven, account: &str) {
    w.update(Message::Settings(id(account)));
    w.until("the settings sheet", |w| at(w).is_some()).await;
}

/// The sheet's `part` shown, by a click on its title.
fn show(w: &mut Driven, part: Part) {
    let title = match part {
        Part::Account => words::PART_ACCOUNT,
        Part::Writing => words::PART_WRITING,
        Part::Agents => words::PART_AGENTS,
    };
    w.click(title.get(FR));
    assert_eq!(
        w.window.sheets().settings().map(settings::Settings::part),
        Some(part)
    );
}

/// An agent's MCP connection, as `hocus-owl mcp` makes it.
async fn agent(bench: &Bench) -> Client {
    Client::connect(
        &bench.paths.socket(),
        Hello::new(Speaker::Mcp {
            agent: AgentName::new("secretary").unwrap(),
        }),
    )
    .await
    .unwrap()
}

/// The code an agent's search of Travail is refused with, if it is.
async fn agent_refused(client: &Client) -> Option<String> {
    match client.search("travail", "devis", None, None).await {
        Ok(found) => {
            assert!(found.count.messages > 0, "Travail's devis");
            None
        }
        Err(owl_link::CallError::Answer(problem)) => Some(problem.code),
        Err(e) => panic!("the link: {e}"),
    }
}

#[tokio::test]
async fn each_control_asks_its_request_and_shows_the_answer() {
    let mut s = scene().await;
    let w = &mut s.w;
    // What Travail's gear sends (`sidebar::a_room_s_gear…` presses it).
    w.update(Message::Sidebar(sidebar::Message::Settings(id("travail"))));
    w.until("the settings sheet, Travail's size counted", |w| {
        at(w) == Some(At::Settings) && w.sheets().settings().is_some_and(|s| s.counts().is_some())
    })
    .await;
    // What the world sets apart in Travail, by reason, from its store.
    let counts = *w.window.sheets().settings().unwrap().counts().unwrap();
    assert!(counts.secret > 0 && counts.confidential > 0, "{counts:?}");

    // "Le compte" first. Its colour: the daemon's, and the window follows.
    let green = Colour::try_from("#7BC67E".to_owned()).unwrap();
    w.update(Message::Sheet(Msg::Settings(settings::Msg::Colour(
        green.clone(),
    ))));
    w.until("the window in green", |w| {
        w.look().accent == Accent::of_colour(&green, Scheme::Light)
    })
    .await;
    assert!(
        s.bench
            .config()
            .to_lowercase()
            .contains("colour = \"#7bc67e\"")
    );

    // Its presence.
    w.click(owl_words::account::WINDOW.get(FR));
    w.until("in the window only", |w| {
        rights(w, "travail").settings.as_ref().unwrap().presence == Presence::Window
    })
    .await;

    // "Les agents". A check, then a sender: counted again under the
    // daemon's settings.
    show(w, Part::Agents);
    assert!(w.shows(words::SEE_WHICH.get(FR)));
    w.click(words::SECRETS.get(FR));
    w.until("passwords no longer set apart", |w| {
        !rights(w, "travail")
            .settings
            .as_ref()
            .unwrap()
            .set_apart_secrets
            && w.sheets()
                .settings()
                .and_then(|s| s.counts())
                .is_some_and(|c| c.secret == 0)
    })
    .await;
    w.type_into(ids::sender(), "@Verrieres-Lenoir.example");
    w.click(words::ADD_SENDER.get(FR));
    w.until("Lenoir's mail set apart", |w| {
        w.sheets()
            .settings()
            .and_then(|s| s.counts())
            .is_some_and(|c| c.sender > 0)
    })
    .await;
    assert!(
        w.shows("@verrieres-lenoir.example"),
        "the daemon's spelling"
    );
    // A sender the daemon refuses: its words under the field.
    w.type_into(ids::sender(), "pas une adresse");
    w.click(words::ADD_SENDER.get(FR));
    w.until("the sender refused", |w| {
        w.sheets().settings().and_then(|s| s.refusal()).is_some()
    })
    .await;
    w.update(Message::Sheet(Msg::Settings(settings::Msg::DropSender(
        "@verrieres-lenoir.example".to_owned(),
    ))));
    w.until("the sender taken out", |w| {
        rights(w, "travail")
            .settings
            .as_ref()
            .unwrap()
            .set_apart_senders
            .is_empty()
    })
    .await;

    // What agents read: the set-apart part only with "Tout, sauf…".
    w.click(words::READ_ALL.get(FR));
    w.until("agents read everything", |w| {
        rights(w, "travail").agents_read == AgentsRead::All
    })
    .await;
    assert!(!w.shows(words::SET_APART.get(FR)));
    assert!(s.bench.config().contains("agents-read = \"all\""));

    // The switch, in every account: under each part.
    for part in [Part::Account, Part::Writing, Part::Agents] {
        show(w, part);
        assert!(w.shows(words::ALL_ACCOUNTS.get(FR)));
        assert!(w.shows(words::CUT_ALL.get(FR)), "{part:?}");
    }
    w.click(words::CUT_ALL.get(FR));
    w.until("agents cut off", |w| !w.agents_on()).await;
    assert!(w.shows(words::AGENTS_CUT.get(FR)));
    w.click(words::PLUG_BACK.get(FR));
    w.until("agents back", |w| w.agents_on()).await;
    // "Apparence", beside it: asked too, and the daemon's answer shown
    // (`theme::` follows it to the window's look and the reader).
    w.click(words::DARK.get(FR));
    w.until("the window dark", |w| w.appearance() == Appearance::Dark)
        .await;
    assert!(s.bench.config().contains("appearance = \"dark\""));

    // Its name in "Le compte", the name its mail shows and its signature
    // in "Écrire", each taken as the sheet closes, one after the other.
    show(w, Part::Account);
    w.type_into(ids::account_name(), " Ondine");
    show(w, Part::Writing);
    w.type_into(ids::display_name(), "Alex Martin ");
    w.type_into(ids::signature(), "Alex, Ondine");
    w.click(sheet::CLOSE.get(FR));
    w.until("named, signed, closed", |w| {
        let settings = rights(w, "travail").settings.as_ref().unwrap();
        !w.sheets().is_open()
            && rights(w, "travail").name == "Travail Ondine"
            && settings.display_name == "Alex Martin"
            && settings.signature == "Alex, Ondine"
    })
    .await;
    // Its room says the new name, and its gear too.
    assert!(w.shows("Travail Ondine"));
    let (tree, _) = w.window.accessible();
    assert_eq!(
        tree.find("settings:travail").map(|n| n.name.as_str()),
        Some("Régler Travail Ondine")
    );
    let config = s.bench.config();
    assert!(
        config.contains("display-name = \"Alex Martin\"")
            && config.contains("signature = \"Alex, Ondine\""),
        "{config}"
    );

    assert_eq!(
        s.recorder.asked(&ASKED),
        [
            "set_account",
            "set_account",
            "set_account",
            "set_apart_senders",
            "set_apart_senders",
            "set_apart_senders",
            "set_agents_rights",
            "set_agents",
            "set_agents",
            "set_appearance",
            "set_account",
            "set_account",
            "set_account",
        ]
    );
}

#[tokio::test]
async fn agents_rights_reach_an_mcp_client_at_its_next_request() {
    let mut s = scene().await;
    let secretary = agent(&s.bench).await;
    // The world's Travail: everything but what is set apart.
    assert_eq!(agent_refused(&secretary).await, None);
    let w = &mut s.w;
    open_settings(w, "travail").await;
    show(w, Part::Agents);

    w.click(words::READ_NOTHING.get(FR));
    w.until("closed to agents", |w| {
        rights(w, "travail").agents_read == AgentsRead::Nothing
    })
    .await;
    assert_eq!(agent_refused(&secretary).await.as_deref(), Some("closed"));

    w.click(words::READ_ALL.get(FR));
    w.until("open to agents", |w| {
        rights(w, "travail").agents_read == AgentsRead::All
    })
    .await;
    assert_eq!(agent_refused(&secretary).await, None);

    w.click(words::CUT_ALL.get(FR));
    w.until("agents cut off", |w| !w.agents_on()).await;
    assert_eq!(
        agent_refused(&secretary).await.as_deref(),
        Some("agents_off")
    );
    w.click(words::PLUG_BACK.get(FR));
    w.until("agents back", |w| w.agents_on()).await;
    assert_eq!(agent_refused(&secretary).await, None);
}

/// The code an agent's "Lu" on `conversation` is refused with, if it is.
async fn agent_cannot_tidy(client: &Client, conversation: ConversationId) -> Option<String> {
    let gesture = Gesture::on(GestureKind::MarkRead, vec![conversation]);
    match client.gesture(id("travail"), gesture).await {
        Ok(_) => None,
        Err(owl_link::CallError::Answer(problem)) => Some(problem.code),
        Err(e) => panic!("the link: {e}"),
    }
}

#[tokio::test]
async fn the_do_right_reaches_an_mcp_client_at_its_next_call() {
    let mut s = scene().await;
    let secretary = agent(&s.bench).await;
    let w = &mut s.w;
    let planning = |window: &owl_window::Window| {
        let list = window.list();
        list.listing().entries.iter().find_map(|e| match e.kind {
            EntryKind::Conversation { id, .. } => list
                .row_of(id)
                .is_some_and(|r| r.subject.starts_with("Planning de décembre"))
                .then_some(id),
            EntryKind::Fold(_) => None,
        })
    };
    w.until("Sophie's planning", |w| planning(w).is_some())
        .await;
    let planning = planning(&w.window).unwrap();
    // A new account's: reading only.
    assert_eq!(
        agent_cannot_tidy(&secretary, planning).await.as_deref(),
        Some("not_allowed")
    );
    open_settings(w, "travail").await;
    // By its node, not its word: the list behind the sheet says "Ranger"
    // too, the gesture's one name.
    assert!(
        w.window.accessible().0.find("settings:archive").is_none(),
        "Gmail archives by itself"
    );
    show(w, Part::Agents);
    assert!(w.shows(words::AGENTS_DO.get(FR)));
    assert!(w.shows(words::NEVER.get(FR)));

    w.click(words::DO_TIDY.get(FR));
    w.until("agents may tidy", |w| {
        rights(w, "travail").agents_do == AgentsDo::Tidy
    })
    .await;
    assert!(s.bench.config().contains("agents-do = \"tidy\""));
    assert_eq!(agent_cannot_tidy(&secretary, planning).await, None);

    w.click(words::DO_READ.get(FR));
    w.until("agents read only", |w| {
        rights(w, "travail").agents_do == AgentsDo::Read
    })
    .await;
    assert_eq!(
        agent_cannot_tidy(&secretary, planning).await.as_deref(),
        Some("not_allowed")
    );

    // Drafts, between the two: an agent prepares one, and still cannot
    // tidy.
    w.click(words::DO_DRAFTS.get(FR));
    w.until("agents may prepare drafts", |w| {
        rights(w, "travail").agents_do == AgentsDo::Drafts
    })
    .await;
    assert!(s.bench.config().contains("agents-do = \"drafts\""));
    assert_eq!(
        agent_cannot_tidy(&secretary, planning).await.as_deref(),
        Some("not_allowed")
    );
    let prepared = secretary
        .call(owl_link::Request::Draft(
            owl_link::DraftRequest::CreateDraft {
                account: id("travail"),
                conversation: None,
                reply_all: false,
                to: vec!["sophie@example.com".to_owned()],
                cc: Vec::new(),
                subject: Some("Planning".to_owned()),
                text: "Bonjour Sophie,".to_owned(),
                attachments: Vec::new(),
            },
        ))
        .await;
    assert!(prepared.is_ok(), "{prepared:?}");

    // Closed to agents: nothing of what they may do.
    w.click(words::READ_NOTHING.get(FR));
    w.until("closed to agents", |w| {
        rights(w, "travail").agents_read == AgentsRead::Nothing
    })
    .await;
    assert!(!w.shows(words::AGENTS_DO.get(FR)));
    assert!(!w.shows(words::NEVER.get(FR)));
    assert_eq!(
        s.recorder.requests("set_account").len(),
        3,
        "one request a choice"
    );
    w.click(sheet::CLOSE.get(FR));

    // Léo, on its school's server: where Ranger puts its mail, none
    // listed yet, so the one the first Ranger creates.
    open_settings(w, "leo").await;
    w.until("Léo's archive folder", |w| {
        crate::driven::shows(w, &words::archive_in(FR, "Archives"))
    })
    .await;
}

/// "Tous les comptes" and "Fermer" are pinned at the sheet's foot (section
/// 9, #247): in the window as it opens, "Les agents" is taller than what
/// is left for it and scrolls alone, under the parts' titles; the block
/// is on the screen at its top and at its end, as under each part.
#[tokio::test]
async fn the_block_for_every_account_stays_on_the_screen() {
    const WINDOW: (f32, f32) = (1280.0, 800.0);
    /// Whether `words` are drawn, in the window.
    fn seen(ui: &mut iced_test::Simulator<'_, Message>, words: &str) -> bool {
        ui.find(words)
            .unwrap_or_else(|e| panic!("no \"{words}\": {e}"))
            .visible_bounds()
            .is_some_and(|b| b.y >= 0.0 && b.y + b.height <= WINDOW.1)
    }
    let pinned = [
        words::ALL_ACCOUNTS.get(FR),
        words::CUT_ALL.get(FR),
        sheet::CLOSE.get(FR),
    ];

    let mut s = scene().await;
    let w = &mut s.w;
    open_settings(w, "travail").await;
    w.until("what Travail sets apart, counted", |w| {
        w.sheets().settings().is_some_and(|s| s.counts().is_some())
    })
    .await;
    for part in [Part::Account, Part::Writing, Part::Agents] {
        show(w, part);
        let mut ui = crate::common::simulator(&w.window, WINDOW);
        for words in pinned {
            assert!(seen(&mut ui, words), "{words}, under {part:?}");
        }
    }

    // "Les agents", at its top: its end is under what the window shows.
    let mut ui = crate::common::simulator(&w.window, WINDOW);
    let (first, last) = (words::READ_ALL.get(FR), words::SEE_WHICH.get(FR));
    assert!(seen(&mut ui, first));
    assert!(!seen(&mut ui, last));
    // The wheel, over the part: it scrolls to its end, alone.
    ui.point_at(iced::Point::new(640.0, 400.0));
    let _ = ui.simulate([iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -2000.0 },
    })]);
    assert!(!seen(&mut ui, first));
    assert!(seen(&mut ui, last));
    for words in pinned.into_iter().chain([words::PART_ACCOUNT.get(FR)]) {
        assert!(seen(&mut ui, words), "{words}, the part scrolled");
    }
}

#[tokio::test]
async fn a_kept_copy_stays_readable_and_erasing_waits_for_its_second_step() {
    let mut s = scene().await;
    let travail = s.bench.store_dir("travail");
    let perso = s.bench.store_dir("perso");
    let w = &mut s.w;

    // Removing asks nothing before its second step's button.
    open_settings(w, "travail").await;
    w.click(words::REMOVE_BUTTON.get(FR));
    assert_eq!(at(&w.window), Some(At::Remove { keep: true }));
    assert!(w.shows(&words::remove_title(FR, "Travail")));
    w.click(sheet::CANCEL.get(FR));
    assert_eq!(at(&w.window), Some(At::Settings));
    w.click(words::REMOVE_BUTTON.get(FR));
    assert!(s.recorder.requests("remove_account").is_empty());

    // Kept: read-only, never connected, readable and searchable.
    w.click(&words::remove_go(FR, "Travail"));
    w.until("Travail kept, Perso shown", |w| {
        !w.sheets().is_open()
            && rights(w, "travail").settings.as_ref().unwrap().kept
            && w.current() == Some(&id("perso"))
    })
    .await;
    assert!(s.bench.config().contains("kept = true"));
    assert!(travail.join("store.sqlite").is_file());
    assert!(w.shows(owl_words::sidebar::KEPT.get(FR)));
    w.update(Message::Sidebar(sidebar::Message::Room(id("travail"))));
    w.until("the kept copy's inbox", |w| {
        w.current() == Some(&id("travail")) && !w.list().listing().entries.is_empty()
    })
    .await;
    let user = Client::connect(&s.bench.paths.socket(), Hello::new(Speaker::Window))
        .await
        .unwrap();
    let found = user.search("travail", "devis", None, None).await.unwrap();
    assert!(found.count.messages > 0, "searchable");
    let status = user.status().await.unwrap();
    let kept = status.accounts.iter().find(|a| a.id == id("travail"));
    assert_eq!(kept.map(|a| a.state.as_str()), Some("kept"));
    assert!(kept.unwrap().sync.is_none(), "never connected");

    // Its own sheet; erasing asks at its second step only.
    open_settings(w, "travail").await;
    assert_eq!(at(&w.window), Some(At::Kept));
    w.click(words::ERASE_COPY.get(FR));
    assert_eq!(at(&w.window), Some(At::Erase));
    assert!(travail.is_dir());
    assert!(s.recorder.requests("erase_copy").is_empty());
    w.click(words::ERASE_COPY.get(FR));
    w.until("Travail's copy erased", |w| {
        !w.sheets().is_open() && !w.accounts().iter().any(|a| a.id == id("travail"))
    })
    .await;
    assert!(!travail.exists());
    assert!(perso.is_dir(), "that folder alone");

    // Removed with its copy erased: at the second step too.
    open_settings(w, "perso").await;
    w.click(words::REMOVE_BUTTON.get(FR));
    w.click(words::ERASE.get(FR));
    assert_eq!(at(&w.window), Some(At::Remove { keep: false }));
    assert!(perso.is_dir());
    w.click(&words::remove_go(FR, "Perso"));
    w.until("Perso removed", |w| {
        !w.sheets().is_open() && !w.accounts().iter().any(|a| a.id == id("perso"))
    })
    .await;
    assert!(!perso.exists());
    assert!(!s.bench.config().contains("perso"));
    assert_eq!(
        s.recorder.asked(&["remove_account", "erase_copy"]),
        ["remove_account", "erase_copy", "remove_account"]
    );
}

/// "Tes adresses" (richer-writing.md section 3; S43): an address at
/// another provider refused in words, nothing asked; one at Travail's
/// domain kept to be checked, and the message that checks it opened from
/// it to Travail's own; its name and signature its own, the account's
/// untouched; "Proposer" off forgets it.
#[tokio::test]
async fn the_account_s_addresses_are_typed_checked_and_signed() {
    use std::sync::Arc;

    use iced::widget::text_editor::{Action, Edit};
    use owl_config::AddressState;
    use owl_window::composer::Line;

    let mut s = scene().await;
    let w = &mut s.w;
    let sheet = |m: settings::Msg| Message::Sheet(Msg::Settings(m));
    let travail = rights(&w.window, "travail").settings.clone().unwrap();
    let aliases = |w: &owl_window::Window| {
        rights(w, "travail")
            .settings
            .as_ref()
            .unwrap()
            .addresses
            .clone()
    };
    open_settings(w, "travail").await;
    show(w, Part::Writing);
    assert!(w.shows(words::ADDRESSES.get(FR)));

    // At another domain Gmail never sent from: refused as typed, in
    // words (a Workspace's other domains, #195); nothing asked.
    w.click(words::ADDRESS_ADD.get(FR));
    w.update(sheet(settings::Msg::NewAddress(
        "devis@autre.example".to_owned(),
    )));
    w.update(sheet(settings::Msg::KeepAddress));
    let refusal = w
        .window
        .sheets()
        .settings()
        .and_then(|s| s.refusal())
        .unwrap_or_default()
        .to_owned();
    assert!(
        refusal.contains("@ondine.example") && refusal.contains("Gmail a déjà envoyé un mail"),
        "{refusal}"
    );
    assert!(s.recorder.asked(&["set_account"]).is_empty());

    // At Travail's domain: kept to be checked, then the message from it.
    let factures = "factures@ondine.example";
    w.update(sheet(settings::Msg::NewAddress(factures.to_owned())));
    w.click(words::ADDRESS_VERIFY.get(FR));
    w.until("the message that checks factures@", |w| {
        w.composer()
            .draft()
            .is_some_and(|d| d.from.address == factures)
    })
    .await;
    assert!(at(&w.window).is_none(), "the sheet closed");
    let to = w
        .window
        .composer()
        .draft()
        .unwrap()
        .recipients(Line::To)
        .to_vec();
    assert!(to.iter().any(|p| p.address == TRAVAIL), "{to:?}");
    let kept = aliases(&w.window);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].state, AddressState::Checking);

    // Its own name and signature, the account's left as they were.
    open_settings(w, "travail").await;
    show(w, Part::Writing);
    w.update(sheet(settings::Msg::PickAddress(factures.to_owned())));
    assert!(w.shows(&words::sig_of(FR, factures)));
    assert!(w.shows(&words::sig_same_as(FR, TRAVAIL)));
    w.update(sheet(settings::Msg::DisplayName(
        "Ondine, facturation".to_owned(),
    )));
    w.update(sheet(settings::Msg::Signature(Action::SelectAll)));
    w.update(sheet(settings::Msg::Signature(Action::Edit(Edit::Paste(
        Arc::new("Ondine, facturation\n01 23 45 67 89".to_owned()),
    )))));
    // Another address picked: what was typed for factures@ is kept.
    w.update(sheet(settings::Msg::PickAddress(TRAVAIL.to_owned())));
    w.until("factures@'s name and signature kept", |w| {
        aliases(w).first().is_some_and(|a| {
            a.name == "Ondine, facturation" && a.signature == "Ondine, facturation\n01 23 45 67 89"
        })
    })
    .await;
    let now = rights(&w.window, "travail").settings.clone().unwrap();
    assert_eq!(
        (now.display_name, now.signature),
        (travail.display_name, travail.signature)
    );

    // "Proposer" off: forgotten.
    w.update(sheet(settings::Msg::Propose(factures.to_owned(), false)));
    w.until("factures@ forgotten", |w| aliases(w).is_empty())
        .await;
}
