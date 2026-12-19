//! Threading ids (CONT-49): only msg-id-shaped tokens, `<left@right>`,
//! are taken from In-Reply-To and References; free text, comments and
//! broken ids around them are left.

/// The msg-ids of a raw header value, in order, each once, without their
/// angle brackets.
pub(crate) fn tokens(raw: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(raw);
    let mut out: Vec<String> = Vec::new();
    let mut rest = text.as_ref();
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find(['>', '<']) else {
            break;
        };
        if rest.as_bytes().get(close) == Some(&b'<') {
            rest = &rest[close..];
            continue;
        }
        let id: String = rest[..close]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        rest = &rest[close + 1..];
        let shaped = id.split_once('@').is_some_and(|(left, right)| {
            !left.is_empty() && !right.is_empty() && !right.contains('@')
        });
        if shaped && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::tokens;

    #[test]
    fn only_msg_ids_are_taken() {
        assert_eq!(
            tokens(b" <a@x.example> (comment) <b@y.example>\r\n\t<a@x.example>"),
            ["a@x.example", "b@y.example"]
        );
        assert_eq!(
            tokens(b" Your message of Monday <c@z.example>"),
            ["c@z.example"]
        );
        assert_eq!(
            tokens(b" <not an id> <@x> <y@> <<d@w.example>"),
            ["d@w.example"]
        );
        // Folded in the middle of an id.
        assert_eq!(tokens(b" <e@long.\r\n example>"), ["e@long.example"]);
    }
}
