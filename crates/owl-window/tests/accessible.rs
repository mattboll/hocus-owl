//! The window as screen readers get it (window-reading.md, section 13):
//! the tree's names, roles, positions and live regions for the inbox, a
//! fold, the phishing mail and the sheets, built from the model; a
//! screen reader's click giving the pointer's gesture. Through AT-SPI
//! itself, `atspi::` (ignored, run on purpose).

use owl_window::Message;
use owl_window::a11y::{Act, Node, Role, Tree};
use owl_window::list::{self, Spot};
use owl_window::reader::{Key, Msg};
use owl_window::sheets;
use owl_window::theme::Scheme;
use owl_words::Lang;

use crate::common::{Bench, id, run, simulator, travail_window};
use crate::described::same_controls;
use crate::reader::scene;

const FR: Lang = Lang::French;
const TRAVAIL: &str = "alex.martin@ondine.example";

fn find<'t>(tree: &'t Tree, key: &str) -> &'t Node {
    tree.find(key)
        .unwrap_or_else(|| panic!("no node {key} in:\n{}", tree.dump()))
}

/// The nodes under `node` whose key starts with `prefix`.
fn under<'n>(node: &'n Node, prefix: &str) -> Vec<&'n Node> {
    node.children
        .iter()
        .filter(|c| c.key.starts_with(prefix))
        .collect()
}

#[tokio::test]
async fn the_inbox_and_a_fold_say_their_rows_and_positions() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let mut window = travail_window(&bench, FR, Scheme::Light).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    // The name, in French too; the desktop's title bar says it alone.
    assert_eq!(tree.name, "Hocus Owl, Travail");
    assert_eq!(window.title(), "Hocus Owl");

    let entries = window.list().listing().entries.len();
    let list = find(&tree, "list");
    assert_eq!(list.role, Role::ListBox);
    assert_eq!(
        list.name,
        format!("Boîte de réception, Travail, {entries} conversations")
    );
    let rows = under(list, "row:");
    assert!(!rows.is_empty(), "{}", tree.dump());
    for (n, row) in rows.iter().enumerate() {
        assert_eq!(row.role, Role::Row);
        assert_eq!(row.selected, Some(false));
        assert!(row.acts.contains(&Act::Click));
        let (position, size) = row.set.expect("a row's place");
        assert_eq!(size, entries);
        assert!(position > n, "{}", tree.dump());
    }
    // A row says who, the subject, "non lu", "important", the time: the
    // list's first row is Hélène's unread quote (the mockup's world).
    let unread: Vec<&&Node> = rows
        .iter()
        .filter(|r| r.name.contains(", non lu"))
        .collect();
    assert!(!unread.is_empty(), "{}", tree.dump());
    assert!(
        rows.iter().any(|r| r.name.contains(", important")),
        "{}",
        tree.dump()
    );
    // The account's state, said politely; the search field named by the
    // account it searches.
    let state = find(&tree, "state");
    assert_eq!((state.role, state.polite), (Role::Status, true));
    assert_eq!(state.name, "À jour");
    assert_eq!(
        find(&tree, "search-field").role,
        Role::TextField,
        "{}",
        tree.dump()
    );
    // The rooms, as buttons with their place among them.
    let travail = find(&tree, "room:travail");
    assert_eq!(travail.role, Role::Button);
    assert_eq!(travail.selected, Some(true));
    assert_eq!(travail.set, Some((1, 3)));
    assert!(travail.name.starts_with("Travail, "), "{}", travail.name);

    // A fold: its title, its subject and its mails, closed.
    let fold = *under(list, "fold:").first().expect("a fold in the inbox");
    assert_eq!(fold.expanded, Some(false));
    assert!(fold.name.ends_with(" mails repliés"), "{}", fold.name);
    let source = fold.key.trim_start_matches("fold:").to_owned();
    let (at, _) = fold.set.unwrap();

    // j: the first row selected, the screen reader's focus on it.
    let task = window.update(Message::List(list::Message::Key(list::Key::Next)));
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    // After "Tout cocher", the list's first row.
    let first = find(&tree, "list")
        .children
        .iter()
        .find(|n| n.role == Role::Row)
        .unwrap();
    assert_eq!(first.selected, Some(true));
    assert_eq!(tree.focus.as_deref(), Some(first.key.as_str()));

    // The fold opened: its mails follow it, each with its place in it.
    let task = window.update(Message::List(list::Message::Press(Spot::Fold(
        source.clone(),
    ))));
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let fold = find(&tree, &format!("fold:{source}"));
    assert_eq!(fold.expanded, Some(true));
    assert_eq!(fold.set, Some((at, entries)));
    // Its mails in a group of their own, their places among them.
    let mails = under(find(&tree, &format!("mails:{source}")), "mail:");
    let count = window
        .list()
        .listing()
        .folds
        .iter()
        .find(|f| f.source == source)
        .unwrap()
        .mails
        .len();
    assert_eq!(mails.len(), count.min(mails.len()));
    assert_eq!(mails[0].set, Some((1, count)), "{}", tree.dump());
    assert!(!mails[0].name.is_empty(), "{}", tree.dump());
}

