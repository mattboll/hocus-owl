//! The store's one folding (CONT-52), letter for letter, keeping what the
//! rules read: punctuation, and line breaks. `Mot de passe`, `MOT DE
//! PASSE` and `mot  de passe` meet; `mot de passe :` keeps its colon.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Lower case, accents dropped whatever the input's normal form, `œ` →
/// `oe`, `æ` → `ae`, `ß` → `ss`, one apostrophe, runs of spaces and tabs as
/// one space, every line break as `\n`.
pub(crate) fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut after_cr = false;
    for c in s.nfd() {
        for c in c.to_lowercase() {
            if is_combining_mark(c) {
                continue;
            }
            let cr = c == '\r';
            match c {
                '\n' if after_cr => {}
                '\r' | '\n' | '\u{2028}' | '\u{2029}' | '\u{85}' => {
                    if out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\n');
                }
                c if c.is_whitespace() => {
                    if !(out.ends_with(' ') || out.ends_with('\n') || out.is_empty()) {
                        out.push(' ');
                    }
                }
                'œ' => out.push_str("oe"),
                'æ' => out.push_str("ae"),
                'ß' => out.push_str("ss"),
                '’' | 'ʼ' | '‘' => out.push('\''),
                c => out.push(c),
            }
            after_cr = cr;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn case_accents_and_spaces_meet() {
        assert_eq!(fold("Mot de passe"), "mot de passe");
        assert_eq!(fold("MOT DE PASSE"), "mot de passe");
        assert_eq!(fold("mot  de\u{a0}passe"), "mot de passe");
        assert_eq!(fold("Code de ve\u{301}rification"), "code de verification");
        assert_eq!(fold("CODE D’ACCÈS :"), "code d'acces :");
        assert_eq!(fold("a \r\nb\rc\n\nd"), "a\nb\nc\n\nd");
        assert_eq!(fold("  \tŒuvre"), "oeuvre");
    }

    /// The same letters as the store's folding: what one finds, the other
    /// reads.
    #[test]
    fn letters_fold_as_the_store_folds_them() {
        use unicode_normalization::UnicodeNormalization;
        let samples = [
            "Réunion à l’été chez Œuvre & Cie, jusqu’à lundi",
            "MOT DE PASSE : X7#kq2, Code de Sécurité",
            "Straße, İstanbul, ÆON, Ångström, naïve",
            "a\r\nb\tc\u{a0}d\u{2028}e",
        ];
        for sample in samples {
            for form in [sample.nfc().collect::<String>(), sample.nfd().collect()] {
                let ours: String = fold(&form)
                    .chars()
                    .map(|c| if c.is_alphanumeric() { c } else { ' ' })
                    .collect();
                let ours: Vec<&str> = ours.split_whitespace().collect();
                let store = owl_store::fold(&form);
                let store: Vec<&str> = store.split_whitespace().collect();
                assert_eq!(ours, store, "{form:?}");
            }
        }
    }
}
