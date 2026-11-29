//! The account's signature in a new draft's text (writing.md, section 2):
//! under what will be typed, after `-- `, in the editor so that it can be
//! changed for one mail. Put there once, when the draft is made: a draft
//! opened again keeps its text as it is (CONT-36).

/// `text` with `signature` under it; an empty signature leaves it as is.
pub fn signed(text: &str, signature: &str) -> String {
    let signature = signature.trim_matches('\n');
    if signature.trim().is_empty() {
        return text.to_owned();
    }
    // Two lines above: one to type on, one blank before the separator.
    let above = text.trim_end_matches('\n');
    format!("{above}\n\n-- \n{signature}")
}

/// `text` without the signature [`signed`] put under it, when it ends so:
/// an agent that reads its draft back and gives its text again leaves one
/// signature, not two. `-- ` may have lost its space on the way.
pub fn unsigned<'a>(text: &'a str, signature: &str) -> &'a str {
    let signature = signature.trim_matches('\n').trim_end();
    if signature.trim().is_empty() {
        return text;
    }
    let whole = text.trim_end();
    let Some(above) = whole.strip_suffix(signature) else {
        return text;
    };
    match above
        .strip_suffix("-- \n")
        .or_else(|| above.strip_suffix("--\n"))
    {
        Some(above) if above.is_empty() || above.ends_with('\n') => above.trim_end_matches('\n'),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::{signed, unsigned};

    #[test]
    fn a_text_given_back_signed_keeps_one_signature() {
        let sig = "Ada\nLovelace Ltd";
        let once = signed("Bonjour,", sig);
        assert_eq!(signed(unsigned(&once, sig), sig), once);
        assert_eq!(
            unsigned("Bonjour,\n\n--\nAda\nLovelace Ltd\n", sig),
            "Bonjour,"
        );
        assert_eq!(unsigned("\n\n-- \nAda\nLovelace Ltd", sig), "");
        // Not the account's signature, or not after the separator: kept.
        assert_eq!(unsigned("Bonjour,\n-- \nBob", sig), "Bonjour,\n-- \nBob");
        assert_eq!(unsigned("Ada\nLovelace Ltd", sig), "Ada\nLovelace Ltd");
        assert_eq!(
            unsigned("x-- \nAda\nLovelace Ltd", sig),
            "x-- \nAda\nLovelace Ltd"
        );
        assert_eq!(unsigned("Bonjour", ""), "Bonjour");
    }

    #[test]
    fn under_the_text_after_the_separator() {
        assert_eq!(
            signed("", "Ada\nLovelace Ltd"),
            "\n\n-- \nAda\nLovelace Ltd"
        );
        assert_eq!(signed("Bonjour,\n", "Ada"), "Bonjour,\n\n-- \nAda");
        assert_eq!(signed("Bonjour", " \n"), "Bonjour");
        assert_eq!(signed("", ""), "");
    }
}
