//! The checker on our own tiny dictionaries (fixtures/dicts, SOURCE),
//! never the machine's.

use std::path::PathBuf;

use owl_spell::{Lang, Speller, words};

fn dicts() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dicts")
}

fn speller() -> Speller {
    let s = Speller::load(&[PathBuf::from("/nonexistent/hunspell"), dicts()]);
    assert_eq!(s.langs(), vec![Lang::Fr, Lang::En]);
    s
}

/// The words a line's ranges name.
fn named(line: &str) -> Vec<&str> {
    words(line).into_iter().map(|r| &line[r]).collect()
}

fn wrong(s: &Speller, line: &str) -> Vec<String> {
    s.misspelt(line)
        .into_iter()
        .map(|r| line[r].to_owned())
        .collect()
}

#[test]
fn a_word_is_right_if_french_or_english_accepts_it() {
    let s = speller();
    // Accents, a suffix, an apostrophe in the stem, either apostrophe.
    for w in [
        "école",
        "écoles",
        "maquettes",
        "aujourd'hui",
        "aujourd’hui",
        "délais",
    ] {
        assert!(s.right(w), "{w}");
    }
    for w in ["receive", "mockups", "Monday", "don't", "don’t"] {
        assert!(s.right(w), "{w}");
    }
    for w in ["ecole", "accompte", "recieve", "Kanbo", "aujourdhui"] {
        assert!(!s.right(w), "{w}");
    }
    assert_eq!(
        wrong(
            &s,
            "Oui aux deux : le délai de huit semaines tient, et l'accompte part."
        ),
        ["aux", "huit", "tient", "accompte", "part"]
    );
    assert_eq!(
        wrong(
            &s,
            "PS : you will recieve the mockups on Monday, as agreed."
        ),
        ["PS", "recieve"]
    );
}

#[test]
fn elisions_capitals_and_hyphens() {
    let s = speller();
    // `l'` and `jusqu'` before a word the dictionary knows; a possessive.
    assert!(s.right("l'école"));
    assert!(s.right("L’école"));
    assert!(s.right("d'acompte"));
    assert!(!s.right("l'ecole"));
    assert!(s.right("user's"));
    // A capital at a sentence's start; a word in capitals.
    assert!(s.right("Bonjour"));
    assert!(s.right("BONJOUR"));
    // A compound as its parts.
    assert!(s.right("peut-être"));
    assert!(!s.right("peut-etre"));
}

#[test]
fn what_is_not_checked() {
    // A quoted line, at all.
    assert!(named("> Bonjour, ecole recieve").is_empty());
    assert!(named("   >> recieve").is_empty());
    // Digits, addresses, links, domains; a single letter.
    assert_eq!(
        named(
            "a 3e x86 _jean@example.com https://example.com/ecole www.ecole.fr exemple.fr à y ok"
        ),
        ["ok"]
    );
    // Punctuation around a word, an apostrophe or hyphen inside it,
    // multibyte letters: their byte ranges.
    let line = "« L'école », peut-être ; jusqu'ici… (ça) -- 'cité'";
    assert_eq!(named(line), ["école", "peut-être", "ici", "ça", "cité"]);
    let r = &words(line)[1];
    assert_eq!(&line[r.start..r.end], "peut-être");
}

#[test]
fn the_users_words_are_right() {
    let mut s = speller();
    assert!(!s.right("Kanbo"));
    s.set_own(&["Kanbo".to_owned(), "Hocus’s".to_owned()]);
    assert!(s.right("Kanbo"));
    assert!(s.right("Hocus's"));
    // Kept as written: another case is another word.
    assert!(!s.right("kanbo"));
}

#[test]
fn suggestions_follow_the_paragraphs_language() {
    let s = speller();
    let fr = "Bonjour, le délai de deux semaines";
    let en = "you will receive the mockups on Monday";
    assert_eq!(s.guess(named(fr)), Some(Lang::Fr));
    assert_eq!(s.guess(named(en)), Some(Lang::En));
    let sug = s.suggest("accompte", Some(Lang::Fr));
    assert_eq!(sug.first().map(String::as_str), Some("acompte"), "{sug:?}");
    let sug = s.suggest("recieve", Some(Lang::En));
    assert_eq!(sug.first().map(String::as_str), Some("receive"), "{sug:?}");
    assert!(s.suggest("recieve", None).len() <= 5);
}

#[test]
fn a_missing_language_is_not_checked() {
    // English alone: a French word is now one English does not know.
    let en_only = Speller::load(&[dicts().join("missing"), PathBuf::from("/nonexistent")]);
    assert!(en_only.langs().is_empty());
    // No dictionary at all: nothing is misspelt.
    assert!(en_only.misspelt("recieve ecole").is_empty());
}