#[tokio::test]
async fn the_phishing_mail_says_both_checks_and_its_links_real_targets() {
    let mut s = scene(false).await;
    let phishing = s.mail("inbox-02-colibri.eml");
    s.open("inbox-02-colibri.eml").await;
    same_controls(&mut s.w.window).await;
    let (tree, _) = s.w.window.accessible();

    // Its row says it is suspect.
    let list = find(&tree, "list");
    assert!(
        list.children.iter().any(
            |r| r.name.contains("Votre colis est en attente de livraison")
                && r.name.contains(", suspect")
        ),
        "{}",
        tree.dump()
    );
    let reader = find(&tree, "reader");
    assert_eq!(
        (reader.role, reader.name.as_str()),
        (Role::Group, "Lecture")
    );
    let subject = find(&tree, "reader:subject");
    assert_eq!(subject.role, Role::Heading);
    assert_eq!(subject.level, Some(1));
    assert_eq!(
        subject.name,
        "Votre colis est en attente de livraison, titre de niveau 1"
    );
    // Both checks, in the box above the mail.
    let suspect = find(&tree, &format!("suspect:{}", phishing.0));
    assert_eq!(suspect.name, "Deux choses vérifiées sur cet ordinateur");
    assert_eq!(suspect.children.len(), 2, "{}", tree.dump());
    assert!(
        suspect.children[0]
            .name
            .contains("Gmail n’a pas pu vérifier cet expéditeur"),
        "{}",
        tree.dump()
    );
    // The message, a group holding the reader's subtree, grafted.
    let message = find(&tree, &format!("message:{}", phishing.0));
    assert_eq!(message.role, Role::Group);
    assert!(message.name.starts_with("Colibri"), "{}", message.name);
    let body = find(&tree, &format!("body:{}", phishing.0));
    let graft = body.graft.expect("the body grafted");
    assert!(body.children.is_empty());
    let subtree = tree
        .subtrees
        .iter()
        .find(|t| t.tree_id == graft)
        .expect("its subtree");
    assert!(
        subtree.tree.is_some(),
        "a subtree's first update says its root"
    );
    let targets: Vec<&str> = subtree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::Link)
        .filter_map(|(_, n)| n.url())
        .collect();
    assert!(
        targets.contains(&"https://colibri-notif.example/track?client=alex.martin"),
        "{targets:?}"
    );

    // Tab: the first link focused, in the subtree; its real target said
    // politely by the status line.
    s.w.update(Message::Reader(Msg::Key(Key::Next)));
    s.w.until("a link focused", |w| w.reader().link_focused())
        .await;
    same_controls(&mut s.w.window).await;
    let (tree, _) = s.w.window.accessible();
    assert_eq!(tree.focus.as_deref(), Some(body.key.as_str()));
    let subtree = tree.subtrees.iter().find(|t| t.tree_id == graft).unwrap();
    let focused = subtree
        .nodes
        .iter()
        .find(|(id, _)| *id == subtree.focus)
        .map(|(_, n)| n)
        .unwrap();
    assert_eq!(focused.role(), accesskit::Role::Link);
    let status = find(&tree, "reader:status");
    assert_eq!((status.role, status.polite), (Role::Status, true));
    assert_eq!(Some(status.name.as_str()), focused.url());
}

/// An account's settings for a screen reader (section 4): a button after
/// each room, in the order it reads them, there whether its gear shows or
/// not; pressed, its account's sheet, the account shown left as it was.
#[tokio::test]
async fn each_room_is_followed_by_its_settings_button() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    bench.seed_world("perso", "alex.martin@example.com");
    let mut window = travail_window(&bench, FR, Scheme::Light).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let side = find(&tree, "sidebar");
    let keys: Vec<&str> = side.children.iter().map(|n| n.key.as_str()).collect();
    let rooms = under(side, "room:");
    assert_eq!(rooms.len(), 3, "{}", tree.dump());
    for room in rooms {
        let account = room.key.trim_start_matches("room:");
        let at = keys.iter().position(|k| *k == room.key).unwrap();
        assert_eq!(keys[at + 1], format!("settings:{account}"), "{keys:?}");
    }
    // No gear shows on Perso, which is not the account shown: its button
    // is there all the same.
    assert_eq!(window.sidebar().over(), None);
    let gear = find(&tree, "settings:perso");
    assert_eq!(
        (gear.role, gear.name.as_str()),
        (Role::Button, "Régler Perso")
    );
    assert!(gear.acts.contains(&Act::Click));
    // The line that said it under the accounts is gone.
    assert!(tree.find("settings").is_none(), "{}", tree.dump());

    clicked(&mut window, "settings:perso").await;
    let sheet = window.sheets().settings().expect("Perso's settings");
    assert_eq!(sheet.account(), &id("perso"));
    assert_eq!(window.current(), Some(&id("travail")));
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    assert_eq!(find(&tree, "room:travail").selected, Some(true));
}

