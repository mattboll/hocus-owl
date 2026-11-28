//! Writing's places and entry points (writing.md, sections 6, 8 and 14),
//! through iced's simulator over the world's seeded Travail and a fake
//! background process: Nouveau message and its key, the reader's foot
//! (Répondre, Répondre à tous, Transférer), Brouillons and a row's
//! "brouillon en cours", the outbox's bar through every state with its
//! buttons, `z` during the hold, Boîte d'envoi, "Ta réponse · <état>" and
//! the banner's count. Each control's requests, in order; nothing is sent
//! but on Envoyer.

use std::time::{Duration, Instant};

use owl_link::{Event, OutboxAction, OutboxEvent, Request};
use owl_store::{Audience, DraftFields, NewDraft, Pace, Rights, Who};
use owl_types::{AccountId, AgentsDo, ConversationId, DraftId, DraftMode, LocalId, OutboxState};
use owl_window::composer::Msg;
use owl_window::desktop::Desktop;
use owl_window::link::LinkEvent;
use owl_window::list::{self, Place, Spot};
use owl_window::{Message, Window, Write};

use crate::common::{Bench, FakeDaemon, Linked, id, up_to_date};
use crate::composer::{
    Pump, apply, asked, clicked, conversation_of, mail, reply_all, shows, world,
};

const TRAVAIL: &str = "alex.martin@ondine.example";
const QUIET: Duration = Duration::from_millis(300);

/// The composer's and the outbox's requests: what each opening named.
pub fn opened(fake: &FakeDaemon) -> Vec<(DraftMode, Option<ConversationId>, Option<DraftId>)> {
    fake.drafts()
        .into_iter()
        .filter_map(|(_, r)| match r {
            Request::DraftOpen {
                mode,
                conversation,
                draft,
                ..
            } => Some((mode, conversation, draft)),
            _ => None,
        })
        .collect()
}

/// The `outbox` requests asked, in order.
pub fn outbox_asked(fake: &FakeDaemon) -> Vec<(i64, OutboxAction)> {
    fake.drafts()
        .into_iter()
        .filter_map(|(_, r)| match r {
            Request::Outbox { entry, action, .. } => Some((entry.0, action)),
            _ => None,
        })
        .collect()
}

async fn send(pump: &mut Pump, window: &mut Window, message: Message) {
    apply(pump, window, vec![message]).await;
}

async fn press(pump: &mut Pump, window: &mut Window, words: &str) {
    let pressed = clicked(window, words);
    apply(pump, window, pressed).await;
}

/// An entry of Travail's outbox moved, as the background process tells.
pub fn moved(entry: i64, state: OutboxState, words: Option<&str>) -> Message {
    Message::Link(LinkEvent::Event(Box::new(Event::Outbox(Box::new(
        OutboxEvent {
            account: id("travail"),
            entry,
            draft: entry * 10,
            state,
            hold_ms: (state == OutboxState::Held).then_some(10_000),
            words: words.map(str::to_owned),
            sent_copy: None,
        },
    )))))
}

pub fn tick(at: Instant) -> Message {
    Message::Sending(owl_window::sending::Msg::Tick(at))
}

#[tokio::test]
async fn nouveau_message_and_c_open_a_new_message_from_the_account_shown() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();

    press(&mut pump, &mut window, "Nouveau message").await;
    assert!(shows(&window, "Nouveau message · Travail"));
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    send(&mut pump, &mut window, Message::Write(Write::New)).await;
    assert_eq!(
        opened(&fake),
        [(DraftMode::New, None, None), (DraftMode::New, None, None)]
    );
    let opens: Vec<AccountId> = fake
        .drafts()
        .into_iter()
        .filter_map(|(_, r)| match r {
            Request::DraftOpen { account, .. } => Some(account),
            _ => None,
        })
        .collect();
    assert_eq!(opens, [id("travail"), id("travail")]);
    assert_eq!(asked(&fake), ["open", "close", "open"]);
}

