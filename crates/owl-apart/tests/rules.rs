//! Every rule against its fixtures, and the rules' version against the
//! file.

use std::collections::BTreeSet;
use std::path::Path;

use owl_apart::{Message, Parsing, Rules, Verdict};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// `rules.toml`'s hash at each version: a change to the file without a new
/// version fails here, so stored messages are always checked again.
const PINNED: &[(u32, &str)] = &[
    (
        1,
        "7cc83e1460279535448c7a433259229232d261471fa75d6fcb07986a5cc58e12",
    ),
    // Codes written in groups of digits (#49's follow-up).
    (
        2,
        "6a4766fffd79209d8d28e00abd89e3669bc8f3791fbdd3cd491bb14b1cf0bc10",
    ),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Fixtures {
    trips: Vec<Case>,
    near_misses: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Case {
    lang: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    visible: String,
    #[serde(default)]
    hidden: String,
    #[serde(default)]
    attachments: Vec<String>,
    #[serde(default)]
    content_types: Vec<String>,
    #[serde(default)]
    parsing: Option<String>,
}

impl Case {
    fn verdict(&self, rules: &Rules) -> Verdict {
        let names: Vec<&str> = self.attachments.iter().map(String::as_str).collect();
        let types: Vec<&str> = self.content_types.iter().map(String::as_str).collect();
        let parsing = match self.parsing.as_deref() {
            None | Some("whole") => Parsing::Whole,
            Some("damaged") => Parsing::Damaged,
            Some("failed") => Parsing::Failed,
            Some(other) => panic!("parsing = {other:?}"),
        };
        rules.check(&Message {
            subject: &self.subject,
            visible_text: &self.visible,
            hidden_text: &self.hidden,
            attachment_names: &names,
            content_types: &types,
            parsing,
        })
    }
}

fn fixtures_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures"))
}

#[test]
fn every_rule_trips_on_its_fixtures_and_not_on_its_near_misses() {
    let rules = Rules::builtin().unwrap();
    for (id, _) in rules.ids() {
        let path = fixtures_dir().join(format!("{id}.toml"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{id} has no fixtures at {}: {e}", path.display()));
        let fixtures: Fixtures =
            toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for (cases, what) in [
            (&fixtures.trips, "trip"),
            (&fixtures.near_misses, "near miss"),
        ] {
            let langs: BTreeSet<&str> = cases.iter().map(|c| c.lang.as_str()).collect();
            assert_eq!(
                langs,
                BTreeSet::from(["en", "fr"]),
                "{id}: a {what} in French and one in English"
            );
        }
        for case in &fixtures.trips {
            let verdict = case.verdict(&rules);
            assert!(
                verdict.rules.iter().any(|r| r == id),
                "{id} does not trip on {:?} / {:?}: {verdict:?}",
                case.subject,
                case.visible
            );
        }
        for case in &fixtures.near_misses {
            let verdict = case.verdict(&rules);
            assert_eq!(
                verdict,
                Verdict::default(),
                "{id}'s near miss trips: {:?} / {:?}",
                case.subject,
                case.visible
            );
        }
    }
}

#[test]
fn every_fixture_file_is_a_rule_s() {
    let rules = Rules::builtin().unwrap();
    let ids: BTreeSet<String> = rules.ids().map(|(id, _)| format!("{id}.toml")).collect();
    for entry in std::fs::read_dir(fixtures_dir()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            name == "SOURCE" || ids.contains(&name),
            "fixtures/{name} names no rule"
        );
    }
}

#[test]
fn the_version_is_bumped_with_the_rules() {
    let rules = Rules::builtin().unwrap();
    let file = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("rules.toml")).unwrap();
    let hash: String = Sha256::digest(&file)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let pinned = PINNED
        .iter()
        .find(|(version, _)| *version == rules.version())
        .map(|(_, hash)| *hash);
    assert_eq!(
        pinned,
        Some(hash.as_str()),
        "rules.toml changed at version {}: bump its version (every stored message is \
         checked again) and pin the new hash here",
        rules.version()
    );
    let newest = PINNED.iter().map(|(v, _)| *v).max();
    assert_eq!(
        newest,
        Some(rules.version()),
        "the newest pinned version is the file's"
    );
}