/// The settings' three parts for a screen reader (section 9): tabs named
/// by their titles, the one shown selected, what it holds in a panel
/// named as it is; "Tous les comptes" a group under each. A press on a
/// tab shows its part, and so does a refusal of what it holds.
#[tokio::test]
async fn the_settings_parts_are_tabs_and_the_one_shown_is_selected() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let mut window = travail_window(&bench, FR, Scheme::Light).await;
    send(
        &mut window,
        Message::Sheet(sheets::Msg::OpenSettings(id("travail"))),
    )
    .await;
    // Each part's title, and a control it alone holds.
    let parts = [
        ("Le compte", "settings:name"),
        ("Écrire", "settings:display-name"),
        ("Les agents", "settings:read"),
    ];
    for (shown, (title, holds)) in parts.into_iter().enumerate() {
        clicked(&mut window, &format!("settings:part:{shown}")).await;
        same_controls(&mut window).await;
        let (tree, _) = window.accessible();
        let tabs = find(&tree, "settings:parts");
        assert_eq!(tabs.role, Role::TabList);
        let said: Vec<_> = tabs
            .children
            .iter()
            .map(|t| (t.role, t.name.as_str(), t.selected, t.set))
            .collect();
        let expected: Vec<_> = parts
            .iter()
            .enumerate()
            .map(|(n, (title, _))| (Role::Tab, *title, Some(n == shown), Some((n + 1, 3))))
            .collect();
        assert_eq!(said, expected);
        let panel = find(&tree, "settings:part");
        assert_eq!((panel.role, panel.name.as_str()), (Role::TabPanel, title));
        for (_, other) in parts {
            assert_eq!(
                under(panel, other).len(),
                usize::from(other == holds),
                "{other} in {title}:\n{}",
                tree.dump()
            );
        }
        // What holds for every account, whatever the part.
        let all = find(&tree, "settings:all-accounts");
        assert_eq!(
            (all.role, all.name.as_str()),
            (Role::Group, "Tous les comptes")
        );
        assert_eq!(under(all, "settings:switch").len(), 1);
        let appearance = find(&tree, "settings:appearance");
        assert_eq!(
            (appearance.role, appearance.name.as_str()),
            (Role::RadioGroup, "Apparence")
        );
        let choices: Vec<(&str, Option<bool>)> = under(all, "settings:appearance")[0]
            .children
            .iter()
            .map(|c| (c.name.as_str(), c.checked))
            .collect();
        assert_eq!(
            choices,
            [
                ("Comme le bureau", Some(true)),
                ("Clair", Some(false)),
                ("Sombre", Some(false))
            ]
        );
        every_control_is_named(&tree);
    }

    // A refusal shows the part that holds what was asked: a sender's,
    // come while "Le compte" is shown.
    clicked(&mut window, "settings:part:0").await;
    let refused = window.sheets().answering(sheets::Answer::Setting(
        sheets::Setting::Senders(Vec::new()),
        Err(owl_link::Problem::new("bad_setting", "x")),
    ));
    send(&mut window, Message::Sheet(refused)).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let panel = find(&tree, "settings:part");
    assert_eq!(panel.name, "Les agents");
    assert_eq!(under(panel, "settings:refusal").len(), 1, "{}", tree.dump());
}

