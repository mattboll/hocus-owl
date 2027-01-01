//! Calendar invitations in the window (gmail-misses.md section 6.5, the
//! mockup's S61), on the invitations' fixtures with the fake background
//! process: each card's words, in the user's zone and the event's own when
//! it differs; the stale marks; "Ouvrir dans Google Agenda" handing the
//! day's page to the browser on a Gmail account only, never when the
//! sender's authentication failed. Its screenshots, both themes.

use std::fs;
use std::path::Path;

use owl_types::{ConversationId, LocalId};
use owl_window::desktop::Desktop;
use owl_window::list::{self, Spot};
use owl_window::theme::Scheme;
use owl_window::{Message, Window};
use owl_words::Lang;

use crate::common::{
    Bench, FakeDaemon, Linked, id, linked_in, press, put_mail, up_to_date, update,
};
use crate::shots::{scheme_name, shoot, shots};
use crate::unsubscribe::noting;

const TRAVAIL: &str = "alex.martin@ondine.example";
const LEO: &str = "leo.martin@lycee-jean-moulin.example";

/// Gives each calendar part of `raw`, stored as `message`, the events the
/// worker's parser reads in it (what the background process's queue
/// writes); a broken one is left as it is.
fn read_parts(bench: &Bench, account: &str, message: LocalId, raw: &[u8]) {
    let mut store = bench.writer(account);
    for (attachment, part) in store.attachments_of(message).unwrap() {
        let Some((events, words)) = owl_mime::attachment_bytes(raw, &part)
            .as_deref()
            .and_then(owl_extract::calendar::read)
        else {
            continue;
        };
        store
            .set_attachment_read(
                attachment,
                owl_store::TextStatus::Text,
                Some(&words),
                owl_store::Apart::default(),
                &events,
            )
            .unwrap();
    }
}

/// The invitations' fixtures in `account`'s store, their calendar parts
/// read. Their ids by file name.
fn seed(bench: &Bench, account: &str, address: &str) -> Vec<(String, LocalId)> {
    let ids = bench.seed_folder(account, address, "invitations", 500);
    owl_bench::fixture_messages("invitations")
        .into_iter()
        .zip(ids)
        .map(|(path, message)| {
            read_parts(bench, account, message, &fs::read(&path).unwrap());
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, message)
        })
        .collect()
}

/// Outlook's invitation again, under another UID, its sender's
/// authentication failed at Gmail.
fn seed_suspect(bench: &Bench) -> LocalId {
    let raw = fs::read(owl_bench::fixture("invitations").join("inbox-inv-01-outlook.eml")).unwrap();
    let raw = String::from_utf8(raw)
        .unwrap()
        .replace("UID:revue-48@", "UID:revue-48-faux@")
        .replace("<inv-01@", "<inv-01-faux@")
        .replace(
            "Subject: Invitation : Revue",
            "Subject: Invitation : Fausse revue",
        );
    let raw = format!(
        "Authentication-Results: mx.google.com;\r\n       dkim=fail header.i=@ondine.example;\r\n       spf=fail smtp.mailfrom=claire.dumas@ondine.example;\r\n       dmarc=fail (p=NONE) header.from=ondine.example\r\n{raw}"
    );
    let message = {
        let mut store = bench.writer("travail");
        let message = put_mail(&mut store, TRAVAIL, raw.as_bytes(), 600, "inbox-faux");
        owl_sync::threads::thread_new(&mut store).unwrap();
        message
    };
    read_parts(bench, "travail", message, raw.as_bytes());
    message
}

fn by_name(ids: &[(String, LocalId)], prefix: &str) -> LocalId {
    ids.iter()
        .find(|(name, _)| name.starts_with(prefix))
        .map(|(_, id)| *id)
        .unwrap_or_else(|| panic!("no fixture {prefix}"))
}

async fn window_in(
    bench: &Bench,
    lang: Lang,
    scheme: Scheme,
    desktop: Desktop,
) -> (Window, FakeDaemon, Linked) {
    linked_in(
        bench,
        lang,
        scheme,
        desktop,
        vec![(id("travail"), up_to_date()), (id("leo"), up_to_date())],
        owl_window::clock::Clock::mockup(),
    )
    .await
}

