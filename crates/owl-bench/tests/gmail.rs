//! Tests on the Gmail test account: `#[ignore]`d, left out of CI's
//! profile, run on purpose only (CLAUDE.md, "Commands").

#[test]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
fn the_gate_opens_on_the_test_account() {
    let address = owl_bench::gmail_test_account();
    assert!(address.contains('@'), "{address}");
}
