//! The rules' version against their data files: a change to one without a
//! new version fails here, so stored messages always get their facts again.

use sha2::{Digest, Sha256};

/// The data files' hash at each version.
const PINNED: &[(u32, &str)] = &[
    (
        1,
        "74df06aa820dff2995ef049d299ccbdce7fbe5cbdd3fc0614310508121dbec40",
    ),
    // Off Gmail, the server's results only above every Received (#64's
    // follow-up): the data files did not change, the rule did.
    (
        2,
        "74df06aa820dff2995ef049d299ccbdce7fbe5cbdd3fc0614310508121dbec40",
    ),
    // A suspect mail is never direct (#71's follow-up): the rule changed,
    // not the data files.
    (
        3,
        "74df06aa820dff2995ef049d299ccbdce7fbe5cbdd3fc0614310508121dbec40",
    ),
    // How a mail offers to unsubscribe (#265): a new fact, the data files
    // unchanged.
    (
        4,
        "74df06aa820dff2995ef049d299ccbdce7fbe5cbdd3fc0614310508121dbec40",
    ),
];

#[test]
fn the_version_is_bumped_with_the_rules() {
    let mut hasher = Sha256::new();
    for file in ["src/no-reply.txt", "src/redirectors.txt"] {
        hasher.update(std::fs::read(format!("{}/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap());
    }
    let hash: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let pinned = PINNED
        .iter()
        .find(|(version, _)| *version == owl_facts::VERSION)
        .map(|(_, hash)| *hash);
    assert_eq!(
        pinned,
        Some(hash.as_str()),
        "the rules' data changed: bump owl_facts::VERSION and pin its hash here"
    );
}
