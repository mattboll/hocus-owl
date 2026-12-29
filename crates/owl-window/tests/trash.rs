//! The Trash's place in the window (triage.md, section 11; the mockup's
//! S52): "Corbeille" before Spam in the sidebar, never counted, absent on
//! a plain server without `\Trash`; its list; "Remettre" by the row's
//! hover, the reader's bar, the bar over the rows checked and `#`, each
//! undone by `z`; nothing there that deletes, empties, archives or
//! reports. Out of it, "Corbeille" in the reader's bar and `#` (the
//! mockup's S53): the conversation open goes with no sheet, those checked
//! keep it. And the maintainer's screenshots of them.

use owl_link::{GestureRequest, Request};
use owl_types::{ConversationId, GestureKind};
use owl_window::clock::Clock;
use owl_window::link::LinkEvent;
use owl_window::list::{self, Place, Spot};
use owl_window::theme::Scheme;
use owl_window::triage::{Key, Msg};
use owl_window::{Message, Window};
use owl_words::Lang;

use crate::common::{Bench, FakeDaemon, Linked, conversations, id, linked_in, up_to_date, update};

const TRAVAIL: &str = "alex.martin@ondine.example";
const TRASH: (&str, &str) = ("[Gmail]/Trash", "\\Trash");
const SPAM: (&str, &str) = ("[Gmail]/Spam", "\\Junk");

/// What the window asked of the background process, openings left out:
/// each gesture's kind and conversations, `None` for an Annuler.
fn asked(fake: &FakeDaemon) -> Vec<Option<(GestureKind, Vec<ConversationId>)>> {
    fake.gestures()
        .into_iter()
        .filter_map(|r| match r {
            Request::Gesture(GestureRequest::Gesture { gesture, .. }) => {
                Some(Some((gesture.kind, gesture.conversations)))
            }
            Request::Gesture(GestureRequest::Undo { .. }) => Some(None),
            _ => None,
        })
        .collect()
}

async fn window_in(bench: &Bench, lang: Lang, scheme: Scheme) -> (Window, FakeDaemon, Linked) {
    linked_in(
        bench,
        lang,
        scheme,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await
}

/// Travail's store knows the mailbox `(name, special use)`.
fn mailbox(bench: &Bench, (name, special_use): (&str, &str)) {
    bench.mailbox("travail", name, special_use);
}

/// `conversations`' mail in the mailbox `bin`, as Gmail keeps what is in
/// its Trash or its Spam: located there only, out of the inbox.
fn binned(bench: &Bench, bin: (&str, &str), conversations: &[ConversationId]) {
    mailbox(bench, bin);
    let db = bench.sql("travail");
    for c in conversations {
        let of = "SELECT id FROM messages WHERE coalesce(thread, -id) = ?1";
        db.execute(
            &format!("DELETE FROM labels WHERE message IN ({of})"),
            [c.key()],
        )
        .unwrap();
        db.execute(
            &format!(
                "UPDATE locations SET mailbox = (SELECT id FROM mailboxes WHERE name = ?2)
                 WHERE message IN ({of})"
            ),
            rusqlite::params![c.key(), bin.0],
        )
        .unwrap();
    }
}

/// Travail's world, the third to the seventh conversations of its inbox
/// in the Trash. The inbox's conversations, before.
async fn world(bench: &Bench) -> Vec<ConversationId> {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let rows = {
        let (window, _fake, _link) = window_in(bench, Lang::French, Scheme::Light).await;
        conversations(&window)
    };
    binned(bench, TRASH, &rows[2..7]);
    rows
}

/// The store changed: the window reads it again.
async fn changed(window: &mut Window) {
    update(
        window,
        Message::Link(LinkEvent::Event(Box::new(owl_link::Event::Changed {
            account: id("travail"),
            seq: 1,
            kinds: owl_link::Kinds::all(),
        }))),
    )
    .await;
}

/// The keys and names of what screen readers hear, the sidebar's places
/// left out.
fn nodes(window: &Window) -> Vec<(String, String)> {
    let (tree, _) = window.accessible();
    tree.all()
        .into_iter()
        .filter(|n| !n.key.starts_with("place:"))
        .map(|n| (n.key.clone(), n.name.clone()))
        .collect()
}

/// The places' keys and names, in the sidebar's order.
fn places(window: &Window) -> Vec<(String, String)> {
    let (tree, _) = window.accessible();
    tree.all()
        .into_iter()
        .filter(|n| n.key.starts_with("place:"))
        .map(|n| (n.key.clone(), n.name.clone()))
        .collect()
}

fn has(window: &Window, key: &str) -> bool {
    nodes(window).iter().any(|(k, _)| k == key)
}

/// The node `key` pressed, as a screen reader or the pointer would.
async fn click(window: &mut Window, key: &str) {
    let (tree, acts) = window.accessible();
    let message = acts
        .on
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, m)| m.clone())
        .unwrap_or_else(|| panic!("no {key} in\n{}", tree.dump()));
    update(window, message).await;
}