#[tokio::test]
async fn the_reader_s_buttons_and_keys_open_their_answers() {
    let bench = Bench::new();
    let (mut window, fake, _link, names) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let lenoir = mail(&names, "inbox-01-");
    let conversation = conversation_of(&window, lenoir).await;
    send(
        &mut pump,
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(conversation))),
    )
    .await;
    // At the foot: Gérard wrote to Alex and Claire, so Répondre à tous.
    for words in ["Répondre", "Répondre à tous", "Transférer"] {
        assert!(shows(&window, words), "{words}");
    }
    assert!(!shows(&window, "Texte brut"), "its key alone");

    press(&mut pump, &mut window, "Répondre").await;
    assert!(
        !shows(&window, "Répondre à tous"),
        "the foot hides while the composer is open"
    );
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    press(&mut pump, &mut window, "Répondre à tous").await;
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    press(&mut pump, &mut window, "Transférer").await;
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    // Their keys: `f`, `r`, `a` (no star before it).
    send(&mut pump, &mut window, Message::Write(Write::Forward)).await;
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    send(&mut pump, &mut window, Message::Write(Write::Reply)).await;
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    send(
        &mut pump,
        &mut window,
        Message::Triage(owl_window::triage::Msg::Key(owl_window::triage::Key::All)),
    )
    .await;
    let c = Some(conversation);
    assert_eq!(
        opened(&fake),
        [
            (DraftMode::Reply, c, None),
            (DraftMode::ReplyAll, c, None),
            (DraftMode::Forward, c, None),
            (DraftMode::Forward, c, None),
            (DraftMode::Reply, c, None),
            (DraftMode::ReplyAll, c, None),
        ]
    );
    assert!(!asked(&fake).contains(&"send".to_owned()));
}

