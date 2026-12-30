//! Every problem's words and span.

use crate::clock;

const DATES: &str = "2024-03-05, 05/03/2024, mars 2024 or 2024";

fn refused(input: &str) -> (std::ops::Range<usize>, String) {
    match owl_query::parse(input, clock()) {
        Ok(query) => panic!("{input:?} parsed: {query:?}"),
        Err(e) => (e.span.clone(), e.to_string()),
    }
}

#[test]
fn every_problem_says_what_to_do_and_where() {
    let empty = "Type a word or a filter.";
    let table: &[(&str, std::ops::Range<usize>, &str)] = &[
        ("", 0..0, empty),
        ("   ", 0..3, empty),
        ("- & *", 0..5, empty),
        ("devis OR", 6..8, "OR needs a word on each side."),
        ("OR devis", 0..2, "OR needs a word on each side."),
        ("a OR OR b", 2..4, "OR needs a word on each side."),
        ("(a OR) b", 3..5, "OR needs a word on each side."),
        ("AND devis", 0..3, "AND needs a word on each side."),
        ("a AND", 2..5, "AND needs a word on each side."),
        ("(devis", 0..6, "A parenthesis is not closed."),
        ("a (b (c) d", 2..10, "A parenthesis is not closed."),
        ("from:(a", 0..7, "A parenthesis is not closed."),
        ("{a b", 0..4, "A brace is not closed."),
        (
            "devis)",
            5..6,
            "This parenthesis closes one that was never opened.",
        ),
        (
            "(a b}",
            4..5,
            "This brace closes one that was never opened.",
        ),
        (
            "a () b",
            2..4,
            "An empty group searches nothing: put a word in it or remove it.",
        ),
        (
            "{& -}",
            0..5,
            "An empty group searches nothing: put a word in it or remove it.",
        ),
        (
            "devis foo(bar",
            6..13,
            "A parenthesis or a brace inside a word: put the word in quotes, such as \"f(x)\".",
        ),
        (
            "-a}b",
            0..4,
            "A parenthesis or a brace inside a word: put the word in quotes, such as \"f(x)\".",
        ),
        (
            "from:(amy to:x)",
            10..14,
            "Inside a filter's group, only words, such as from:(helene OR camille).",
        ),
        (
            "{a AND b}",
            3..6,
            "Between braces, each word is one choice: AND has no place there.",
        ),
        (
            "from:",
            0..5,
            "from: needs a name or an address, such as from:helene or from:ateliers-vauquois.example.",
        ),
        (
            "to:",
            0..3,
            "to: needs a name or an address, such as to:helene.",
        ),
        (
            "subject:\"\"",
            0..10,
            "subject: needs a word, or words in quotes, such as subject:\"compte rendu\".",
        ),
        (
            "filename:",
            0..9,
            "filename: needs a name or an extension, such as filename:pdf.",
        ),
        (
            "label:",
            0..6,
            "label: needs a label, such as label:projets/ete.",
        ),
        ("has:pdf", 0..7, "has: takes attachment."),
        ("is:starred", 0..10, "is: takes unread or read."),
        // Dropped with S26 (2026-11-22): refused, not searched as a word.
        ("is:waiting", 0..10, "is: takes unread or read."),
        (
            "in:archive",
            0..10,
            "in: takes inbox, sent, drafts, trash, spam or anywhere.",
        ),
        (
            "older_than:7",
            0..12,
            "older_than: needs an age such as 7d (days), 2w (weeks), 3m (months) or 1y (years).",
        ),
        (
            "newer_than:2x",
            0..13,
            "newer_than: needs an age such as 7d (days), 2w (weeks), 3m (months) or 1y (years).",
        ),
        // The span is the part at fault, its `-` included.
        ("devis -is:nope", 6..14, "is: takes unread or read."),
    ];
    for (input, span, words) in table {
        assert_eq!(
            refused(input),
            (span.clone(), words.to_string()),
            "{input:?}"
        );
    }
}

#[test]
fn a_date_operator_alone_or_with_an_impossible_date_is_refused() {
    assert_eq!(
        refused("before:"),
        (0..7, format!("before: needs a date such as {DATES}."))
    );
    assert_eq!(
        refused("devis before:31/02/2024"),
        (
            6..23,
            format!("before: needs a date such as {DATES}; 31/02/2024 is not a date.")
        )
    );
    for input in [
        "after:29/02/2023",
        "after:2024-13",
        "after:32/01/2024",
        "after:03/05",
        "after:mars",
        "after:5 mars",
        "after:\"mars\"",
        "after:12/03/2024x",
        "after:2024-03/05",
    ] {
        let (_, words) = refused(input);
        assert!(words.ends_with("is not a date."), "{input:?}: {words}");
    }
}

#[test]
fn two_digit_years_are_refused_never_guessed() {
    assert_eq!(
        refused("after:5/3/24"),
        (
            0..12,
            "after: needs the year in four digits, such as 05/03/2024; 5/3/24 could be more than one date."
                .to_owned()
        )
    );
    assert_eq!(
        refused("after:24-03-05").1,
        "after: needs the year in four digits, such as 05/03/2024; 24-03-05 could be more than one date."
    );
    // Without quotes, the month and the year are read together.
    assert_eq!(
        refused("after:mars 24 devis"),
        (
            0..13,
            "after: needs the year in four digits, such as 05/03/2024; mars 24 could be more than one date."
                .to_owned()
        )
    );
}

#[test]
fn more_than_a_thousand_characters_is_refused_from_the_first_too_many() {
    let input = "é".repeat(1001);
    assert_eq!(
        refused(&input),
        (
            2000..2002,
            "A search holds at most 1,000 characters.".to_owned()
        )
    );
}

#[test]
fn a_thirty_third_part_is_refused() {
    let words: Vec<String> = (1..=33).map(|n| format!("w{n}")).collect();
    let input = words.join(" ");
    let start = input.find("w33").unwrap();
    assert_eq!(
        refused(&input),
        (
            start..input.len(),
            "A search holds at most 32 words and filters.".to_owned()
        )
    );
}

/// The window says them in the session's language: the catalogue's words,
/// keyed by the problem.
#[test]
fn every_problem_has_its_french_words() {
    let french = |input: &str| match owl_query::parse(input, clock()) {
        Ok(query) => panic!("{input:?} parsed: {query:?}"),
        Err(e) => e.problem.words(owl_words::Lang::French),
    };
    assert_eq!(french(""), "Tape un mot ou un filtre.");
    assert_eq!(
        french(&"é".repeat(1001)),
        "Une recherche tient en 1\u{202F}000 caractères au plus."
    );
    assert_eq!(
        french("devis before:31/02/2024"),
        "before: veut une date comme 2024-03-05, 05/03/2024, mars 2024 ou 2024\u{202F}; \
         31/02/2024 n’est pas une date."
    );
    assert_eq!(french("devis OR"), "OR attend un mot de chaque côté.");
    assert_eq!(french("(devis"), "Une parenthèse n’est pas fermée.");
    assert_eq!(french("{devis"), "Une accolade n’est pas fermée.");
    assert_eq!(
        french("devis)"),
        "Cette parenthèse ferme sans avoir été ouverte."
    );
    assert_eq!(
        french(&format!("{}a{}", "(".repeat(9), ")".repeat(9))),
        "Les groupes s’emboîtent sur 8 niveaux au plus."
    );
}