async fn key(window: &mut Window, key: Key) {
    update(window, Message::Triage(Msg::Key(key))).await;
}

async fn open(window: &mut Window, conversation: ConversationId) {
    update(
        window,
        Message::List(list::Message::Press(Spot::Conversation(conversation))),
    )
    .await;
}

async fn check(window: &mut Window, conversation: ConversationId) {
    update(
        window,
        Message::List(list::Message::Check {
            conversation,
            range: false,
        }),
    )
    .await;
}

#[tokio::test]
async fn corbeille_is_before_spam_never_counted_and_lists_the_trash() {
    let bench = Bench::new();
    let rows = world(&bench).await;
    mailbox(&bench, SPAM);
    let (mut window, _fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    let shown = places(&window);
    let last: Vec<(&str, &str)> = shown[shown.len() - 2..]
        .iter()
        .map(|(k, n)| (k.as_str(), n.as_str()))
        .collect();
    assert_eq!(
        last,
        [("place:Trash", "Corbeille"), ("place:Spam", "Spam")],
        "{shown:?}"
    );
    let inbox = conversations(&window);
    assert!(rows[2..7].iter().all(|c| !inbox.contains(c)));

    // Its list: what is in the Trash and nothing else, each row saying so.
    update(&mut window, Message::Show(Place::Trash)).await;
    let mut trash = conversations(&window);
    trash.sort();
    let mut want = rows[2..7].to_vec();
    want.sort();
    assert_eq!(trash, want);
    assert!(
        trash
            .iter()
            .all(|c| window.list().row_of(*c).is_some_and(|r| r.trashed))
    );
    assert_eq!(
        window.list().listing().entries.len(),
        trash.len(),
        "no fold in the Trash"
    );
}

#[tokio::test]
async fn the_place_in_english() {
    let bench = Bench::new();
    let rows = world(&bench).await;
    let (mut window, _fake, _link) = window_in(&bench, Lang::English, Scheme::Light).await;
    assert_eq!(
        places(&window)
            .last()
            .map(|(k, n)| (k.as_str(), n.as_str())),
        Some(("place:Trash", "Trash"))
    );
    update(&mut window, Message::Show(Place::Trash)).await;
    assert!(
        nodes(&window)
            .iter()
            .any(|(k, n)| k == &format!("row:{}:untrash", rows[2]) && n == "Put back")
    );
    click(&mut window, &format!("row:{}:untrash", rows[2])).await;
    assert_eq!(window.toast().unwrap().words, "Out of the trash");
}

/// Gmail always has a Trash; a plain server has the place only once its
/// store knows a `\Trash` mailbox (triage.md, section 11), as the Trash's
/// gesture itself.
#[tokio::test]
async fn a_plain_server_has_the_place_only_with_a_trash() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (mut window, _fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    let placed = |window: &Window| places(window).iter().any(|(k, _)| k == "place:Trash");
    assert!(placed(&window), "Gmail: {:?}", places(&window));

    let plain = crate::common::accounts_with(|accounts| {
        let travail = accounts.iter_mut().find(|a| a.id == id("travail")).unwrap();
        travail.settings.as_mut().unwrap().provider = owl_config::Provider::Imap;
    });
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(plain))),
    )
    .await;
    assert!(!placed(&window), "{:?}", places(&window));

    mailbox(&bench, ("Trash", "\\Trash"));
    changed(&mut window).await;
    assert!(placed(&window), "{:?}", places(&window));
}