/// Travail's world with two drafts kept: a new message, empty, and a reply
/// to Gérard in his conversation. Their ids, and the conversation.
pub async fn with_drafts(
    bench: &Bench,
    lang: owl_words::Lang,
    scheme: owl_window::theme::Scheme,
) -> (Window, FakeDaemon, Linked, DraftId, DraftId, ConversationId) {
    bench.configure_world();
    let ids = bench.seed_world("travail", TRAVAIL);
    let names: Vec<(String, LocalId)> = owl_bench::fixture_messages("world/travail")
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .zip(ids)
        .collect();
    let lenoir = mail(&names, "inbox-01-");
    let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    let conversation = reader.briefs(&[lenoir], &Audience::User).unwrap()[0].conversation;
    drop(reader);
    let mut store = bench.writer("travail");
    let rights = Rights {
        account: "Travail",
        agents_on: false,
        agents_do: AgentsDo::Read,
        agents_read: &Audience::User,
    };
    let me = owl_store::Person {
        name: None,
        address: TRAVAIL.to_owned(),
    };
    let mut create = |draft: NewDraft| {
        store
            .create_draft(
                &Who::user(),
                &draft,
                &rights,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap()
            .draft
    };
    let new = create(NewDraft {
        mode: DraftMode::New,
        conversation: None,
        answered: None,
        from: me.clone(),
        fields: DraftFields::default(),
        in_reply_to: None,
        references: Vec::new(),
    });
    let reply = create(NewDraft {
        mode: DraftMode::Reply,
        conversation: Some(conversation),
        answered: Some(lenoir),
        from: me,
        fields: DraftFields {
            to: vec![owl_store::Person {
                name: Some("Gérard Lenoir".to_owned()),
                address: "gerard.lenoir@verrieres-lenoir.example".to_owned(),
            }],
            subject: "Re: Devis pour la refonte du portail client".to_owned(),
            text: "Bonjour Gérard,\n\nMerci pour".to_owned(),
            ..DraftFields::default()
        },
        in_reply_to: None,
        references: Vec::new(),
    });
    drop(store);
    let (window, fake, link) = crate::common::linked_in(
        bench,
        lang,
        scheme,
        Desktop::none(),
        vec![(id("travail"), up_to_date())],
        owl_window::clock::Clock::mockup(),
    )
    .await;
    (window, fake, link, new, reply, conversation)
}

#[tokio::test]
async fn brouillons_lists_the_drafts_here_and_each_row_opens_its_own() {
    let bench = Bench::new();
    let (mut window, fake, _link, new, reply, conversation) = with_drafts(
        &bench,
        owl_words::Lang::French,
        owl_window::theme::Scheme::Light,
    )
    .await;
    let mut pump = Pump::new();
    pump.settle(&mut window, QUIET).await;
    assert_eq!(window.sending().draft_count(&id("travail")), 2);

    // The conversation's row: its chip opens the draft, under it.
    assert!(shows(&window, "brouillon en cours"));
    press(&mut pump, &mut window, "brouillon en cours").await;
    assert_eq!(
        window.reader().shown().map(|s| s.conversation),
        Some(conversation)
    );
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;

    press(&mut pump, &mut window, "Brouillons").await;
    assert_eq!(window.list().place(), Place::Drafts);
    for words in [
        "À\u{202F}: personne encore",
        "(sans objet)",
        "nouveau message",
        "À\u{202F}: Gérard Lenoir",
        "Re: Devis pour la refonte du portail client",
        "accroché à sa conversation",
    ] {
        assert!(shows(&window, words), "{words}");
    }
    press(&mut pump, &mut window, "(sans objet)").await;
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    // A reply's: its conversation in the reader, the composer under it.
    send(&mut pump, &mut window, Message::Show(Place::Inbox)).await;
    send(&mut pump, &mut window, Message::Show(Place::Drafts)).await;
    assert!(window.reader().shown().is_none());
    press(
        &mut pump,
        &mut window,
        "Re: Devis pour la refonte du portail client",
    )
    .await;
    assert_eq!(
        window.reader().shown().map(|s| s.conversation),
        Some(conversation)
    );
    assert!(window.composer().is_open());
    assert_eq!(window.list().place(), Place::Drafts, "Brouillons stays");

    let c = Some(conversation);
    assert_eq!(
        opened(&fake),
        [
            (DraftMode::New, c, Some(reply)),
            (DraftMode::New, None, Some(new)),
            (DraftMode::New, c, Some(reply)),
        ]
    );
}

#[tokio::test]
async fn the_outbox_bar_goes_through_every_state_and_its_buttons_ask() {
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();

    // Held: its countdown, Annuler.
    let base = Instant::now();
    send(&mut pump, &mut window, moved(1, OutboxState::Held, None)).await;
    assert!(shows(&window, "Part dans 10 s"));
    assert!(shows(&window, "Annuler"));
    send(
        &mut pump,
        &mut window,
        tick(base + Duration::from_millis(3500)),
    )
    .await;
    assert!(shows(&window, "Part dans 7 s"), "the countdown moves");
    send(&mut pump, &mut window, tick(base + Duration::from_secs(11))).await;
    assert!(
        !shows(&window, "Annuler"),
        "the hold over, nothing to cancel"
    );

    let steps: [(OutboxState, Option<&str>, &[&str]); 8] = [
        (OutboxState::Submitting, None, &["Envoi en cours…"]),
        (
            OutboxState::Queued,
            None,
            &["En attente d’envoi", "Le garder en brouillon"],
        ),
        (
            OutboxState::Deferred,
            Some("451 4.3.0"),
            &["En attente d’envoi", "Le garder en brouillon"],
        ),
        (
            OutboxState::Unknown,
            None,
            &["Envoi incertain\u{202F}: vérification dans Envoyés…"],
        ),
        (
            OutboxState::Checking,
            None,
            &["Envoi incertain\u{202F}: vérification dans Envoyés…"],
        ),
        (
            OutboxState::NotFound,
            None,
            &[
                "Pas trouvé dans Envoyés\u{202F}: il n’est sans doute pas parti",
                "Renvoyer",
                "Garder en brouillon",
            ],
        ),
        (
            OutboxState::Rejected,
            Some("552 5.7.0 refusé"),
            &[
                "Pas parti\u{202F}: Gmail a refusé\u{202F}: 552 5.7.0 refusé",
                "Rouvrir en brouillon",
            ],
        ),
        (OutboxState::Sent, None, &["Envoyé à 8:52"]),
    ];
    for (state, words, shown) in steps {
        send(&mut pump, &mut window, moved(1, state, words)).await;
        for w in shown {
            assert!(shows(&window, w), "{state}: {w}");
        }
    }
    // Sent shows six seconds.
    send(
        &mut pump,
        &mut window,
        tick(Instant::now() + Duration::from_secs(7)),
    )
    .await;
    assert!(!shows(&window, "Envoyé à 8:52"));
    assert!(window.sending().bars().is_empty());

    // Offline, a queued one says why.
    let mut offline = up_to_date();
    offline.state = owl_link::SyncState::Offline;
    send(
        &mut pump,
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Sync {
            account: id("travail"),
            sync: Box::new(offline),
        }))),
    )
    .await;
    send(&mut pump, &mut window, moved(2, OutboxState::Queued, None)).await;
    assert!(shows(&window, "En attente d’envoi\u{202F}: pas de réseau"));

    // Each button asks for its own; Annuler and Rouvrir bring the draft
    // back in its composer.
    press(&mut pump, &mut window, "Le garder en brouillon").await;
    send(
        &mut pump,
        &mut window,
        moved(3, OutboxState::NotFound, None),
    )
    .await;
    press(&mut pump, &mut window, "Renvoyer").await;
    send(
        &mut pump,
        &mut window,
        moved(4, OutboxState::NotFound, None),
    )
    .await;
    press(&mut pump, &mut window, "Garder en brouillon").await;
    send(
        &mut pump,
        &mut window,
        moved(5, OutboxState::Rejected, Some("552")),
    )
    .await;
    press(&mut pump, &mut window, "Rouvrir en brouillon").await;
    send(&mut pump, &mut window, Message::Composer(Msg::Close)).await;
    send(&mut pump, &mut window, moved(6, OutboxState::Held, None)).await;
    press(&mut pump, &mut window, "Annuler").await;
    assert_eq!(
        outbox_asked(&fake),
        [
            (2, OutboxAction::KeepAsDraft),
            (3, OutboxAction::Resend),
            (4, OutboxAction::KeepAsDraft),
            (5, OutboxAction::Reopen),
            (6, OutboxAction::Cancel),
        ]
    );
    assert_eq!(
        opened(&fake),
        [
            (DraftMode::New, None, Some(DraftId(50))),
            (DraftMode::New, None, Some(DraftId(60))),
        ]
    );
    assert_eq!(
        asked(&fake),
        [
            "outbox", "outbox", "outbox", "outbox", "open", "close", "outbox", "open"
        ]
    );
}

