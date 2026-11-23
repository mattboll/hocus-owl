//! The Date's offset is the computer's (CONT-39): tests run in UTC, so
//! this one runs its check again in a child of its own, in Paris's time
//! zone, rather than change its own process's environment.

use std::process::Command;

/// What the child checks; set only in the child.
const CHILD: &str = "OWL_COMPOSE_PARIS_CHILD";

#[test]
fn cont_39_the_date_carries_the_local_offset() {
    // 2026-11-26 07:53 UTC.
    let at = 1_795_679_580;
    let here = owl_compose::local_date(at).unwrap();
    assert_eq!(here.offset().local_minus_utc(), 0, "tests run in UTC");
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "date::in_paris",
            "--exact",
            "--ignored",
            "--test-threads",
            "1",
        ])
        .env("TZ", "Europe/Paris")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "the check in Paris failed: {said}");
    // A name that matched nothing would pass too.
    assert!(said.contains("1 passed"), "{said}");
}

/// Run only by the test above, in Paris.
#[test]
#[ignore = "the child of cont_39_the_date_carries_the_local_offset"]
fn in_paris() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let date = owl_compose::local_date(1_795_679_580).unwrap();
    assert_eq!(date.to_rfc2822(), "Thu, 26 Nov 2026 08:53:00 +0100");
    // And in summer, an hour more.
    let july = owl_compose::local_date(1_783_000_000).unwrap();
    assert_eq!(july.offset().local_minus_utc(), 7200);
}
