//! `OR`, `AND`, `( )` and `{ }` (gmail-misses.md section 2.2): the tree,
//! read as Gmail reads it (measured on 2026-12-29 on the test account,
//! `owl-sync`'s `gmail::search::`): `OR` binds tighter than the space and
//! than `AND`.

use owl_query::{Node, Query};

use crate::{clock, show};

/// The tree in one line: `all(…)`, `any(…)`, `not(…)`, each leaf as
/// [`show`] writes it, spans left out.
fn tree(input: &str) -> String {
    fn node(n: &Node) -> String {
        let list = |name: &str, nodes: &[Node]| {
            let inner: Vec<String> = nodes.iter().map(node).collect();
            format!("{name}({})", inner.join(" "))
        };
        match n {
            Node::All(nodes) => list("all", nodes),
            Node::Any(nodes) => list("any", nodes),
            Node::Not(inner) => format!("not({})", node(inner)),
            Node::Part(part) => show(part).rsplit_once(' ').unwrap().0.to_owned(),
        }
    }
    match owl_query::parse(input, clock()) {
        Ok(Query { root }) => node(&root),
        Err(e) => panic!("{input:?} refused: {e} at {:?}", e.span),
    }
}

#[test]
fn or_binds_tighter_than_the_space_and_than_and() {
    let table: &[(&str, &str)] = &[
        ("a b OR c", "all(word(a) any(word(b) word(c)))"),
        ("a (b OR c)", "all(word(a) any(word(b) word(c)))"),
        ("(a b) OR c", "any(all(word(a) word(b)) word(c))"),
        ("b OR c a", "all(any(word(b) word(c)) word(a))"),
        ("a AND b OR c", "all(word(a) any(word(b) word(c)))"),
        ("a AND b", "all(word(a) word(b))"),
        ("a OR b OR c", "any(word(a) word(b) word(c))"),
        ("a b or c", "all(word(a) word(b) word(or) word(c))"),
    ];
    for (input, expected) in table {
        assert_eq!(tree(input), *expected, "{input:?}");
    }
}

#[test]
fn braces_are_one_of_and_a_minus_negates_a_group() {
    let table: &[(&str, &str)] = &[
        ("{a b c}", "any(word(a) word(b) word(c))"),
        ("{a b} c", "all(any(word(a) word(b)) word(c))"),
        ("{a OR b}", "any(word(a) word(b))"),
        ("{a (b c)}", "any(word(a) all(word(b) word(c)))"),
        ("-(a b)", "not(all(word(a) word(b)))"),
        ("-{a b}", "not(any(word(a) word(b)))"),
        ("a -(b OR c)", "all(word(a) not(any(word(b) word(c))))"),
        ("(a)", "word(a)"),
        ("((a b) c)", "all(word(a) word(b) word(c))"),
        ("{a {b c}}", "any(word(a) word(b) word(c))"),
        (
            "(a OR b) (c OR d)",
            "all(any(word(a) word(b)) any(word(c) word(d)))",
        ),
    ];
    for (input, expected) in table {
        assert_eq!(tree(input), *expected, "{input:?}");
    }
}

#[test]
fn an_operator_before_a_group_applies_to_each_word_in_it() {
    let table: &[(&str, &str)] = &[
        (
            "subject:(dinner movie)",
            "all(subject:word(dinner) subject:word(movie))",
        ),
        ("from:{amy david}", "any(from:word(amy) from:word(david))"),
        (
            "from:(amy OR david)",
            "any(from:word(amy) from:word(david))",
        ),
        (
            "subject:(\"compte rendu\" -brouillon)",
            "all(subject:phrase(compte rendu) -subject:word(brouillon))",
        ),
        ("in:{inbox sent}", "any(in:inbox in:sent)"),
        (
            "-from:(amy david)",
            "not(all(from:word(amy) from:word(david)))",
        ),
        (
            "after:(mars 2024 OR 2022)",
            "any(after:after(2024-03-01) after:after(2022-01-01))",
        ),
    ];
    for (input, expected) in table {
        assert_eq!(tree(input), *expected, "{input:?}");
    }
}