#[tokio::test]
async fn sheets_are_modal_dialogs_and_a_screen_reader_presses_their_buttons() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let mut window = travail_window(&bench, FR, Scheme::Light).await;

    // `?`: the keyboard sheet, its groups and lines.
    let task = window.update(Message::Sheet(sheets::Msg::OpenKeys));
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, acts) = window.accessible();
    let keys = find(&tree, "keys");
    assert_eq!(
        (keys.role, keys.name.as_str()),
        (Role::Dialog, "Raccourcis")
    );
    assert_eq!(tree.focus.as_deref(), Some("keys"));
    let headings: Vec<(&str, Option<usize>)> = keys
        .children
        .iter()
        .filter(|n| n.role == Role::Heading)
        .map(|n| (n.name.as_str(), n.level))
        .collect();
    assert_eq!(
        headings,
        [
            ("Lire, titre de niveau 2", Some(2)),
            ("Chercher, titre de niveau 2", Some(2)),
            ("Aller, titre de niveau 2", Some(2)),
            ("Trier, titre de niveau 2", Some(2)),
            ("Écrire, titre de niveau 2", Some(2))
        ]
    );
    assert!(
        keys.children
            .iter()
            .any(|n| n.name == "j, conversation suivante"),
        "{}",
        tree.dump()
    );
    assert!(keys.children.iter().any(|n| n.name == "?, ces raccourcis"));
    // The open account's settings, after the accounts' keys.
    let names: Vec<&str> = keys.children.iter().map(|n| n.name.as_str()).collect();
    let accounts = names
        .iter()
        .position(|n| *n == "Alt+1 Alt+2, changer de compte");
    assert!(accounts.is_some(), "{names:?}");
    assert_eq!(
        accounts.and_then(|at| names.get(at + 1)),
        Some(&"Ctrl+,, régler le compte ouvert")
    );
    // `g`, then the place's key, each place by its own name.
    for line in ["g i, Boîte de réception", "g #, Corbeille", "g !, Spam"] {
        assert!(keys.children.iter().any(|n| n.name == line), "{line}");
    }
    // "Fermer", pressed by a screen reader.
    let close = acts
        .on
        .iter()
        .find(|(k, _)| k == "keys:close")
        .map(|(_, m)| m.clone())
        .unwrap();
    let task = window.update(close);
    run(&mut window, task).await;
    assert!(!window.sheets().is_open());

    // Adding an account: the first step, its choices and buttons; the
    // mail server's pressed through the tree, the next step's fields.
    let task = window.update(Message::Sheet(sheets::Msg::OpenAdd));
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, acts) = window.accessible();
    let add = find(&tree, "add");
    assert_eq!(add.role, Role::Dialog);
    assert_eq!(add.name, "Ajouter un autre compte");
    assert_eq!(add.description.as_deref(), Some("1 sur 3"));
    let mail_server = acts
        .on
        .iter()
        .find(|(k, _)| k == "add:mail-server")
        .map(|(_, m)| m.clone())
        .expect("the mail server's choice");
    let task = window.update(mail_server);
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let add = find(&tree, "add");
    assert_eq!(add.name, "Un serveur de courrier");
    assert_eq!(find(&tree, "add:address").role, Role::TextField);
    let password = find(&tree, "add:password");
    assert_eq!(
        (password.role, password.value.as_deref()),
        (Role::PasswordField, None)
    );
    let sign_in = find(&tree, "add:sign-in");
    assert!(sign_in.disabled, "nothing typed yet");
    assert_eq!(tree.focus.as_deref(), Some("add"));
}

/// Triage's controls (triage.md, sections 5 and 6): "Tout cocher", each
/// row's box and hover actions, the batch bar named by its count, the
/// reader's tools, the toast a polite status with Annuler and ✕.
#[tokio::test]
async fn triage_s_controls_have_names() {
    use owl_window::triage::Msg as Triage;

    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (mut window, _fake, _link) = crate::common::linked(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(crate::common::id("travail"), crate::common::up_to_date())],
    )
    .await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let all = find(&tree, "list:check-all");
    assert_eq!(
        (all.role, all.name.as_str(), all.checked),
        (Role::CheckBox, "Tout cocher", Some(false))
    );
    let row = find(&tree, "list")
        .children
        .iter()
        .find(|n| n.key.starts_with("row:"))
        .unwrap();
    let check = find(&tree, &format!("{}:check", row.key));
    assert_eq!(check.role, Role::CheckBox);
    assert!(check.name.starts_with("Cocher "), "{}", check.name);
    let tools: Vec<&str> = row
        .children
        .iter()
        .filter(|n| n.role == Role::Button)
        .map(|n| n.name.as_str())
        .collect();
    assert!(
        tools == ["Ranger", "Plus tard", "Lu"] || tools == ["Ranger", "Plus tard", "Non lu"],
        "{tools:?}"
    );

    // Checked: the batch bar, its count and its buttons.
    let conversation = row.key.trim_start_matches("row:").to_owned();
    let (_, acts) = window.accessible();
    let toggle = acts
        .on
        .iter()
        .find(|(k, _)| *k == format!("row:{conversation}:check"))
        .map(|(_, m)| m.clone())
        .unwrap();
    let task = window.update(toggle);
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let bar = find(&tree, "list:batch");
    assert_eq!((bar.role, bar.name.as_str()), (Role::Toolbar, "1 cochée"));
    let buttons: Vec<&str> = bar.children.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(
        buttons,
        ["Ranger", "Lu", "Plus tard", "Corbeille", "Décocher"]
    );

    // The reader's tools, then a toast.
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
    let task = window.update(Message::List(list::Message::Press(Spot::Conversation(
        first,
    ))));
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let tools: Vec<&str> = find(&tree, "reader:tools")
        .children
        .iter()
        .map(|n| n.name.as_str())
        .collect();
    // The triage on top (S40), writing at the foot.
    assert_eq!(
        tools,
        [
            "Plus tard",
            "Ranger",
            "Non lu",
            "Corbeille",
            "Pas pour les agents"
        ],
        "{tools:?}"
    );
    let writing: Vec<&str> = find(&tree, "reader:writing")
        .children
        .iter()
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(writing.first(), Some(&"Répondre"), "{writing:?}");
    assert_eq!(writing.last(), Some(&"Transférer"), "{writing:?}");
    let task = window.update(Message::Triage(Triage::Key(owl_window::triage::Key::Undo)));
    run(&mut window, task).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let toast = find(&tree, "toast");
    assert_eq!(toast.role, Role::Status);
    assert!(toast.polite);
    assert_eq!(find(&tree, "toast:close").name, "Fermer");
}