/// Opens the conversation whose newest mail is `message`.
async fn open(window: &mut Window, message: LocalId) {
    let conversation: ConversationId = crate::common::conversations(window)
        .into_iter()
        .find(|c| {
            window
                .list()
                .row_of(*c)
                .is_some_and(|r| r.message == message)
        })
        .unwrap_or_else(|| panic!("no row for {message:?}"));
    update(
        window,
        Message::List(list::Message::Press(Spot::Conversation(conversation))),
    )
    .await;
}

/// What screen readers are told of `message`'s first card: its name, then
/// each part's, by the end of its key (`when`, `place`, `action`…).
fn card(window: &Window, message: LocalId) -> Option<(String, Vec<(String, String)>)> {
    let key = format!("invitation:{}:0", message.0);
    let (tree, _) = window.accessible();
    let node = tree.find(&key)?;
    let parts = node
        .children
        .iter()
        .map(|n| {
            let part = n.key.strip_prefix(&format!("{key}:")).unwrap_or(&n.key);
            (part.to_owned(), n.name.clone())
        })
        .collect();
    Some((node.name.clone(), parts))
}

fn part<'c>(card: &'c (String, Vec<(String, String)>), name: &str) -> Option<&'c str> {
    card.1
        .iter()
        .find(|(p, _)| p == name)
        .map(|(_, words)| words.as_str())
}