#[tokio::test]
async fn three_bars_at_most_the_newest_on_top() {
    let bench = Bench::new();
    let (mut window, _fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    for entry in 1..=4 {
        send(
            &mut pump,
            &mut window,
            moved(entry, OutboxState::Queued, None),
        )
        .await;
    }
    let shown: Vec<i64> = window.sending().bars().iter().map(|b| b.entry).collect();
    assert_eq!(shown, [4, 3, 2]);
}

/// An entry of Léo's outbox (a plain server's, sending through
/// `smtp.lycee-jean-moulin.example:587`) moved.
fn on_leo(
    entry: i64,
    state: OutboxState,
    words: Option<&str>,
    sent_copy: owl_types::SentCopy,
) -> Message {
    Message::Link(LinkEvent::Event(Box::new(Event::Outbox(Box::new(
        OutboxEvent {
            account: id("leo"),
            entry,
            draft: entry * 10,
            state,
            hold_ms: None,
            words: words.map(str::to_owned),
            sent_copy: Some(sent_copy),
        },
    )))))
}

/// A plain account's sends (opening.md section 3.2): where the account
/// appends its own copy, an uncertain send asks at once, naming its server,
/// with Renvoyer and Garder en brouillon; where the server files its own,
/// it is looked for; a copy the server refused is said in its words; a
/// server without TLS is said on what waits.
#[tokio::test]
async fn on_a_plain_server_an_uncertain_send_asks_at_once() {
    use owl_types::SentCopy;
    use owl_words::{Lang, outbox as said};

    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let fr = Lang::French;
    let host = "smtp.lycee-jean-moulin.example";

    send(
        &mut pump,
        &mut window,
        on_leo(1, OutboxState::Unknown, None, SentCopy::Pending),
    )
    .await;
    assert!(shows(&window, &said::unsure_asks(fr, host)));
    assert!(shows(&window, "Renvoyer"));
    assert!(shows(&window, "Garder en brouillon"));
    press(&mut pump, &mut window, "Renvoyer").await;
    send(
        &mut pump,
        &mut window,
        on_leo(2, OutboxState::Unknown, None, SentCopy::Pending),
    )
    .await;
    press(&mut pump, &mut window, "Garder en brouillon").await;
    assert_eq!(
        outbox_asked(&fake),
        [(1, OutboxAction::Resend), (2, OutboxAction::KeepAsDraft)]
    );

    // The server files its own: looked for there first, nothing asked.
    send(
        &mut pump,
        &mut window,
        on_leo(3, OutboxState::Unknown, None, SentCopy::ServerSaves),
    )
    .await;
    assert!(shows(&window, said::UNSURE.get(fr)));
    assert!(!shows(&window, &said::unsure_asks(fr, host)));

    // Sent, its copy refused for now: said in the server's words.
    let refused = "NO [OVERQUOTA] Quota exceeded";
    send(
        &mut pump,
        &mut window,
        on_leo(4, OutboxState::Accepted, Some(refused), SentCopy::Pending),
    )
    .await;
    assert!(shows(&window, &said::copy_pending(fr, refused)));
    assert!(!shows(&window, said::SUBMITTING.get(fr)));

    // A server without TLS: what waits says why.
    let mut troubled = up_to_date();
    troubled.warnings = vec!["smtp_no_tls".to_owned()];
    send(
        &mut pump,
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Sync {
            account: id("leo"),
            sync: Box::new(troubled),
        }))),
    )
    .await;
    send(
        &mut pump,
        &mut window,
        on_leo(5, OutboxState::Queued, None, SentCopy::Pending),
    )
    .await;
    assert!(shows(&window, &said::waiting_no_tls(fr, host)));
}