/// "Remettre" by each of its four ways (the mockup's S52), each asking
/// the background process for `untrash`, a journal record as every
/// gesture, with its toast; `z` undoes each.
#[tokio::test]
async fn remettre_by_each_of_its_four_ways_and_z_undoes_it() {
    let bench = Bench::new();
    let rows = world(&bench).await;
    let (mut window, fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    update(&mut window, Message::Show(Place::Trash)).await;
    let untrash = |c: &[ConversationId]| Some((GestureKind::Untrash, c.to_vec()));
    let mut want = Vec::new();

    // A row's hover.
    click(&mut window, &format!("row:{}:untrash", rows[2])).await;
    assert_eq!(window.toast().unwrap().words, "Sortie de la corbeille");
    key(&mut window, Key::Undo).await;
    assert!(
        window.toast().unwrap().words.starts_with("Annulé"),
        "{}",
        window.toast().unwrap().words
    );
    want.extend([untrash(&rows[2..3]), None]);
    assert_eq!(asked(&fake), want);

    // The reader's bar, on the conversation open.
    open(&mut window, rows[3]).await;
    click(&mut window, "reader:untrash").await;
    key(&mut window, Key::Undo).await;
    want.extend([untrash(&rows[3..4]), None]);
    assert_eq!(asked(&fake), want);

    // The bar over the rows checked.
    check(&mut window, rows[4]).await;
    check(&mut window, rows[5]).await;
    click(&mut window, "list:batch:untrash").await;
    assert_eq!(
        window.toast().unwrap().words,
        "2 conversations sorties de la corbeille"
    );
    key(&mut window, Key::Undo).await;
    let mut checked = rows[4..6].to_vec();
    checked.sort();
    want.extend([Some((GestureKind::Untrash, checked)), None]);
    let mut got = asked(&fake);
    if let Some(Some((_, conversations))) = got.get_mut(4) {
        conversations.sort();
    }
    assert_eq!(got, want);

    // `#`: on the conversation open, with no sheet; on what is checked.
    open(&mut window, rows[6]).await;
    key(&mut window, Key::Trash).await;
    assert!(window.trash_ask().is_none());
    assert_eq!(window.toast().unwrap().words, "Sortie de la corbeille");
    key(&mut window, Key::Undo).await;
    want.extend([untrash(&rows[6..7]), None]);
    assert_eq!(asked(&fake)[6..], want[6..]);
    check(&mut window, rows[2]).await;
    key(&mut window, Key::Trash).await;
    assert!(window.trash_ask().is_none());
    assert_eq!(asked(&fake).last(), Some(&untrash(&rows[2..3])));
}

/// In the Trash, the way back and nothing else (needs.md, section 6.3;
/// the mockup's S52): no button and no key deletes, empties, archives,
/// sets aside, marks or reports, on a row, in the reader or over the rows
/// checked.
#[tokio::test]
async fn nothing_in_the_trash_but_the_way_back() {
    let bench = Bench::new();
    let rows = world(&bench).await;
    mailbox(&bench, SPAM);
    let (mut window, fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    update(&mut window, Message::Show(Place::Trash)).await;
    open(&mut window, rows[2]).await;
    check(&mut window, rows[3]).await;

    let heard = nodes(&window);
    for there in ["reader:untrash", "list:batch:untrash", "reader:apart"] {
        assert!(heard.iter().any(|(k, _)| k == there), "{there}: {heard:?}");
    }
    assert!(has(&window, &format!("row:{}:untrash", rows[4])));
    for (key, name) in &heard {
        for gone in [
            ":archive",
            ":to-inbox",
            ":later",
            ":read",
            ":unread",
            ":trash",
            ":spam",
            ":not-spam",
        ] {
            assert!(!key.ends_with(gone), "{key} ({name})");
        }
        let name = name.to_lowercase();
        for word in ["supprim", "vider", "effacer"] {
            assert!(!name.contains(word), "{key} says {name}");
        }
    }

    // The keys of the other gestures: nothing asked, on what is checked
    // then on the conversation open; no sheet, no picker.
    for checked in [true, false] {
        if !checked {
            update(&mut window, Message::List(list::Message::Uncheck)).await;
        }
        for pressed in [Key::Archive, Key::Read, Key::Unread, Key::Later, Key::Spam] {
            key(&mut window, pressed).await;
        }
        assert_eq!(asked(&fake), [], "checked: {checked}");
        assert!(window.trash_ask().is_none());
        assert_eq!(
            nodes(&window).len(),
            heard.len() - if checked { 0 } else { 3 }
        );
    }
}

/// A conversation of two mails or more among `rows`, all its mail in the
/// mailbox `bin` but the newest: the user trashed it (#276) or reported
/// it (#278), and a reply arrived since.
fn half_binned(bench: &Bench, bin: (&str, &str), rows: &[ConversationId]) -> ConversationId {
    mailbox(bench, bin);
    let db = bench.sql("travail");
    let of = "SELECT id FROM messages WHERE coalesce(thread, -id) = ?1 AND draft = 0";
    let half = *rows
        .iter()
        .find(|c| {
            let n: i64 = db
                .query_row(&format!("SELECT count(*) FROM ({of})"), [c.key()], |r| {
                    r.get(0)
                })
                .unwrap();
            n > 1
        })
        .expect("a conversation of two mails in the inbox");
    let older = format!("{of} AND id NOT IN ({of} ORDER BY internal_date DESC, id DESC LIMIT 1)");
    db.execute(
        &format!("DELETE FROM labels WHERE message IN ({older})"),
        [half.key()],
    )
    .unwrap();
    db.execute(
        &format!(
            "UPDATE locations SET mailbox = (SELECT id FROM mailboxes WHERE name = ?2)
             WHERE message IN ({older})"
        ),
        rusqlite::params![half.key(), bin.0],
    )
    .unwrap();
    half
}

/// A reply arrived to a conversation the user had trashed (#276;
/// triage.md, section 11, item 6). In the inbox it offers what every
/// conversation does, on its row, in the reader's bar, over the rows
/// checked and by the keys; in Corbeille, "Remettre" and nothing else.
#[tokio::test]
async fn a_conversation_half_in_the_trash_keeps_its_gestures_out_of_the_trash() {
    let bench = Bench::new();
    let rows = world(&bench).await;
    let half = half_binned(&bench, TRASH, &rows[..2]);
    let (mut window, fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    let offered = |window: &Window, owner: &str| -> Vec<String> {
        nodes(window)
            .into_iter()
            .filter_map(|(k, _)| k.strip_prefix(owner).map(str::to_owned))
            .collect()
    };
    let row = format!("row:{half}:");

    // The inbox: its row's hover, the reader's bar, the bar over the rows
    // checked.
    assert!(conversations(&window).contains(&half));
    let hover = offered(&window, &row);
    assert_eq!(hover[..3], ["check", "archive", "later"], "{hover:?}");
    open(&mut window, half).await;
    assert_eq!(
        bar(&window),
        ["later", "archive", "unread", "trash", "apart"]
    );
    check(&mut window, half).await;
    assert!(has(&window, "list:batch:archive"));
    assert!(!has(&window, "list:batch:untrash"));
    update(&mut window, Message::List(list::Message::Uncheck)).await;
    // `#` on the conversation open: to the Trash, with no sheet.
    key(&mut window, Key::Trash).await;
    assert!(window.trash_ask().is_none());
    assert_eq!(asked(&fake), [Some((GestureKind::Trash, vec![half]))]);
    key(&mut window, Key::Undo).await;

    // Corbeille: the same conversation, "Remettre" alone.
    update(&mut window, Message::Show(Place::Trash)).await;
    assert!(conversations(&window).contains(&half));
    assert_eq!(offered(&window, &row), ["check", "untrash"]);
    open(&mut window, half).await;
    assert_eq!(bar(&window), ["untrash", "apart"]);
    check(&mut window, half).await;
    assert!(has(&window, "list:batch:untrash"));
    assert!(!has(&window, "list:batch:archive"));
    update(&mut window, Message::List(list::Message::Uncheck)).await;
    for pressed in [Key::Archive, Key::Read, Key::Unread, Key::Later, Key::Spam] {
        key(&mut window, pressed).await;
    }
    key(&mut window, Key::Trash).await;
    assert_eq!(
        asked(&fake)[2..],
        [Some((GestureKind::Untrash, vec![half]))]
    );
}

/// A reply arrived to a conversation the user had reported (#278;
/// spam.md, section 3). In the inbox it offers what every conversation
/// does, on its row, in the reader's bar, over the rows checked and by
/// the keys, on its mail out of Spam; in Spam, Spam's gestures. There,
/// with it checked, `#`, `b` and `e` do what the bar says: nothing.
#[tokio::test]
async fn a_conversation_half_in_spam_keeps_its_gestures_out_of_spam() {
    let bench = Bench::new();
    let rows = world(&bench).await;
    let half = half_binned(&bench, SPAM, &rows[..2]);
    let (mut window, fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    let offered = |window: &Window, owner: &str| -> Vec<String> {
        nodes(window)
            .into_iter()
            .filter_map(|(k, _)| k.strip_prefix(owner).map(str::to_owned))
            .collect()
    };
    let row = format!("row:{half}:");

    // The inbox: every gesture, `!` reporting it.
    assert!(conversations(&window).contains(&half));
    let hover = offered(&window, &row);
    assert_eq!(hover[..3], ["check", "archive", "later"], "{hover:?}");
    open(&mut window, half).await;
    assert_eq!(
        bar(&window),
        ["later", "archive", "unread", "trash", "spam", "apart"]
    );
    check(&mut window, half).await;
    for offered in ["archive", "later", "trash", "spam"] {
        assert!(has(&window, &format!("list:batch:{offered}")), "{offered}");
    }
    assert!(!has(&window, "list:batch:not-spam"));
    update(&mut window, Message::List(list::Message::Uncheck)).await;
    key(&mut window, Key::Spam).await;
    assert_eq!(asked(&fake), [Some((GestureKind::Spam, vec![half]))]);
    key(&mut window, Key::Undo).await;

    // Spam: the same conversation, "Pas un spam" first and no Corbeille.
    update(&mut window, Message::Show(Place::Spam)).await;
    assert!(conversations(&window).contains(&half));
    assert_eq!(offered(&window, &row)[..2], ["check", "not-spam"]);
    open(&mut window, half).await;
    assert_eq!(bar(&window), ["not-spam", "unread", "apart"]);
    key(&mut window, Key::Later).await;
    assert!(
        window.picker().is_none(),
        "no Plus tard in the reader's bar"
    );
    check(&mut window, half).await;
    assert!(has(&window, "list:batch:not-spam"));
    for absent in ["archive", "later", "trash", "spam"] {
        assert!(!has(&window, &format!("list:batch:{absent}")), "{absent}");
    }
    // The keys say what the bar says: no Corbeille's sheet, no picker,
    // no Ranger (nothing asked before "Pas un spam").
    key(&mut window, Key::Trash).await;
    assert!(window.trash_ask().is_none(), "no Corbeille in Spam's bar");
    key(&mut window, Key::Later).await;
    assert!(window.picker().is_none(), "no Plus tard in Spam's bar");
    key(&mut window, Key::Archive).await;
    key(&mut window, Key::Spam).await;
    assert_eq!(
        asked(&fake)[2..],
        [Some((GestureKind::NotSpam, vec![half]))]
    );
}

/// The reader's bar, by its nodes' keys' ends, in its order.
fn bar(window: &Window) -> Vec<String> {
    let (tree, _) = window.accessible();
    tree.find("reader:tools")
        .map(|tools| {
            tools
                .children
                .iter()
                .map(|n| n.key.trim_start_matches("reader:").to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Travail's world, nothing in the Trash, its server with a Spam: the
/// window and its inbox's conversations.
async fn inbox(bench: &Bench, scheme: Scheme) -> (Window, FakeDaemon, Linked, Vec<ConversationId>) {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    mailbox(bench, SPAM);
    let (window, fake, link) = window_in(bench, Lang::French, scheme).await;
    let rows = conversations(&window);
    (window, fake, link, rows)
}

/// "Corbeille" in the reader's bar, between "Non lu" and "Spam", and `#`
/// with nothing checked (the mockup's S53; triage.md, section 11): the
/// conversation open goes at once, with no sheet, a `trash` asked of the
/// background process as every gesture; its toast names it, the next one
/// opens, and `z` brings it back.
#[tokio::test]
async fn the_reader_trashes_the_open_conversation_with_no_sheet_and_z_brings_it_back() {
    let bench = Bench::new();
    let (mut window, fake, _link, rows) = inbox(&bench, Scheme::Light).await;
    let trash = |c: ConversationId| Some((GestureKind::Trash, vec![c]));
    let opened = |window: &Window| window.opened().map(|(_, o)| o.conversation);

    // Its button.
    open(&mut window, rows[0]).await;
    assert_eq!(
        bar(&window),
        ["later", "archive", "unread", "trash", "spam", "apart"]
    );
    assert!(
        nodes(&window)
            .iter()
            .any(|(k, n)| k == "reader:trash" && n == "Corbeille")
    );
    let subject = window.list().row_of(rows[0]).unwrap().subject.clone();
    click(&mut window, "reader:trash").await;
    assert!(window.trash_ask().is_none(), "no sheet");
    assert_eq!(asked(&fake), [trash(rows[0])]);
    let words = window.toast().unwrap().words.clone();
    assert!(
        words.contains(&owl_window::triage::quoted(&subject))
            && words.ends_with("mise à la corbeille"),
        "{words}"
    );
    // Once the store says it is in the Trash, the next one down opens.
    binned(&bench, TRASH, &rows[..1]);
    changed(&mut window).await;
    assert_eq!(opened(&window), Some(rows[1]), "the next one opens");
    key(&mut window, Key::Undo).await;
    assert!(
        window.toast().unwrap().words.starts_with("Annulé"),
        "{}",
        window.toast().unwrap().words
    );
    assert_eq!(asked(&fake), [trash(rows[0]), None]);

    // `#`, nothing checked.
    open(&mut window, rows[2]).await;
    assert_eq!(opened(&window), Some(rows[2]));
    key(&mut window, Key::Trash).await;
    assert!(window.trash_ask().is_none(), "no sheet");
    assert!(
        window
            .toast()
            .unwrap()
            .words
            .ends_with("mise à la corbeille")
    );
    key(&mut window, Key::Undo).await;
    assert_eq!(asked(&fake)[2..], [trash(rows[2]), None]);

    // Nothing open, nothing checked: `#` does nothing.
    update(&mut window, Message::Show(Place::Trash)).await;
    assert_eq!(opened(&window), None);
    key(&mut window, Key::Trash).await;
    assert_eq!(asked(&fake).len(), 4);
}

/// The words of one conversation's toast, in English.
#[tokio::test]
async fn the_reader_s_trash_in_english() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (mut window, _fake, _link) = window_in(&bench, Lang::English, Scheme::Light).await;
    let rows = conversations(&window);
    open(&mut window, rows[0]).await;
    assert!(
        nodes(&window)
            .iter()
            .any(|(k, n)| k == "reader:trash" && n == "Trash")
    );
    click(&mut window, "reader:trash").await;
    let words = window.toast().unwrap().words.clone();
    assert!(words.ends_with("moved to the trash"), "{words}");
}

/// Rows checked keep the sheet and its count, a conversation open or
/// not: by `#` and by the bar over them; nothing is asked before its
/// button. The reader's own button stays the open conversation's.
#[tokio::test]
async fn rows_checked_keep_the_sheet() {
    let bench = Bench::new();
    let (mut window, fake, _link, rows) = inbox(&bench, Scheme::Light).await;
    open(&mut window, rows[0]).await;
    check(&mut window, rows[1]).await;
    key(&mut window, Key::Trash).await;
    assert_eq!(window.trash_ask().map(|a| a.n), Some(1));
    assert_eq!(asked(&fake), []);
    update(&mut window, Message::Triage(Msg::TrashCancel)).await;
    assert!(window.trash_ask().is_none());

    check(&mut window, rows[2]).await;
    click(&mut window, "list:batch:trash").await;
    assert_eq!(window.trash_ask().map(|a| a.n), Some(2));
    assert_eq!(asked(&fake), [], "nothing before its button");
    update(&mut window, Message::Triage(Msg::TrashGo)).await;
    let mut got = asked(&fake);
    if let Some(Some((_, conversations))) = got.get_mut(0) {
        conversations.sort();
    }
    let mut checked = rows[1..3].to_vec();
    checked.sort();
    assert_eq!(got, [Some((GestureKind::Trash, checked))]);
    assert_eq!(
        window.toast().unwrap().words,
        "2 conversations à la corbeille"
    );

    // Rows checked, and the reader's button: the conversation open only.
    check(&mut window, rows[3]).await;
    let open_now = window.opened().map(|(_, o)| o.conversation).unwrap();
    click(&mut window, "reader:trash").await;
    assert!(window.trash_ask().is_none());
    assert_eq!(
        asked(&fake).last(),
        Some(&Some((GestureKind::Trash, vec![open_now])))
    );
    assert_eq!(window.list().checked(), [rows[3]]);
}

/// A plain server gets the reader's "Corbeille" and its key only with
/// UIDPLUS and a `\Trash` mailbox (triage.md, sections 11 and 12), as the
/// gesture itself; a conversation in Spam never gets it.
#[tokio::test]
async fn no_corbeille_in_the_reader_where_the_server_has_no_trash() {
    let bench = Bench::new();
    let (mut window, fake, _link, rows) = inbox(&bench, Scheme::Light).await;
    let plain = crate::common::accounts_with(|accounts| {
        let travail = accounts.iter_mut().find(|a| a.id == id("travail")).unwrap();
        travail.settings.as_mut().unwrap().provider = owl_config::Provider::Imap;
    });
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(plain))),
    )
    .await;
    open(&mut window, rows[0]).await;
    let uidplus = |on: bool| {
        bench
            .sql("travail")
            .execute("UPDATE meta SET server_uidplus = ?1", [on])
            .unwrap();
    };

    // No `\Trash` mailbox.
    assert!(has(&window, "reader:archive") && !has(&window, "reader:trash"));
    key(&mut window, Key::Trash).await;
    // A `\Trash` mailbox, no UIDPLUS.
    mailbox(&bench, ("Trash", "\\Trash"));
    uidplus(false);
    changed(&mut window).await;
    assert!(!has(&window, "reader:trash"), "{:?}", bar(&window));
    key(&mut window, Key::Trash).await;
    assert_eq!(asked(&fake), [], "nothing it cannot do is asked");
    assert!(window.trash_ask().is_none());
    // Both.
    uidplus(true);
    changed(&mut window).await;
    assert!(has(&window, "reader:trash"), "{:?}", bar(&window));

    // In Spam: "Pas un spam" and "Non lu", no Corbeille, and `#` nothing.
    binned(&bench, SPAM, &rows[1..2]);
    changed(&mut window).await;
    update(&mut window, Message::Show(Place::Spam)).await;
    open(&mut window, rows[1]).await;
    assert_eq!(bar(&window), ["not-spam", "unread", "apart"]);
    key(&mut window, Key::Trash).await;
    assert_eq!(asked(&fake), []);
}

/// The bar's six on one line in a 1280 px window and in a wider one
/// (decided 2026-12-17), on two where it is narrower (the mockup's
/// `.rtool` wraps): "Pas pour les agents" under the first ones, its
/// separator before it, nothing cut.
#[tokio::test]
async fn the_reader_s_bar_is_one_line_at_1280_and_wraps_under_it() {
    use iced_test::selector::Candidate;

    let bench = Bench::new();
    let (mut window, _fake, _link, rows) = inbox(&bench, Scheme::Light).await;
    open(&mut window, rows[0]).await;
    let mut bounds = |size: (f32, f32)| {
        let _ = window.update(Message::Resized(iced::Size::new(size.0, size.1)));
        let mut ui = crate::common::simulator(&window, size);
        ["Plus tard", "Spam", "Pas pour les agents"].map(|words| {
            // In the reader: the sidebar's places say the same words.
            let bounds = ui
                .find(move |candidate: Candidate<'_>| match candidate {
                    Candidate::Text {
                        content, bounds, ..
                    } if content == words && bounds.x > READER => Some(bounds),
                    _ => None,
                })
                .unwrap_or_else(|e| panic!("{words} at {size:?}: {e:?}"));
            assert!(bounds.x + bounds.width <= size.0, "{words} is cut");
            bounds
        })
    };
    for size in [WIDE, USUAL] {
        let [first, spam, last] = bounds(size).map(|b| b.y);
        assert!(
            first == spam && spam == last,
            "one line at {size:?}: {first} {spam} {last}"
        );
    }
    let [first, spam, last] = bounds(NARROW);
    assert!(
        first.y == spam.y && last.y > first.y && last.y - first.y < 48.0,
        "two lines, the last button alone on the second: {first:?} {spam:?} {last:?}"
    );
    // Both words come after their button's margin and icon: the last
    // one's further in by what stands before its button, the separator.
    assert!(
        last.x - first.x > 8.0,
        "the separator before it: {first:?} {last:?}"
    );
}

/// Windows whose reader has the room for its bar on one line (French,
/// every button: about 622 px), the second with 25 px to spare, and one
/// where it takes two: the three panes, the reader 967, 647 then 607 px
/// wide. The bar wraps where the window is under about 1256 px.
const WIDE: (f32, f32) = (1600.0, 800.0);
const USUAL: (f32, f32) = (1280.0, 800.0);
const NARROW: (f32, f32) = (1240.0, 800.0);
/// Where the reader begins, after the sidebar and the list.
const READER: f32 = owl_window::sidebar::WIDTH + list::WIDTH;

/// The screenshots, beside the mockup's S53: the reader's bar with
/// "Corbeille" between "Non lu" and "Spam", on one line and on two, and
/// the toast after its button.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn reader_trash_shots() {
    use crate::shots::{scheme_name, shoot, shots};

    let dir = shots();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let bench = Bench::new();
        let (mut window, _fake, _link, rows) = inbox(&bench, scheme).await;
        let look = window.look();
        let name = scheme_name(scheme);
        open(&mut window, rows[0]).await;
        for (size, width) in [(WIDE, "wide"), (USUAL, "1280"), (NARROW, "narrow")] {
            let _ = window.update(Message::Resized(iced::Size::new(size.0, size.1)));
            shoot(
                &dir,
                &format!("reader-trash-{width}-{name}"),
                size,
                look,
                window.view(),
            );
        }
        let size = USUAL;
        let _ = window.update(Message::Resized(iced::Size::new(size.0, size.1)));
        click(&mut window, "reader:trash").await;
        shoot(
            &dir,
            &format!("reader-trash-toast-{name}"),
            size,
            look,
            window.view(),
        );
    }
}

/// The screenshots, beside the mockup's S52: the sidebar with Corbeille
/// before Spam; the Trash's list, a row under the pointer ("Remettre");
/// a trashed conversation open in the reader; two rows checked; the toast
/// after "Remettre".
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn trash_shots() {
    use crate::shots::{scheme_name, shoot, shoot_at, shots};

    let dir = shots();
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        let bench = Bench::new();
        let rows = world(&bench).await;
        binned(&bench, SPAM, &rows[7..9]);
        let (mut window, _fake, _link) = window_in(&bench, Lang::French, scheme).await;
        let look = window.look();
        let name = scheme_name(scheme);

        shoot(
            &dir,
            &format!("trash-sidebar-{name}"),
            size,
            look,
            window.view(),
        );

        update(&mut window, Message::Show(Place::Trash)).await;
        shoot_at(
            &dir,
            &format!("trash-list-hover-{name}"),
            size,
            look,
            window.view(),
            Some(iced::Point::new(500.0, 200.0)),
        );

        open(&mut window, rows[3]).await;
        shoot(
            &dir,
            &format!("trash-reader-{name}"),
            size,
            look,
            window.view(),
        );

        check(&mut window, rows[4]).await;
        check(&mut window, rows[5]).await;
        shoot(
            &dir,
            &format!("trash-checked-{name}"),
            size,
            look,
            window.view(),
        );

        update(&mut window, Message::List(list::Message::Uncheck)).await;
        click(&mut window, "reader:untrash").await;
        shoot(
            &dir,
            &format!("trash-put-back-{name}"),
            size,
            look,
            window.view(),
        );
    }
}
