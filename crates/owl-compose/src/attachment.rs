//! The attachment check (writing.md, section 5; CONT-05): the new text
//! speaks of a file. Its words are data, in both catalogues' language
//! files (`composer.attachment_words`), read in both languages whatever
//! the account's: a French mail says "attached" too. Whole words only,
//! case and accents ignored; the quote and the signature are not read.

use owl_words::Lang;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// The signature's separator line (`signed` writes it).
const SEPARATOR: &str = "-- ";

/// Whether `text`, as the composer holds it, speaks of an attachment:
/// one of the words, or a run of them ("pièce jointe"), as whole words,
/// above the signature and outside lines quoted with `>`.
pub fn speaks_of_attachment(text: &str) -> bool {
    let said = words(&new_text(text));
    Lang::ALL
        .into_iter()
        .flat_map(|lang| owl_words::composer::ATTACHMENT_WORDS.get(lang).split(','))
        .map(words)
        .filter(|phrase| !phrase.is_empty())
        .any(|phrase| {
            said.windows(phrase.len())
                .any(|run| run == phrase.as_slice())
        })
}

/// What the user wrote: the lines above the last signature separator,
/// without those quoted.
fn new_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let end = lines
        .iter()
        .rposition(|line| *line == SEPARATOR)
        .unwrap_or(lines.len());
    lines
        .iter()
        .take(end)
        .filter(|line| !line.trim_start().starts_with('>'))
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

/// Its words, lower case, accents dropped: "Ci-JOINTE" is `ci`, `jointe`.
fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::speaks_of_attachment as speaks;

    #[test]
    fn cont_05_the_words_whole_case_and_accents_ignored() {
        assert!(speaks("Voir le rapport en PJ."));
        assert!(speaks("Le devis ci-joint."));
        assert!(speaks("Les PIECES JOINTES sont là."));
        assert!(speaks("Le planning est en annexe."));
        assert!(speaks("I attached the report."));
        assert!(speaks("See the attachment"));
        assert!(!speaks("Il nous a rejoint hier."));
        assert!(!speaks("Une pièce de théâtre, jointe à rien."));
        assert!(!speaks("Bonjour,\n\nÀ demain."));
    }

    #[test]
    fn cont_05_not_in_the_signature_nor_a_quoted_line() {
        assert!(!speaks("Bonjour,\n\n-- \nAda\nPièce jointe : voir site"));
        assert!(!speaks("D'accord.\n> Voir la pièce jointe\n"));
        assert!(speaks("Voir la PJ.\n\n-- \nAda"));
    }
}
