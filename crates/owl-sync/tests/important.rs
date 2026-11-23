//! The mark set or taken off by "the phone" (triage.md, section 9; ticket
//! 6.7): read by a catch-up, it gives or takes the red dot, and the reason
//! says only its label, since no record of this computer's set it. On
//! Gmail hocus-owl's label, on a plain server the keyword `$Important`.

use owl_bench::Sandbox;
use owl_store::{Important, Reader};

use crate::bench::account;
use crate::sending::{Kind, Lot};

/// The mark's red dot as readers show it: the tray's count, the row's dot,
/// the reason.
fn dot(lot: &Lot<'_>, seed: u32) -> (u64, bool, Option<Important>) {
    let reader = Reader::open(&lot.bench.store, &account()).unwrap();
    let conversation = lot.conversation(seed, 1);
    let row = reader
        .rows(&[(conversation, lot.local(seed, 1))], None)
        .unwrap()
        .remove(0);
    (
        reader.inbox_unread().unwrap().important,
        row.important,
        reader.important(conversation).unwrap(),
    )
}

async fn the_phone_s_mark(kind: Kind, seed: u32, mark: &str) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let uid = lot.seed(seed, 1)[0];
    lot.copy().await;
    assert_eq!(dot(&lot, seed), (0, false, None), "not written directly");

    let phone = lot.bench.dovecot.phone();
    if lot.gmail() {
        phone.label("INBOX", uid, mark);
    } else {
        phone.flag("INBOX", uid, mark);
    }
    lot.catch_up().await;
    let marked = Important::Marked {
        by: None,
        label: mark.to_owned(),
    };
    assert_eq!(dot(&lot, seed), (1, true, Some(marked)));

    if lot.gmail() {
        phone.unlabel("INBOX", uid, mark);
    } else {
        phone.unflag("INBOX", uid, mark);
    }
    lot.catch_up().await;
    assert_eq!(dot(&lot, seed), (0, false, None));
}

#[tokio::test]
async fn the_phone_s_mark_on_gmail_gives_and_takes_the_dot() {
    the_phone_s_mark(Kind::Gmail, 91, "Marqué important").await;
}

#[tokio::test]
async fn the_phone_s_mark_on_a_plain_server_gives_and_takes_the_dot() {
    the_phone_s_mark(Kind::Plain, 92, "$Important").await;
}