/// A stuck send's notification clicked (daily-use.md, section 5.3): `show`
/// with Boîte d'envoi and the entry puts its bar first, though older than
/// the three shown.
#[tokio::test]
async fn show_with_an_entry_selects_its_bar_in_boite_d_envoi() {
    let bench = Bench::new();
    let (mut window, _fake, _link, _) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    send(
        &mut pump,
        &mut window,
        moved(1, OutboxState::Rejected, Some("550 5.1.1")),
    )
    .await;
    for entry in 2..=4 {
        send(
            &mut pump,
            &mut window,
            moved(entry, OutboxState::Queued, None),
        )
        .await;
    }
    let shown: Vec<i64> = window.sending().bars().iter().map(|b| b.entry).collect();
    assert_eq!(shown, [4, 3, 2]);
    send(
        &mut pump,
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Show {
            account: Some(id("travail")),
            conversation: None,
            activation_token: None,
            sheet: None,
            place: Some(owl_link::ShowPlace::Outbox),
            outbox: Some(owl_types::OutboxId(1)),
            mailto: None,
        }))),
    )
    .await;
    let shown: Vec<i64> = window.sending().bars().iter().map(|b| b.entry).collect();
    assert_eq!(shown, [1, 4, 3]);
    assert_eq!(window.list().place(), Place::Outbox);
}

/// Envoyer, then `z` in the hold: the send cancelled (not a gesture
/// undone), the draft back in its composer; "Ta réponse" and Boîte
/// d'envoi while it waits, and the banner's count.
#[tokio::test]
async fn z_in_the_hold_cancels_the_send_and_a_waiting_reply_is_said() {
    let bench = Bench::new();
    let (mut window, fake, _link, names) = world(&bench, Desktop::none()).await;
    let mut pump = Pump::new();
    let lenoir = mail(&names, "inbox-01-");
    let conversation = conversation_of(&window, lenoir).await;
    send(
        &mut pump,
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(conversation))),
    )
    .await;
    fake.open_as(reply_all(conversation, lenoir));
    send(&mut pump, &mut window, Message::Write(Write::ReplyAll)).await;
    send(&mut pump, &mut window, Message::Composer(Msg::Send)).await;
    assert!(!window.composer().is_open());
    assert!(shows(&window, "Part dans 10 s"));
    assert!(shows(
        &window,
        "à Gérard Lenoir, Claire Dumas · Re: Devis pour la refonte du portail client"
    ));
    send(
        &mut pump,
        &mut window,
        Message::Triage(owl_window::triage::Msg::Key(owl_window::triage::Key::Undo)),
    )
    .await;
    assert_eq!(outbox_asked(&fake), [(5, OutboxAction::Cancel)]);
    assert!(
        !fake
            .gestures()
            .iter()
            .any(|r| matches!(r, Request::Undo { .. }))
    );
    assert!(
        window.composer().is_open(),
        "the draft back in its composer"
    );
    assert_eq!(asked(&fake), ["open", "save", "send", "outbox", "open"]);

    // Sent again, it waits: its line in the conversation, Boîte d'envoi.
    send(&mut pump, &mut window, Message::Composer(Msg::Send)).await;
    send(&mut pump, &mut window, moved(5, OutboxState::Queued, None)).await;
    assert!(shows(&window, "Ta réponse"));
    assert!(shows(&window, "· en attente d’envoi"));
    assert_eq!(window.sending().waiting(&id("travail")).len(), 1);
    press(&mut pump, &mut window, "Boîte d’envoi").await;
    assert_eq!(window.list().place(), Place::Outbox);
    assert!(shows(&window, "À\u{202F}: Gérard Lenoir, Claire Dumas"));
    assert!(shows(&window, "en attente d’envoi"));

    // Offline: the banner counts it.
    let mut offline = up_to_date();
    offline.state = owl_link::SyncState::Offline;
    offline.since = Some("2026-11-26T07:31:00Z".to_owned());
    send(
        &mut pump,
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Sync {
            account: id("travail"),
            sync: Box::new(offline),
        }))),
    )
    .await;
    assert!(shows(
        &window,
        "1 message attend ici et partira au retour du réseau"
    ));
}