/// The words of the Plus tard picker and its chooser, in a language.
struct LaterWords {
    title: &'static str,
    lines: [&'static str; 4],
    month: &'static str,
    today: &'static str,
    friday: &'static str,
    hour: &'static str,
    today_nine: &'static str,
    tomorrow_nine: &'static str,
    no_hour: &'static str,
}

const LATER_FR: LaterWords = LaterWords {
    title: "Plus tard",
    lines: [
        "Ce soir, 18:00",
        "Demain matin, ven. 9:00",
        "La semaine prochaine, lun. 30 nov., 9:00",
        "Choisir le jour et l’heure…",
    ],
    month: "novembre 2026",
    today: "jeudi 26 novembre, aujourd’hui",
    friday: "vendredi 27 novembre",
    hour: "Heure",
    today_nine: "Revient aujourd’hui 9:00",
    tomorrow_nine: "Revient demain 9:00",
    no_hour: "Une heure de 0:00 à 23:59",
};

const LATER_EN: LaterWords = LaterWords {
    title: "Later",
    lines: [
        "This evening, 18:00",
        "Tomorrow morning, Fri 9:00",
        "Next week, Mon, Nov 30, 9:00",
        "Pick a day and an hour…",
    ],
    month: "November 2026",
    today: "Thursday, November 26, today",
    friday: "Friday, November 27",
    hour: "Hour",
    today_nine: "Back today 9:00",
    tomorrow_nine: "Back tomorrow 9:00",
    no_hour: "An hour from 0:00 to 23:59",
};

/// The Plus tard picker (triage.md, section 8): a modal dialog with its
/// lines; its chooser, the field focused, the month a grid of weeks, each
/// day named in full, today said, the days before it disabled, the hours
/// and the button's words; a screen reader's click choosing a day. In
/// both languages.
#[tokio::test]
async fn the_plus_tard_chooser_is_a_grid_of_named_days() {
    use owl_window::later::Msg as Later;
    use owl_window::triage::Msg as Triage;

    for (lang, words) in [(FR, LATER_FR), (Lang::English, LATER_EN)] {
        let bench = Bench::new();
        bench.configure_world();
        bench.seed_world("travail", TRAVAIL);
        let (mut window, _fake, _link) = crate::common::linked_in(
            &bench,
            lang,
            Scheme::Light,
            owl_window::desktop::Desktop::none(),
            vec![(crate::common::id("travail"), crate::common::up_to_date())],
            owl_window::clock::Clock::mockup(),
        )
        .await;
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
        send(
            &mut window,
            Message::List(list::Message::Press(Spot::Conversation(first))),
        )
        .await;
        send(
            &mut window,
            Message::Triage(Triage::Key(owl_window::triage::Key::Later)),
        )
        .await;
        same_controls(&mut window).await;
        let (tree, _) = window.accessible();
        let dialog = find(&tree, "later");
        assert_eq!(
            (dialog.role, dialog.name.as_str()),
            (Role::Dialog, words.title)
        );
        let lines: Vec<(Role, &str)> = dialog
            .children
            .iter()
            .take(4)
            .map(|n| (n.role, n.name.as_str()))
            .collect();
        assert_eq!(
            lines,
            words.lines.map(|line| (Role::Button, line)),
            "{}",
            tree.dump()
        );
        assert_eq!(tree.focus.as_deref(), Some("later"));

        // `4` by a screen reader's click: the chooser, its field focused.
        clicked(&mut window, "later:4").await;
        same_controls(&mut window).await;
        let (tree, _) = window.accessible();
        assert_eq!(tree.focus.as_deref(), Some("later:hour"));
        let grid = find(&tree, "later:days");
        assert_eq!((grid.role, grid.name.as_str()), (Role::Grid, words.month));
        // November 2026 starts on a Sunday: six weeks from Monday.
        assert_eq!(grid.children.len(), 6, "{}", tree.dump());
        assert!(grid.children.iter().all(|w| w.role == Role::GridRow));
        let today = find(&tree, "later:day:26");
        assert_eq!(
            (today.role, today.name.as_str(), today.selected),
            (Role::Cell, words.today, Some(true))
        );
        assert!(find(&tree, "later:day:25").disabled);
        let friday = find(&tree, "later:day:27");
        assert_eq!(
            (friday.name.as_str(), friday.selected, friday.disabled),
            (words.friday, Some(false), false)
        );
        assert!(friday.acts.contains(&Act::Click));
        let hours = ["later:at:9", "later:at:12", "later:at:14", "later:at:18"]
            .map(|k| find(&tree, k).name.as_str());
        assert_eq!(hours, ["9:00", "12:00", "14:00", "18:00"]);
        let field = find(&tree, "later:hour");
        assert_eq!(
            (field.role, field.name.as_str(), field.value.as_deref()),
            (Role::TextField, words.hour, Some(""))
        );
        assert_eq!(find(&tree, "later:go").name, words.today_nine);
        assert!(find(&tree, "later:previous-month").disabled);
        assert!(!find(&tree, "later:next-month").disabled);

        // Friday chosen by a screen reader's click; an hour that is not
        // one greys the button and says what an hour is.
        clicked(&mut window, "later:day:27").await;
        same_controls(&mut window).await;
        let (tree, _) = window.accessible();
        assert_eq!(find(&tree, "later:day:27").selected, Some(true));
        assert_eq!(find(&tree, "later:go").name, words.tomorrow_nine);
        send(
            &mut window,
            Message::Triage(Triage::Later(Later::Hour("25".to_owned()))),
        )
        .await;
        same_controls(&mut window).await;
        let (tree, _) = window.accessible();
        let go = find(&tree, "later:go");
        assert_eq!((go.name.as_str(), go.disabled), (words.no_hour, true));
        assert_eq!(find(&tree, "later:hour").value.as_deref(), Some("25"));
    }
}

/// The header is the window's frame (#209): a press on its empty space
/// moves the window, not one on the field or the pill; ✕ at its right
/// closes it, for the pointer and for a screen reader alike.
#[tokio::test]
async fn the_header_moves_the_window_and_its_cross_closes_it() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let window = travail_window(&bench, FR, Scheme::Light).await;
    let drag = |m: &Message| matches!(m, Message::Drag);
    let close = |m: &Message| matches!(m, Message::Close);
    let pressed_at = |x: f32, y: f32| -> Vec<Message> {
        let mut ui = simulator(&window, (1280.0, 800.0));
        ui.point_at(iced::Point::new(x, y));
        ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    // The strip's left margin, beside the owl: empty.
    let empty = pressed_at(6.0, 23.0);
    assert!(empty.iter().any(drag), "{empty:?}");
    // ✕, the strip's last 28 px before its 10 px margin.
    let cross = pressed_at(1280.0 - 10.0 - 14.0, 23.0);
    assert!(cross.iter().any(close), "{cross:?}");
    assert!(!cross.iter().any(drag), "{cross:?}");
    let field = {
        let mut ui = simulator(&window, (1280.0, 800.0));
        ui.click(owl_window::search::field_id()).expect("the field");
        ui.into_messages().collect::<Vec<_>>()
    };
    assert!(!field.iter().any(drag), "{field:?}");
    let pill = {
        let mut ui = simulator(&window, (1280.0, 800.0));
        ui.click("À jour").expect("the pill");
        ui.into_messages().collect::<Vec<_>>()
    };
    assert!(!pill.iter().any(drag), "{pill:?}");

    let (tree, acts) = window.accessible();
    let node = find(&tree, "close-window");
    assert_eq!(
        (node.role, node.name.as_str()),
        (Role::Button, "Fermer la fenêtre")
    );
    let message = acts
        .on
        .iter()
        .find(|(k, _)| k == "close-window")
        .map(|(_, m)| m);
    assert!(matches!(message, Some(Message::Close)), "{message:?}");
}

async fn send(window: &mut owl_window::Window, message: Message) {
    let task = window.update(message);
    run(window, task).await;
}

/// What a screen reader's click on `key` gives, run.
async fn clicked(window: &mut owl_window::Window, key: &str) {
    let (tree, acts) = window.accessible();
    let message = acts
        .on
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, m)| m.clone())
        .unwrap_or_else(|| panic!("no {key} in\n{}", tree.dump()));
    send(window, message).await;
}

