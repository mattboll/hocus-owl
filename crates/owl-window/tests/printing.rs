//! Printing (#268, gmail-misses.md section 4; the mockup's S59), with the
//! reader process running and a fake Print portal on the bench's bus:
//! Ctrl+P shows the desktop's dialog, the reader makes the PDF on the
//! paper it answered while a toast says so, and the desktop is handed a
//! PDF it can read, the folded mails' text in it, with the dialog's
//! token; a cancelled dialog prints nothing and says nothing.

use iced::keyboard::Modifiers;
use owl_bench::{Dialog, FakePrint, PRINT_TOKEN, Sandbox};
use owl_window::Window;

use crate::keyboard::Layout;
use crate::reader::{Scene, scene_printing};

const SUBJECT: &str = "Devis pour la refonte du portail client";
const PREPARING: &str = "Préparation de l’impression…";

/// What the toast says, if one shows.
fn toast(w: &Window) -> Option<String> {
    w.toast().map(|t| t.words.clone())
}

/// Ctrl+P, as a French keyboard gives it.
fn ctrl_p(s: &mut Scene) {
    let message =
        s.w.window
            .key_pressed(Layout::French.holding(Modifiers::CTRL, "p"))
            .expect("Ctrl+P is read");
    s.w.update(message);
}

#[tokio::test]
async fn ctrl_p_hands_the_desktop_a_readable_pdf_with_the_dialog_s_token() {
    let bus_box = Sandbox::new();
    let bus = bus_box.bus();
    let fake = FakePrint::start(&bus, Dialog::Print);
    let mut s = scene_printing(bus.address()).await;
    s.open("inbox-01-lenoir.eml").await;

    ctrl_p(&mut s);
    s.w.until("the toast while the reader makes it", |w| {
        toast(w).as_deref() == Some(PREPARING)
    })
    .await;
    assert_eq!(fake.prepared(), [SUBJECT]);
    s.w.until("handed to the desktop", |_| !fake.printed().is_empty())
        .await;
    s.w.settled().await;

    let printed = fake.printed();
    assert_eq!(printed.len(), 1, "one print");
    let printed = &printed[0];
    assert_eq!(
        printed.token,
        Some(PRINT_TOKEN),
        "the dialog not shown twice"
    );
    assert_eq!(printed.title, SUBJECT);
    let text = pdf_extract::extract_text_from_mem(&printed.bytes).expect("a PDF one can read");
    assert!(text.contains(SUBJECT), "{text}");
    // Every mail, the folded ones read from the store for it.
    assert!(text.contains("Voici la version 2"), "{text}");
    assert!(text.contains("Deux questions avant de signer"), "{text}");
    // The desktop shows its own job: the toast is gone.
    assert_eq!(toast(&s.w.window), None);
}

#[tokio::test]
async fn a_cancelled_dialog_prints_nothing_and_says_nothing() {
    let bus_box = Sandbox::new();
    let bus = bus_box.bus();
    let fake = FakePrint::start(&bus, Dialog::Cancel);
    let mut s = scene_printing(bus.address()).await;
    s.open("inbox-01-lenoir.eml").await;

    ctrl_p(&mut s);
    s.w.until("the dialog shown", |_| !fake.prepared().is_empty())
        .await;
    s.w.settled().await;
    assert!(fake.printed().is_empty(), "nothing printed");
    assert_eq!(toast(&s.w.window), None, "no toast");

    // Asked again, printed this time: a cancelled dialog left nothing
    // that holds the next.
    fake.answer(Dialog::Print);
    ctrl_p(&mut s);
    s.w.until("handed to the desktop", |_| !fake.printed().is_empty())
        .await;
    assert_eq!(fake.prepared().len(), 2);
}
