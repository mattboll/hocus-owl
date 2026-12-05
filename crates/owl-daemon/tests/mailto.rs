//! `hocus-owl mailto:…`, as the desktop runs it (`Exec=hocus-owl %u`,
//! daily-use.md, section 6.3): with a window connected, it is told `show
//! {mailto}`; with none, the window is started with `--mailto`. The link
//! is the window's to read; nothing else happens to it here.

use std::process::Stdio;

use owl_link::Event;
use owl_types::Origin;
use tokio::time::timeout;

use crate::common::{Bench, WAIT};
use crate::tray::{started, window_program};

const LINK: &str = "mailto:helene@ateliers.example?subject=Devis&bcc=x@ateliers.example";

fn hocus_owl(bench: &Bench, link: &str) {
    let out = bench
        .sandbox
        .ours("hocus-owl")
        .arg(link)
        .stdin(Stdio::null())
        .output()
        .expect("hocus-owl runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_link_from_the_desktop_reaches_the_window_or_starts_it() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("travail", "Travail")]);
    let (program, log) = window_program(&bench);
    let daemon = bench
        .start_with(&[("OWL_TEST_WINDOW", program.to_str().unwrap())])
        .await;

    // No window: started on the link.
    hocus_owl(&bench, LINK);
    assert_eq!(started(&log).await, format!("started --mailto {LINK}\n"));

    // A window connected is told, and none is started.
    let window = daemon.connect(Origin::Window, None).await;
    hocus_owl(&bench, LINK);
    let event = timeout(WAIT, window.next_event()).await.unwrap();
    assert_eq!(
        event,
        Some(Event::Show {
            account: None,
            conversation: None,
            message: None,
            activation_token: None,
            sheet: None,
            place: None,
            outbox: None,
            mailto: Some(LINK.to_owned()),
        })
    );
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
    // The link is not the log's.
    assert!(!daemon.log().contains("helene@"), "{}", daemon.log());
    daemon.stop().await;
}