/// Every button, toggle and box of `tree` has a name.
fn every_control_is_named(tree: &Tree) {
    for node in tree.all() {
        if matches!(
            node.role,
            Role::Button | Role::ToggleButton | Role::CheckBox | Role::RadioButton | Role::Tab
        ) {
            assert!(
                !node.name.trim().is_empty(),
                "{} has no name in:\n{}",
                node.key,
                tree.dump()
            );
        }
    }
}

/// `key`'s description says its shortcut.
fn says_key(tree: &Tree, key: &str, shortcut: &str) {
    let node = find(tree, key);
    let said = format!("raccourci\u{202F}: {shortcut}");
    assert!(
        node.description
            .as_deref()
            .is_some_and(|d| d.contains(&said)),
        "{key}: {:?}, not \"{said}\"",
        node.description
    );
}

/// daily-use.md section 9: every control of the main views, the composer
/// and the sheets has a name; those a key does the same as say it in
/// their description ("raccourci : f").
#[tokio::test]
async fn every_control_has_a_name_and_says_its_key() {
    use owl_window::composer::{Msg as Composer, Open};

    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (mut window, _fake, _link) = crate::common::linked(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(crate::common::id("travail"), crate::common::up_to_date())],
    )
    .await;
    let (tree, _) = window.accessible();
    every_control_is_named(&tree);
    says_key(&tree, "new-message", "c");
    let row = find(&tree, "list")
        .children
        .iter()
        .find(|n| n.key.starts_with("row:"))
        .unwrap()
        .key
        .clone();
    says_key(&tree, &format!("{row}:check"), "x");
    says_key(&tree, &format!("{row}:archive"), "e");
    says_key(&tree, &format!("{row}:later"), "b");

    // The reader's tools.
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
    send(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(first))),
    )
    .await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    every_control_is_named(&tree);
    for (key, shortcut) in [
        ("reader:reply", "r"),
        ("reader:reply-all", "a"),
        ("reader:forward", "f"),
        ("reader:later", "b"),
        ("reader:archive", "e"),
        ("reader:unread", "Maj+U"),
    ] {
        says_key(&tree, key, shortcut);
    }
    // Those no key does the same as say none.
    assert_eq!(find(&tree, "reader:apart").description, None);

    // The composer.
    send(
        &mut window,
        Message::Composer(Composer::Open(Open::new(crate::common::id("travail")))),
    )
    .await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    every_control_is_named(&tree);
    says_key(&tree, "composer:close", "Échap");
    says_key(&tree, "composer:send", "Ctrl+Entrée");
    let send_node = find(&tree, "composer:send");
    assert!(
        send_node
            .description
            .as_deref()
            .is_some_and(|d| d.starts_with("Ajoute au moins un destinataire.")),
        "why it waits comes first: {:?}",
        send_node.description
    );
    assert_eq!(find(&tree, "composer:attach").description, None);
    send(&mut window, Message::Composer(Composer::Close)).await;

    // The sheets.
    for open in [
        sheets::Msg::OpenKeys,
        sheets::Msg::OpenAdd,
        sheets::Msg::OpenSettings(crate::common::id("travail")),
    ] {
        send(&mut window, Message::Sheet(open)).await;
        let (tree, _) = window.accessible();
        every_control_is_named(&tree);
        send(&mut window, Message::Sheet(sheets::Msg::Close)).await;
    }
}

