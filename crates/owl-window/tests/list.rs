//! The list (window-reading.md, section 5) on the world's Travail: folds
//! listing every mail, `j` and `k` over rows, folds and a fold's mails, a
//! `changed` while scrolled keeping the first row on screen.

use iced::Size;
use owl_store::EntryKind;
use owl_window::clock::Clock;
use owl_window::list::{Item, Key, List, Message, Place, Spot};
use owl_window::stores::Store;

use crate::common::{Bench, drive, id, put_mail};

const TRAVAIL: &str = "alex.martin@ondine.example";

async fn inbox(bench: &Bench) -> List {
    let store = Store::open(id("travail"), bench.store_dir("travail"))
        .await
        .unwrap();
    let mut list = List::new(Clock::mockup());
    let task = list.show(id("travail"), store, None, Place::Inbox);
    drive(task, |m| list.update(m)).await;
    list
}

async fn press(list: &mut List, message: Message) {
    let task = list.update(message);
    drive(task, |m| list.update(m)).await;
}

#[tokio::test]
async fn folds_list_every_mail_and_a_source_alone_stays_a_row() {
    let bench = Bench::new();
    bench.seed_world("travail", TRAVAIL);
    let mut list = inbox(&bench).await;
    let folds = &list.listing().folds;
    let mut sizes: Vec<(String, usize)> = folds
        .iter()
        .map(|f| (f.title.clone(), f.mails.len()))
        .collect();
    sizes.sort();
    // The forges' two sources; the newsletter, Nimbus, Kanbo and the HR
    // list are alone of their source: rows.
    assert_eq!(
        sizes,
        vec![
            ("ondine/atelier-api".to_owned(), 4),
            ("portail-client".to_owned(), 3)
        ]
    );
    let rows = list
        .listing()
        .entries
        .iter()
        .filter(|e| matches!(e.kind, EntryKind::Conversation { .. }))
        .count();
    // 17 in the inbox: Gérard's two in one conversation, 7 folded.
    assert_eq!(rows, 9);

    // Opened, a fold shows each of its mails.
    let source = folds
        .iter()
        .find(|f| f.mails.len() == 4)
        .unwrap()
        .source
        .clone();
    press(&mut list, Message::Press(Spot::Fold(source))).await;
    let mails = list
        .items()
        .iter()
        .filter(|i| matches!(i, Item::Mail(..)))
        .count();
    assert_eq!(mails, 4);
    assert!(list.items().iter().any(|i| matches!(i, Item::End(_))));
}

#[tokio::test]
async fn j_and_k_walk_rows_folds_and_a_fold_s_mails() {
    let bench = Bench::new();
    bench.seed_world("travail", TRAVAIL);
    let mut list = inbox(&bench).await;
    let key = |key| Message::Key(key);

    // The newest is GitHub's fold (8:48): the cursor on it, no
    // conversation in the reader.
    press(&mut list, key(Key::Next)).await;
    let Some(Spot::Fold(github)) = list.cursor().cloned() else {
        panic!("not on a fold: {:?}", list.cursor());
    };
    assert_eq!(list.opened(), None);

    // → opens it; j goes into its mails, opening each.
    press(&mut list, key(Key::Expand)).await;
    press(&mut list, key(Key::Next)).await;
    let Some(Spot::Mail(mail)) = list.cursor().cloned() else {
        panic!("not in the fold: {:?}", list.cursor());
    };
    assert_eq!(list.opened().map(|o| o.message), Some(mail));
    press(&mut list, key(Key::Next)).await;
    assert!(matches!(list.cursor(), Some(Spot::Mail(m)) if *m != mail));
    // k back up, to the fold's head.
    press(&mut list, key(Key::Previous)).await;
    press(&mut list, key(Key::Previous)).await;
    assert_eq!(list.cursor(), Some(&Spot::Fold(github.clone())));

    // ← from a mail closes the fold, the cursor on its head.
    press(&mut list, key(Key::Next)).await;
    press(&mut list, key(Key::Collapse)).await;
    assert_eq!(list.cursor(), Some(&Spot::Fold(github.clone())));
    assert!(!list.items().iter().any(|i| matches!(i, Item::Mail(..))));

    // Past GitLab's fold, Gérard's conversation (8:31), opened; u leaves
    // the reader, the cursor stays.
    press(&mut list, key(Key::Next)).await;
    assert!(matches!(list.cursor(), Some(Spot::Fold(s)) if *s != github));
    press(&mut list, key(Key::Next)).await;
    let Some(Spot::Conversation(gerard)) = list.cursor().cloned() else {
        panic!("not on a row: {:?}", list.cursor());
    };
    assert_eq!(list.opened().map(|o| o.conversation), Some(gerard));
    press(&mut list, key(Key::Back)).await;
    assert_eq!(list.opened(), None);
    assert_eq!(list.cursor(), Some(&Spot::Conversation(gerard)));
    // Enter opens it again.
    press(&mut list, key(Key::Open)).await;
    assert_eq!(list.opened().map(|o| o.conversation), Some(gerard));

    // Enter on a fold opens it.
    press(&mut list, key(Key::Previous)).await;
    press(&mut list, key(Key::Open)).await;
    assert!(list.items().iter().any(|i| matches!(i, Item::Mail(..))));

    // k from the top stays there.
    let mut top = inbox(&bench).await;
    press(&mut top, key(Key::Previous)).await;
    assert_eq!(top.cursor(), None);
}