#[tokio::test]
async fn each_card_says_its_kind_when_where_who_and_its_marks() {
    let bench = Bench::new();
    bench.configure_world();
    let ids = seed(&bench, "travail", TRAVAIL);
    let (mut window, _fake, _link) =
        window_in(&bench, Lang::French, Scheme::Light, Desktop::none()).await;

    // Outlook's: a Windows zone, Paris's, so no zone added; the call's
    // link apart from the room; everyone but the user counted.
    let outlook = by_name(&ids, "inbox-inv-01");
    open(&mut window, outlook).await;
    let c = card(&window, outlook).expect("Outlook's card");
    assert_eq!(c.0, "Invitation, Revue de sprint 48");
    assert_eq!(part(&c, "when"), Some("jeudi 3 décembre, 14:00 – 15:00"));
    assert_eq!(part(&c, "place"), Some("Salle Rhône"));
    assert_eq!(
        part(&c, "place:link"),
        Some("meet.example.com/kdr-wxyz-pqa")
    );
    assert_eq!(part(&c, "who"), Some("Claire Dumas organise"));
    assert_eq!(part(&c, "guests"), Some("toi et 6 autres"));
    assert_eq!(part(&c, "action"), Some("Ouvrir dans Google Agenda"));
    assert_eq!(part(&c, "save"), Some("Enregistrer le fichier .ics"));
    assert_eq!(part(&c, "answer"), None);
    // "toi et 6 autres" opens the list, each with their answer.
    press(&mut window, "toi et 6 autres").await;
    let c = card(&window, outlook).unwrap();
    assert_eq!(part(&c, "guest:0"), Some("Claire Dumas, oui"));
    assert_eq!(part(&c, "guest:1"), Some("toi, pas de réponse"));
    assert_eq!(part(&c, "guest:3"), Some("Inès Caron, peut-être"));
    assert_eq!(part(&c, "guest:5"), Some("Ninon Roy, non"));
    // The calendar part is not among the attachments: the card saves it.
    assert!(
        window
            .accessible()
            .0
            .all()
            .iter()
            .all(|n| !n.name.contains("calendar"))
    );

    // The update: the old hours struck; its ICS keeps the user's answer.
    let update_id = by_name(&ids, "inbox-inv-03");
    open(&mut window, update_id).await;
    let c = card(&window, update_id).expect("the update's card");
    assert_eq!(c.0, "Mise à jour, Point jeudi");
    assert_eq!(
        part(&c, "when"),
        Some("jeudi 3 décembre, 10:00 – 10:45, avant\u{202f}: 9:30 – 10:15")
    );
    assert_eq!(part(&c, "answer"), Some("Tu as répondu oui"));
    assert_eq!(part(&c, "action"), Some("Ouvrir dans Google Agenda"));

    // The invitation it replaced says so, links to it, offers no answer.
    let first = by_name(&ids, "inbox-inv-02");
    open(&mut window, first).await;
    let c = card(&window, first).expect("the replaced card");
    assert_eq!(c.0, "Invitation, Point jeudi");
    assert_eq!(part(&c, "stale"), Some("Remplacée le 26 nov."));
    assert_eq!(part(&c, "stale:open"), Some("Voir la mise à jour"));
    assert_eq!(part(&c, "answer"), Some("Tu as répondu oui"));
    assert_eq!(part(&c, "action"), None);
    press(&mut window, "Voir la mise à jour").await;
    assert!(card(&window, update_id).is_some(), "the update opened");

    // A cancellation, a reply and a publication: no answer to give.
    let cancel = by_name(&ids, "inbox-inv-04");
    open(&mut window, cancel).await;
    let c = card(&window, cancel).expect("the cancellation's card");
    assert_eq!(c.0, "Annulé, Déjeuner d'équipe");
    assert_eq!(part(&c, "when"), Some("vendredi 4 décembre, 12:30 – 14:00"));
    assert_eq!(part(&c, "place"), Some("Le Comptoir des Canuts, Lyon"));
    assert_eq!(part(&c, "who"), Some("Sophie Garnier organise"));
    // The user alone invited: no list to open.
    assert_eq!(part(&c, "guests"), None);
    assert_eq!(part(&c, "action"), None);

    let reply = by_name(&ids, "inbox-inv-05");
    open(&mut window, reply).await;
    let c = card(&window, reply).expect("the reply's card");
    assert_eq!(
        c.0,
        "Réponse\u{202f}: Gérard Lenoir accepte, Validation des maquettes"
    );
    assert_eq!(part(&c, "who"), None);
    assert_eq!(part(&c, "action"), None);

    // New York's webinar: the user's hours, then New York's.
    let publish = by_name(&ids, "inbox-inv-06");
    open(&mut window, publish).await;
    let c = card(&window, publish).expect("the webinar's card");
    assert_eq!(c.0, "Événement, Webinaire : l'export en 2027");
    assert_eq!(
        part(&c, "when"),
        Some("mardi 8 décembre, 15:00 – 16:00 · 9:00 – 10:00 à New York")
    );
    assert_eq!(part(&c, "action"), None);

    // A weekly rule, in words; one card for its moved instance too.
    let weekly = by_name(&ids, "inbox-inv-07");
    open(&mut window, weekly).await;
    let c = card(&window, weekly).expect("the weekly card");
    assert_eq!(part(&c, "when"), Some("mardi 1 décembre, 9:15 – 9:30"));
    assert_eq!(
        part(&c, "rule"),
        Some("Chaque semaine, le mardi, jeudi, jusqu’au 30 janv. 2027")
    );
    let second = format!("invitation:{}:1", weekly.0);
    assert!(window.accessible().0.find(&second).is_none());

    // Two whole days.
    let all_day = by_name(&ids, "inbox-inv-08");
    open(&mut window, all_day).await;
    let c = card(&window, all_day).expect("the all-day card");
    assert_eq!(
        part(&c, "when"),
        Some("lundi 14 décembre – mardi 15 décembre")
    );

    // A broken ICS: no card.
    let broken = by_name(&ids, "inbox-inv-09");
    open(&mut window, broken).await;
    assert!(card(&window, broken).is_none());
}