/// Writing's places (section 13): each outbox bar a polite status with
/// its buttons, Brouillons and Boîte d'envoi list boxes of their rows,
/// each pressed by a screen reader as by the pointer.
#[tokio::test]
async fn writing_s_places_say_their_bars_and_rows() {
    use std::time::Duration;

    use owl_link::OutboxAction;
    use owl_types::{DraftMode, OutboxState};
    use owl_window::composer::Msg as Composer;
    use owl_window::list::Place;

    use crate::composer::{Pump, apply};
    use crate::writing::{moved, opened, outbox_asked, with_drafts};

    /// What a screen reader's click on `key` gives, through the pump.
    async fn pressed(pump: &mut Pump, window: &mut owl_window::Window, key: &str) {
        let (tree, acts) = window.accessible();
        let message = acts
            .on
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, m)| m)
            .unwrap_or_else(|| panic!("no {key} in\n{}", tree.dump()));
        apply(pump, window, vec![message]).await;
    }

    let bench = Bench::new();
    let (mut window, fake, _link, new, reply, _) = with_drafts(&bench, FR, Scheme::Light).await;
    let mut pump = Pump::new();
    pump.settle(&mut window, Duration::from_millis(300)).await;

    // The outbox's bars, newest first, each said as it comes.
    apply(
        &mut pump,
        &mut window,
        vec![
            moved(1, OutboxState::NotFound, None),
            moved(2, OutboxState::Queued, None),
        ],
    )
    .await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    every_control_is_named(&tree);
    let travail = crate::common::id("travail");
    let bars: Vec<&Node> = tree
        .nodes
        .iter()
        .filter(|n| n.key.starts_with(&format!("outbox:{travail}:")))
        .collect();
    assert_eq!(
        bars.iter().map(|b| b.key.as_str()).collect::<Vec<_>>(),
        [format!("outbox:{travail}:2"), format!("outbox:{travail}:1")],
        "{}",
        tree.dump()
    );
    let lost = bars[1];
    assert_eq!((lost.role, lost.polite), (Role::Status, true));
    assert_eq!(
        lost.name,
        "Pas trouvé dans Envoyés\u{202F}: il n’est sans doute pas parti"
    );
    let buttons: Vec<(&str, Role)> = lost
        .children
        .iter()
        .map(|b| (b.name.as_str(), b.role))
        .collect();
    assert_eq!(
        buttons,
        [
            ("Renvoyer", Role::Button),
            ("Garder en brouillon", Role::Button)
        ]
    );
    let resend = lost.children[0].key.clone();
    pressed(&mut pump, &mut window, &resend).await;
    assert_eq!(outbox_asked(&fake), [(1, OutboxAction::Resend)]);

    // Brouillons, in the list's place: Nouveau message, then each draft
    // with its place among them.
    apply(&mut pump, &mut window, vec![Message::Show(Place::Drafts)]).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    every_control_is_named(&tree);
    assert!(tree.find("list").is_none(), "{}", tree.dump());
    let drafts = find(&tree, "drafts");
    assert_eq!(drafts.role, Role::ListBox);
    assert_eq!(drafts.name, "Brouillons, Travail");
    assert_eq!(find(&tree, "drafts:new").role, Role::Button);
    let rows = under(drafts, "draft:");
    assert_eq!(rows.len(), 2, "{}", tree.dump());
    for (n, row) in rows.iter().enumerate() {
        assert_eq!(row.role, Role::Row);
        assert_eq!(row.set, Some((n + 1, 2)));
        assert_eq!(row.selected, Some(false));
    }
    let empty = find(&tree, &format!("draft:{}", new.0));
    assert!(
        empty
            .name
            .starts_with("À\u{202F}: personne encore, (sans objet), nouveau message, "),
        "{}",
        empty.name
    );
    let answer = find(&tree, &format!("draft:{}", reply.0));
    assert!(
        answer.name.starts_with(
            "À\u{202F}: Gérard Lenoir, Re: Devis pour la refonte du portail client, \
             accroché à sa conversation, "
        ),
        "{}",
        answer.name
    );
    pressed(&mut pump, &mut window, &format!("draft:{}", new.0)).await;
    assert_eq!(opened(&fake), [(DraftMode::New, None, Some(new))]);
    apply(
        &mut pump,
        &mut window,
        vec![Message::Composer(Composer::Close)],
    )
    .await;

    // Boîte d'envoi: each entry that waits, its state said.
    apply(&mut pump, &mut window, vec![Message::Show(Place::Outbox)]).await;
    same_controls(&mut window).await;
    let (tree, _) = window.accessible();
    let outbox = find(&tree, "outbox");
    assert_eq!(outbox.role, Role::ListBox);
    assert_eq!(outbox.name, "Boîte d’envoi, Travail");
    let entries = under(outbox, "entry:");
    assert_eq!(entries.len(), 2, "{}", tree.dump());
    for (n, entry) in entries.iter().enumerate() {
        assert_eq!(entry.role, Role::Row);
        assert_eq!(entry.set, Some((n + 1, 2)));
    }
    assert!(
        entries
            .iter()
            .any(|e| e.name.ends_with("en attente d’envoi")),
        "{}",
        tree.dump()
    );
}

