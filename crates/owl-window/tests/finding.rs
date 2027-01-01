//! Find in the open mail (#267, gmail-misses.md section 3.2; the mockup's
//! S58), through the simulator with the reader process running: Ctrl+F's
//! field, the count over the conversation, Enter and Shift+Enter
//! wrapping, the folded mails and the folded history holding the words
//! opened and folded back when the field closes, "Aucun résultat", `t`
//! keeping the field; the current place in the first mail holding the
//! words once the folded ones answered; a folded mail holding them only
//! in hidden text left folded; the field for screen readers.

use owl_window::Message;
use owl_window::reader::{FindMsg, Key, Msg};

use crate::reader::{all_laid, history_is, mail_of, scene_find_hidden, scene_long, scene_quotes};

fn find(msg: FindMsg) -> Message {
    Message::Reader(Msg::Find(msg))
}

/// What the field says beside its words, once it says something.
fn said(w: &owl_window::Window) -> Option<String> {
    w.reader()
        .find_said()
        .map(|(s, _)| s)
        .filter(|s| !s.is_empty())
}

#[tokio::test]
async fn the_field_counts_over_the_conversation_and_opens_what_holds_the_words() {
    let mut s = scene_long().await;
    s.open("inbox-07-lenoir.eml").await;
    s.w.until("its open mails laid out", |w| all_laid(w, 9))
        .await;
    s.w.update(find(FindMsg::Open));
    assert!(s.w.window.reader().finding());
    assert_eq!(said(&s.w.window), None, "nothing typed, nothing said");

    // In the open mails only: the two of Thursday.
    s.w.update(find(FindMsg::Typed("JEUDI".to_owned())));
    s.w.until("1 of 2", |w| said(w).as_deref() == Some("1 sur 2"))
        .await;
    s.w.update(find(FindMsg::Step { back: false }));
    s.w.until("2 of 2", |w| said(w).as_deref() == Some("2 sur 2"))
        .await;
    // Wrapping, both ways.
    s.w.update(find(FindMsg::Step { back: false }));
    s.w.until("back to 1", |w| said(w).as_deref() == Some("1 sur 2"))
        .await;
    s.w.update(find(FindMsg::Step { back: true }));
    s.w.until("back to 2", |w| said(w).as_deref() == Some("2 sur 2"))
        .await;

    // "comptes": three folded mails hold it, and the one open.
    let folded = [
        "archive-02-lenoir.eml",
        "archive-03-martin.eml",
        "archive-05-martin.eml",
    ];
    let ids: Vec<_> = folded.iter().map(|f| s.mail(f)).collect();
    s.w.update(find(FindMsg::Typed("comptes".to_owned())));
    let opened = ids.clone();
    s.w.until("the folded ones holding it open", move |w| {
        opened
            .iter()
            .all(|m| mail_of(w, *m).is_some_and(|m| m.open))
            && all_laid(w, 9)
    })
    .await;
    s.w.until("1 of 4", |w| said(w).as_deref() == Some("1 sur 4"))
        .await;
    let untouched = s.mail("archive-04-lenoir.eml");
    assert!(!mail_of(&s.w.window, untouched).unwrap().open);

    // `t` keeps the field.
    s.w.update(Message::Reader(Msg::Key(Key::Plain)));
    assert!(s.w.window.reader().finding());

    // The user folds one and opens it again: it stays as they left it;
    // the others fold back.
    let kept = s.mail("archive-03-martin.eml");
    s.w.update(Message::Reader(Msg::Toggle(kept)));
    assert!(!mail_of(&s.w.window, kept).unwrap().open);
    // Past the double-click time: a press, not the double click's second.
    tokio::time::sleep(owl_window::reader::DOUBLE_CLICK).await;
    s.w.update(Message::Reader(Msg::Toggle(kept)));
    assert!(mail_of(&s.w.window, kept).unwrap().open);

    // Nothing found: said, nothing moves.
    s.w.update(find(FindMsg::Typed("acompte".to_owned())));
    s.w.until("no result", |w| {
        w.reader().find_said() == Some(("Aucun résultat".to_owned(), true))
    })
    .await;

    // Escape: the field closed, what it opened folded back.
    s.w.update(find(FindMsg::Close));
    assert!(!s.w.window.reader().finding());
    for (file, m) in folded.iter().zip(&ids) {
        let open = mail_of(&s.w.window, *m).unwrap().open;
        assert_eq!(open, *m == kept, "{file}");
    }
}

#[tokio::test]
async fn a_folded_history_holding_the_words_unfolds_then_folds_back() {
    let mut s = scene_quotes().await;
    s.open("inbox-quote-01-gmail.eml").await;
    let message = s.mail("inbox-quote-01-gmail.eml");
    s.w.until("the history folded", move |w| history_is(w, message, false))
        .await;
    s.w.update(find(FindMsg::Open));
    s.w.update(find(FindMsg::Typed("convenu".to_owned())));
    s.w.until("unfolded", move |w| history_is(w, message, true))
        .await;
    s.w.until("found in it", |w| {
        said(w).is_some_and(|s| s.starts_with("1 sur "))
    })
    .await;
    s.w.update(find(FindMsg::Close));
    s.w.until("folded back", move |w| history_is(w, message, false))
        .await;
}