#[tokio::test]
async fn a_change_while_scrolled_keeps_the_first_row_on_screen() {
    let bench = Bench::new();
    bench.seed_world("travail", TRAVAIL);
    let mut list = inbox(&bench).await;
    // A short list, scrolled to a row in the middle of the inbox, a few
    // pixels under the top.
    press(&mut list, Message::Resized(Size::new(400.0, 160.0))).await;
    let at = list
        .items()
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(i, Item::Row(_)))
        .nth(5)
        .map(|(n, _)| n)
        .unwrap();
    let offset = list.heights().top(at) - 12.0;
    press(
        &mut list,
        Message::Scrolled {
            offset,
            height: 160.0,
        },
    )
    .await;
    // The row above it shows its bottom: that is the first on screen.
    let first = list.first_visible().unwrap();
    let shown = list.heights().at(offset);
    assert_eq!(shown, at - 1);
    let before = list.heights().top(shown) - list.offset();

    // Two new mails at the top of the inbox (they came this morning,
    // after the world's).
    {
        let mut store = bench.writer("travail");
        for (n, uid) in [(1, 101), (2, 102)] {
            let raw = format!(
                "From: Nadia Petit <nadia.petit@ondine.example>\r\n\
                 To: Alex Martin <alex.martin@ondine.example>\r\n\
                 Subject: Nouveau {n}\r\n\
                 Date: Thu, 26 Nov 2026 08:5{n}:00 +0100\r\n\
                 Message-ID: <nouveau-{n}@ondine.example>\r\n\
                 MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
                 Bonjour.\r\n"
            );
            put_mail(&mut store, TRAVAIL, raw.as_bytes(), uid, "inbox-new.eml");
        }
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    let task = list.changed();
    drive(task, |m| list.update(m)).await;

    assert_eq!(list.listing().entries.len(), 13);
    assert_eq!(list.first_visible(), Some(first.clone()));
    let Spot::Conversation(conversation) = first else {
        panic!("not a row: {first:?}");
    };
    let now_at = list
        .items()
        .iter()
        .position(|i| match i {
            Item::Row(n) => matches!(
                list.listing().entries[*n].kind,
                EntryKind::Conversation { id, .. } if id == conversation
            ),
            _ => false,
        })
        .unwrap();
    assert!(list.offset() > offset, "the rows above pushed it down");
    assert_eq!(list.heights().top(now_at) - list.offset(), before);
}

/// The empty inbox's drawing (smoothness.md, section 3.2): not with one
/// conversation, not before the first read, not in another list.
#[tokio::test]
async fn the_drawing_shows_on_the_inbox_read_and_empty_only() {
    let bench = Bench::new();
    bench.configure_world();
    drop(bench.writer("travail"));
    let store = Store::open(id("travail"), bench.store_dir("travail"))
        .await
        .unwrap();
    let mut list = List::new(Clock::mockup());
    let _unread = list.show(id("travail"), store.clone(), None, Place::Inbox);
    assert!(!list.asleep(false), "before the first read");
    let mut list = inbox(&bench).await;
    assert!(list.asleep(false));
    assert!(!list.asleep(true), "while the copy lists the mail");
    let task = list.show(id("travail"), store, None, Place::Sent);
    drive(task, |m| list.update(m)).await;
    assert!(!list.asleep(false), "Envoyés keeps its line");

    {
        let mut store = bench.writer("travail");
        let raw = b"From: Lea Roux <lea.roux@ondine.example>\r\n\
To: Alex Martin <alex.martin@ondine.example>\r\n\
Subject: Salle\r\n\
Date: Thu, 26 Nov 2026 08:51:00 +0100\r\n\
Message-ID: <asleep-1@ondine.example>\r\n\
\r\n\
La salle 3.\r\n";
        put_mail(&mut store, TRAVAIL, raw, 1, "inbox-one");
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    let list = inbox(&bench).await;
    assert_eq!(list.listing().entries.len(), 1);
    assert!(!list.asleep(false), "one conversation: no drawing");
}