/// The empty inbox's drawing (smoothness.md, section 3.2): an image named
/// "Boîte vide", "Inbox empty", heard through AccessKit; the reader beside
/// it says nothing. Not while the copy still lists the mail.
#[tokio::test]
async fn an_empty_inbox_s_drawing_is_an_image_named_by_the_catalogue() {
    let bench = Bench::new();
    bench.configure_world();
    drop(bench.writer("travail"));
    for (lang, name) in [(FR, "Boîte vide"), (Lang::English, "Inbox empty")] {
        let mut window = travail_window(&bench, lang, Scheme::Light).await;
        same_controls(&mut window).await;
        let (tree, _) = window.accessible();
        let drawing = find(&tree, "list:asleep");
        assert_eq!((drawing.role, drawing.name.as_str()), (Role::Image, name));
        let heard = tree.update(false);
        assert!(
            heard
                .nodes
                .iter()
                .any(|(_, n)| n.role() == accesskit::Role::Image && n.label() == Some(name)),
            "{}",
            tree.dump()
        );
        assert!(
            tree.find("reader:nothing-open").is_none(),
            "{}",
            tree.dump()
        );

        // The copy still listing the mail: the list is being filled.
        let mut filling = crate::common::up_to_date();
        filling.copy.phase = owl_link::Phase::Headers;
        let task = window.update(Message::Link(owl_window::link::LinkEvent::Event(Box::new(
            owl_link::Event::Sync {
                account: crate::common::id("travail"),
                sync: Box::new(filling),
            },
        ))));
        run(&mut window, task).await;
        same_controls(&mut window).await;
        let (tree, _) = window.accessible();
        assert!(tree.find("list:asleep").is_none(), "{}", tree.dump());
    }
}
