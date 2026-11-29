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

#[cfg(test)]
mod tests {
    use super::signed;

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