#[tokio::test]
async fn in_english_and_another_zone() {
    let bench = Bench::new();
    bench.configure_world();
    let ids = seed(&bench, "travail", TRAVAIL);
    let (mut window, _fake, _link) =
        window_in(&bench, Lang::English, Scheme::Light, Desktop::none()).await;
    let publish = by_name(&ids, "inbox-inv-06");
    open(&mut window, publish).await;
    let c = card(&window, publish).expect("the webinar's card");
    assert_eq!(
        part(&c, "when"),
        Some("Tuesday, December 8, 15:00 – 16:00 · 9:00 – 10:00 in New York")
    );
}

#[tokio::test]
async fn google_agenda_opens_the_day_on_gmail_only_and_not_for_a_suspect_sender() {
    let bench = Bench::new();
    bench.configure_world();
    let ids = seed(&bench, "travail", TRAVAIL);
    let suspect = seed_suspect(&bench);
    let leo = seed(&bench, "leo", LEO);
    let noted = bench.store_dir("travail").with_file_name("pages");
    let (mut window, _fake, _link) =
        window_in(&bench, Lang::French, Scheme::Light, noting(&noted)).await;

    // Gmail's Travail: the event's day, in this account.
    let outlook = by_name(&ids, "inbox-inv-01");
    open(&mut window, outlook).await;
    press(&mut window, "Ouvrir dans Google Agenda").await;
    let page = "https://calendar.google.com/calendar/r/day/2026/12/3?authuser=alex.martin%40ondine.example";
    wait_noted(&noted, page).await;

    // Its sender failed its checks: no button, a word why.
    open(&mut window, suspect).await;
    let c = card(&window, suspect).expect("the suspect's card");
    assert_eq!(part(&c, "action"), None);
    assert_eq!(part(&c, "note"), Some("Vérifie l’expéditeur d’abord"));

    // Léo's school server: the facts only.
    update(
        &mut window,
        Message::Sidebar(owl_window::sidebar::Message::Room(id("leo"))),
    )
    .await;
    let theirs = by_name(&leo, "inbox-inv-01");
    open(&mut window, theirs).await;
    let c = card(&window, theirs).expect("Léo's card");
    assert_eq!(c.0, "Invitation, Revue de sprint 48");
    assert_eq!(part(&c, "action"), None);
    assert_eq!(part(&c, "note"), None);
    assert_eq!(
        fs::read_to_string(&noted).unwrap().lines().count(),
        1,
        "one page opened"
    );
}

async fn wait_noted(noted: &Path, page: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !fs::read_to_string(noted).is_ok_and(|n| n.contains(page)) {
        assert!(
            std::time::Instant::now() < deadline,
            "the browser was not given {page}: {:?}",
            fs::read_to_string(noted)
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// S61's states, light and dark: the invitation and who comes, the update
/// and the one it replaced, the cancellation, a reply.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn the_invitation_states() {
    let dir = shots();
    let size = (1280.0, 800.0);
    let bench = Bench::new();
    bench.configure_world();
    let ids = seed(&bench, "travail", TRAVAIL);
    for scheme in [Scheme::Light, Scheme::Dark] {
        let suffix = scheme_name(scheme);
        let (mut window, _fake, _link) =
            window_in(&bench, Lang::French, scheme, Desktop::none()).await;
        let look = window.look();
        let outlook = by_name(&ids, "inbox-inv-01");
        open(&mut window, outlook).await;
        shoot(
            &dir,
            &format!("s61-invitation-{suffix}"),
            size,
            look,
            window.view(),
        );
        press(&mut window, "toi et 6 autres").await;
        shoot(
            &dir,
            &format!("s61-who-{suffix}"),
            size,
            look,
            window.view(),
        );
        for (prefix, name) in [
            ("inbox-inv-03", "update"),
            ("inbox-inv-02", "replaced"),
            ("inbox-inv-04", "cancel"),
            ("inbox-inv-05", "reply"),
            ("inbox-inv-06", "publish"),
            ("inbox-inv-07", "weekly"),
            ("inbox-inv-08", "all-day"),
        ] {
            open(&mut window, by_name(&ids, prefix)).await;
            shoot(
                &dir,
                &format!("s61-{name}-{suffix}"),
                size,
                look,
                window.view(),
            );
        }
    }
}
