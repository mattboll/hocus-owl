//! Section 2's forms: each part's meaning, negation and span.

use crate::{clock, parsed};

#[test]
fn every_form_parses_with_its_span() {
    let table: &[(&str, &[&str])] = &[
        ("devis", &["word(devis) 0..5"]),
        ("\"revue de sprint\"", &["phrase(revue de sprint) 0..17"]),
        ("fact*", &["prefix(fact) 0..5"]),
        (
            "vauquois -from:noreply",
            &["word(vauquois) 0..8", "-from:word(noreply) 9..22"],
        ),
        (
            "from:ateliers-vauquois.example",
            &["from:word(ateliers-vauquois.example) 0..30"],
        ),
        ("from:hel*", &["from:prefix(hel) 0..9"]),
        ("to:helene", &["to:word(helene) 0..9"]),
        (
            "subject:\"compte rendu\"",
            &["subject:phrase(compte rendu) 0..22"],
        ),
        ("filename:pdf", &["filename:word(pdf) 0..12"]),
        ("has:attachment", &["has:attachment 0..14"]),
        (
            "is:unread is:read is:waiting",
            &["is:unread 0..9", "is:read 10..17", "is:waiting 18..28"],
        ),
        (
            "in:inbox in:sent in:drafts in:trash in:spam in:anywhere",
            &[
                "in:inbox 0..8",
                "in:sent 9..16",
                "in:drafts 17..26",
                "in:trash 27..35",
                "in:spam 36..43",
                "in:anywhere 44..55",
            ],
        ),
        ("label:projets/ete", &["label:label(projets/ete) 0..17"]),
        (
            "after:2016 before:2018-07",
            &[
                "after:after(2016-01-01) 0..10",
                "before:before(2018-07-01) 11..25",
            ],
        ),
        ("newer_than:2w", &["newer_than:after(2026-11-07) 0..13"]),
        (
            "is:waiting older_than:7d newer_than:90d",
            &[
                "is:waiting 0..10",
                "older_than:before(2026-11-14) 11..24",
                "newer_than:after(2026-08-23) 25..39",
            ],
        ),
        // Negation, before a word, a phrase, a prefix or an operator.
        ("-\"revue de sprint\"", &["-phrase(revue de sprint) 0..18"]),
        ("-fact*", &["-prefix(fact) 0..6"]),
        ("-has:attachment", &["-has:attachment 0..15"]),
        ("-in:trash", &["-in:trash 0..9"]),
    ];
    for (input, expected) in table {
        assert_eq!(parsed(input, clock()), *expected, "{input:?}");
    }
}

#[test]
fn operators_take_any_case() {
    assert_eq!(
        parsed("FROM:Helene Is:UNREAD Has:Attachment", clock()),
        [
            "from:word(Helene) 0..11",
            "is:unread 12..21",
            "has:attachment 22..36"
        ]
    );
}

#[test]
fn a_word_and_a_colon_that_is_no_operator_is_a_word() {
    assert_eq!(
        parsed("https://x.example Re: devis foo:bar", clock()),
        [
            "word(https://x.example) 0..17",
            "word(Re:) 18..21",
            "word(devis) 22..27",
            "word(foo:bar) 28..35"
        ]
    );
}

#[test]
fn quotes_hold_spaces_and_an_unclosed_one_runs_to_the_end() {
    // "Hélène" is 8 bytes: spans count bytes.
    assert_eq!(
        parsed("from:\"Hélène Vauquois\"", clock()),
        ["from:phrase(Hélène Vauquois) 0..24"]
    );
    assert_eq!(
        parsed("subject:\"compte rendu", clock()),
        ["subject:phrase(compte rendu) 0..21"]
    );
    assert_eq!(
        parsed("devis \"revue de", clock()),
        ["word(devis) 0..5", "phrase(revue de) 6..15"]
    );
    // Inside quotes, parentheses are text.
    assert_eq!(
        parsed("\"devis (v2)\"", clock()),
        ["phrase(devis (v2)) 0..12"]
    );
}

#[test]
fn what_holds_nothing_to_search_is_left_out() {
    assert_eq!(
        parsed("devis - & \"\" v2", clock()),
        ["word(devis) 0..5", "word(v2) 13..15"]
    );
}

#[test]
fn identifiers_stay_one_word_for_the_store_to_fold() {
    assert_eq!(
        parsed("FA-2019-00123 00123 jean.dupont@acme.example", clock()),
        [
            "word(FA-2019-00123) 0..13",
            "word(00123) 14..19",
            "word(jean.dupont@acme.example) 20..44"
        ]
    );
}

#[test]
fn only_upper_case_or_is_refused() {
    // "or" is a word in English and in French.
    assert_eq!(
        parsed("devis or facture", clock()),
        ["word(devis) 0..5", "word(or) 6..8", "word(facture) 9..16"]
    );
}

#[test]
fn values_are_kept_as_typed_for_the_chips() {
    let query = owl_query::parse(
        "subject:\"compte rendu\" older_than:7d after:mars 2024 -fact*",
        clock(),
    )
    .unwrap();
    let values: Vec<&str> = query.parts.iter().map(|p| p.value.as_str()).collect();
    assert_eq!(values, ["compte rendu", "7d", "mars 2024", "fact*"]);
}

#[test]
fn thirty_two_parts_and_a_thousand_characters_are_allowed() {
    let words: Vec<String> = (1..=32).map(|n| format!("w{n}")).collect();
    assert_eq!(parsed(&words.join(" "), clock()).len(), 32);
    let long = format!("{} b", "a".repeat(998));
    assert_eq!(long.chars().count(), 1000);
    assert_eq!(parsed(&long, clock()).len(), 2);
}