/// The folded mails above holding the words open: the current place is
/// the first of them, marked and brought on screen there, not first in
/// the open mail and moved when they answered (the S58 shot's "1 sur 4"
/// with the open mail's place marked).
#[tokio::test]
async fn the_current_place_waits_for_the_folded_mails_above() {
    let mut s = scene_long().await;
    s.open("inbox-07-lenoir.eml").await;
    s.w.until("its open mails laid out", |w| all_laid(w, 9))
        .await;
    s.w.update(find(FindMsg::Open));
    // As the shot: the folded mails' texts read for an earlier word.
    s.w.update(find(FindMsg::Typed("jeudi".to_owned())));
    s.w.until("settled on jeudi", |w| w.reader().find_settled())
        .await;
    s.w.update(find(FindMsg::Typed("comptes".to_owned())));
    s.w.until("settled on comptes", |w| {
        w.reader().find_settled() && said(w).as_deref() == Some("1 sur 4")
    })
    .await;
    let first = s.mail("archive-02-lenoir.eml");
    let reader = s.w.window.reader();
    assert_eq!(reader.find_current(), Some(first), "marked there");
    assert_eq!(
        reader.find_revealed(),
        Some(first),
        "brought on screen there"
    );
}

/// Its text holds the words, but only where the reader does not show
/// them (near-white on white): the folded mail stays folded, and the
/// field says it found nothing.
#[tokio::test]
async fn a_folded_mail_holding_the_words_only_hidden_stays_folded() {
    let mut s = scene_find_hidden().await;
    s.open("inbox-hidden-02-lenoir.eml").await;
    let folded = s.mail("archive-hidden-01-lenoir.eml");
    s.w.until("its open mail laid out", |w| all_laid(w, 2))
        .await;
    assert!(!mail_of(&s.w.window, folded).unwrap().open);
    s.w.update(find(FindMsg::Open));
    s.w.update(find(FindMsg::Typed("bergamote".to_owned())));
    s.w.until("no result", |w| {
        w.reader().find_said() == Some(("Aucun résultat".to_owned(), true))
    })
    .await;
    assert!(!mail_of(&s.w.window, folded).unwrap().open, "left folded");
    // A word it shows opens it.
    s.w.update(find(FindMsg::Typed("janvier".to_owned())));
    s.w.until("1 of 1", |w| said(w).as_deref() == Some("1 sur 1"))
        .await;
    assert!(mail_of(&s.w.window, folded).unwrap().open);
}

/// Spec 3.2: the field a named text field holding the keyboard, the
/// count a polite live region, ↑ ↓ ✕ buttons a screen reader clicks.
#[tokio::test]
async fn the_field_says_its_count_to_screen_readers() {
    use owl_window::a11y::{Act, Role};
    let mut s = scene_long().await;
    s.open("inbox-07-lenoir.eml").await;
    s.w.until("its open mails laid out", |w| all_laid(w, 9))
        .await;
    s.w.update(find(FindMsg::Open));
    s.w.update(find(FindMsg::Typed("jeudi".to_owned())));
    s.w.until("1 of 2", |w| said(w).as_deref() == Some("1 sur 2"))
        .await;
    let (tree, _) = s.w.window.accessible();
    let node = |key: &str| {
        tree.find(key)
            .unwrap_or_else(|| panic!("no node {key} in:\n{}", tree.dump()))
    };
    let field = node("reader:find");
    assert_eq!(field.role, Role::TextField);
    assert_eq!(field.name, "Chercher dans cette conversation");
    assert_eq!(field.value.as_deref(), Some("jeudi"));
    assert_eq!(tree.focus.as_deref(), Some("reader:find"));
    let count = node("reader:find:count");
    assert_eq!((count.role, count.polite), (Role::Status, true));
    assert_eq!(count.name, "1 sur 2");
    for key in [
        "reader:find:previous",
        "reader:find:next",
        "reader:find:close",
    ] {
        let button = node(key);
        assert_eq!(button.role, Role::Button, "{key}");
        assert!(button.acts.contains(&Act::Click), "{key}");
    }
    // A step said anew.
    s.w.update(find(FindMsg::Step { back: false }));
    s.w.until("2 of 2", |w| said(w).as_deref() == Some("2 sur 2"))
        .await;
    let (tree, _) = s.w.window.accessible();
    assert_eq!(tree.find("reader:find:count").unwrap().name, "2 sur 2");
    crate::described::same_controls(&mut s.w.window).await;
}