#[test]
fn every_leaf_keeps_its_span_for_the_chips() {
    assert_eq!(
        crate::parsed("(a OR -b) from:{amy \"d s\"} before:mars 2024", clock())
            .into_iter()
            .take(4)
            .collect::<Vec<_>>(),
        [
            "word(a) 1..2",
            "-word(b) 6..8",
            "from:word(amy) 16..19",
            "from:phrase(d s) 20..25"
        ]
    );
    let query = owl_query::parse("x (before:mars 2024)", clock()).unwrap();
    assert_eq!(query.parts()[1].span, 3..19);
    assert_eq!(query.parts()[1].value, "mars 2024");
}

#[test]
fn inside_quotes_brackets_and_or_are_words() {
    assert_eq!(
        crate::parsed("\"a (b) OR {c}\" \"OR\"", clock()),
        ["phrase(a (b) OR {c}) 0..14", "phrase(OR) 15..19"]
    );
    assert_eq!(
        crate::parsed("from:OR subject:\"x)\"", clock()),
        ["from:word(OR) 0..7", "subject:phrase(x)) 8..20"]
    );
}

#[test]
fn wanted_leaves_are_those_under_no_minus() {
    let query = owl_query::parse("a -b -(c -d) {e -(f)}", clock()).unwrap();
    let values: Vec<&str> = query.wanted().iter().map(|p| p.value.as_str()).collect();
    assert_eq!(values, ["a", "d", "e"]);
    assert_eq!(query.parts().len(), 6);
}

#[test]
fn thirty_two_leaves_and_eight_levels() {
    let words: Vec<String> = (1..=32).map(|n| format!("w{n}")).collect();
    assert_eq!(crate::parsed(&words.join(" OR "), clock()).len(), 32);
    let words: Vec<String> = (1..=33).map(|n| format!("w{n}")).collect();
    let input = format!("{{{}}}", words.join(" "));
    let error = owl_query::parse(&input, clock()).unwrap_err();
    assert_eq!(error.problem, owl_query::Problem::TooManyParts);
    assert_eq!(&input[error.span], "w33");
    // A subject's group counts each word.
    let input = format!(
        "subject:({}) x",
        (1..=32).map(|n| format!("w{n} ")).collect::<String>()
    );
    assert_eq!(
        owl_query::parse(&input, clock()).unwrap_err().problem,
        owl_query::Problem::TooManyParts
    );

    let deep = format!("{}a{}", "(".repeat(8), ")".repeat(8));
    assert_eq!(tree(&deep), "word(a)");
    let deeper = format!("{}a{}", "(".repeat(9), ")".repeat(9));
    let error = owl_query::parse(&deeper, clock()).unwrap_err();
    assert_eq!(error.problem, owl_query::Problem::TooDeep);
    assert_eq!(error.span, 8..9);
    let error = owl_query::parse(
        &format!("from:{}a{}", "(".repeat(9), ")".repeat(9)),
        clock(),
    )
    .unwrap_err();
    assert_eq!(error.problem, owl_query::Problem::TooDeep);
}

#[test]
fn a_chip_s_cross_takes_what_its_leaf_leaves_dangling() {
    let without = |input: &str, leaf: &str| {
        let start = input.find(leaf).unwrap();
        owl_query::without(input, &(start..start + leaf.len()))
    };
    let table: &[(&str, &str, &str)] = &[
        ("devis facture", "devis", "facture"),
        ("a b OR c", "b", "a c"),
        ("a b OR c", "c", "a b"),
        ("a OR b OR c", "b", "a OR c"),
        ("(a OR b) c", "a", "(b) c"),
        ("x (a) c", "a", "x c"),
        ("x -(a) c", "a", "x c"),
        ("from:(amy OR david)", "amy", "from:(david)"),
        ("from:{amy david}", "david", "from:{amy}"),
        ("a AND b", "a", "b"),
        ("(a b) OR c", "c", "(a b)"),
        ("x (a OR b) OR c", "x", "(a OR b) OR c"),
        ("(a OR (b)) c", "b", "(a) c"),
        ("x before:mars 2024 y", "before:mars 2024", "x y"),
        ("\"a  b\"   c", "c", "\"a  b\""),
        ("x OR (b) y", "b", "x y"),
        ("x OR -{b} y", "b", "x y"),
    ];
    for (input, leaf, expected) in table {
        assert_eq!(
            without(input, leaf),
            *expected,
            "{input:?} without {leaf:?}"
        );
    }
}
