//! The wire format of every request, pinned: each line of
//! `fixtures/requests.jsonl` reads and is written back the same, so that
//! moving the requests' code (issue #257) cannot change what crosses the
//! socket. That every request has its line is the crate's own test
//! (`names.rs`), which knows every request's name.

use std::collections::BTreeSet;

use owl_link::ClientLine;
use serde_json::Value;

const LINES: &str = include_str!("fixtures/requests.jsonl");

#[test]
fn every_request_line_reads_and_writes_back_unchanged() {
    let mut names = BTreeSet::new();
    for line in LINES.lines() {
        let sent: Value = serde_json::from_str(line).unwrap();
        let (id, request) =
            ClientLine::parse_request(line).unwrap_or_else(|e| panic!("{line}: {e:?}"));
        let written = ClientLine::Request {
            id,
            request: Box::new(request),
        }
        .to_line();
        let written: Value = serde_json::from_str(&written).unwrap();
        assert_eq!(written, sent, "{line}");
        names.insert(sent["req"].as_str().unwrap().to_owned());
    }
    assert_eq!(names.len(), 58, "{names:?}");
}
