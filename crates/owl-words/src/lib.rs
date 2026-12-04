//! The words people read, in French and English (window-reading.md,
//! section 3), and the one language type, [`Lang`].
//!
//! The words live in `words/en.toml` (the reference) and `words/fr.toml`,
//! the same keys in both; the build compiles them into one module a
//! section (`src/compile.rs`, ported from Hocuspanda's `hocus-words`):
//!
//! - a plain text is a [`Text`] constant: `owl_words::state::OFFLINE.get(lang)`;
//! - a text with `{placeholders}`, or a plural (`{ one, other }`), is a
//!   function taking the language and its argument (`n`, the count, for a
//!   plural): `owl_words::state::copying(lang, 34)`; with several, a struct
//!   of named fields, so none can be swapped
//!   (`owl_words::sign_in::goa_missing(lang, address)`,
//!   `owl_words::status::copying(lang, owl_words::status::Copying { what, done, of })`);
//! - a list (the months) is a [`List`] constant.
//!
//! A key one file lacks, a placeholder the other does not have, a plural
//! without both its forms, lists of different lengths: the build stops and
//! names them. French typography (narrow no-break spaces) is applied by
//! the compiler. Dates and times as the mockup writes them are in [`when`],
//! numbers and sizes in [`number`].

pub mod copy_days;
pub mod number;
pub mod when;

#[cfg(test)]
mod compile;

/// A language hocus-owl speaks: the session's (`LC_ALL`, `LC_MESSAGES`,
/// `LANG`), French for `fr*`, else English.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub enum Lang {
    /// `words/en.toml`, the reference.
    #[default]
    English,
    /// `words/fr.toml`.
    French,
}

impl Lang {
    /// Every language, English first.
    pub const ALL: [Lang; 2] = [Lang::English, Lang::French];

    /// Its code, the start of the locales that speak it (`fr` of
    /// `fr_FR.UTF-8`).
    pub const fn code(self) -> &'static str {
        match self {
            Lang::English => "en",
            Lang::French => "fr",
        }
    }

    /// The plural form a count takes: French counts 0 and 1 as one,
    /// English 1 only.
    pub const fn plural(self, n: u64) -> Plural {
        match self {
            Lang::English if n == 1 => Plural::One,
            Lang::French if n < 2 => Plural::One,
            _ => Plural::Other,
        }
    }

    /// From a locale's name: French for `fr…` (`fr_FR.UTF-8`, `fr`), else
    /// English (`C`, `POSIX`, `en_GB.UTF-8`, `de_DE.UTF-8`, nothing).
    pub fn of(locale: &str) -> Lang {
        if locale.starts_with("fr") {
            Lang::French
        } else {
            Lang::English
        }
    }

    /// The messages' language from the variables `lookup` gives, as the C
    /// library reads them: the first of `LC_ALL`, `LC_MESSAGES` and `LANG`
    /// set and not empty.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Lang {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(lookup)
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        Lang::of(&locale)
    }

    /// The session's, from this process's environment.
    pub fn from_env() -> Lang {
        Lang::from_lookup(|name| std::env::var(name).ok())
    }
}

/// A plural form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Plural {
    One,
    Other,
}

/// What a plural text counts: any integer, its sign left out.
pub trait Count: std::fmt::Display + Copy {
    fn count(self) -> u64;
}

macro_rules! counts {
    ($($t:ty),*) => {$(
        impl Count for $t {
            fn count(self) -> u64 {
                self.unsigned_abs() as u64
            }
        }
    )*};
}

macro_rules! unsigned_counts {
    ($($t:ty),*) => {$(
        impl Count for $t {
            fn count(self) -> u64 {
                self as u64
            }
        }
    )*};
}

counts!(i8, i16, i32, i64, isize);
unsigned_counts!(u8, u16, u32, u64, usize);

/// A plain text, in both languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    en: &'static str,
    fr: &'static str,
}

impl Text {
    pub const fn get(self, lang: Lang) -> &'static str {
        match lang {
            Lang::English => self.en,
            Lang::French => self.fr,
        }
    }
}

/// A list of texts (the months), in both languages, of one length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct List {
    en: &'static [&'static str],
    fr: &'static [&'static str],
}

impl List {
    pub const fn get(self, lang: Lang) -> &'static [&'static str] {
        match lang {
            Lang::English => self.en,
            Lang::French => self.fr,
        }
    }
}

#[allow(
    clippy::useless_format,
    clippy::needless_borrows_for_generic_args,
    clippy::match_single_binding,
    clippy::vec_init_then_push,
    clippy::redundant_field_names,
    clippy::uninlined_format_args,
    reason = "generated: one shape for every key"
)]
mod catalogue {
    #[allow(unused_imports)]
    use crate::{Count, Lang, List, Plural, Text};
    include!(concat!(env!("OUT_DIR"), "/words.rs"));
}

pub use catalogue::*;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::compile::{File, compile, french, names_the_repository};
    use super::*;

    fn lookup<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn the_language_is_the_first_variable_set() {
        assert_eq!(Lang::from_lookup(lookup(&[])), Lang::English);
        assert_eq!(
            Lang::from_lookup(lookup(&[("LANG", "fr_FR.UTF-8")])),
            Lang::French
        );
        assert_eq!(
            Lang::from_lookup(lookup(&[
                ("LC_MESSAGES", "fr_CA.UTF-8"),
                ("LANG", "en_US.UTF-8")
            ])),
            Lang::French
        );
        assert_eq!(
            Lang::from_lookup(lookup(&[("LC_ALL", "fr_BE.UTF-8"), ("LC_MESSAGES", "C")])),
            Lang::French
        );
        assert_eq!(
            Lang::from_lookup(lookup(&[("LC_ALL", "C.UTF-8"), ("LANG", "fr_FR.UTF-8")])),
            Lang::English
        );
        // An empty variable is not set.
        assert_eq!(
            Lang::from_lookup(lookup(&[
                ("LC_ALL", ""),
                ("LC_MESSAGES", ""),
                ("LANG", "fr")
            ])),
            Lang::French
        );
        assert_eq!(Lang::of("de_DE.UTF-8"), Lang::English);
        assert_eq!(Lang::of("POSIX"), Lang::English);
    }

    #[test]
    fn french_counts_zero_and_one_as_one() {
        assert_eq!(Lang::French.plural(0), Plural::One);
        assert_eq!(Lang::French.plural(1), Plural::One);
        assert_eq!(Lang::French.plural(2), Plural::Other);
        assert_eq!(Lang::English.plural(0), Plural::Other);
        assert_eq!(Lang::English.plural(1), Plural::One);
        assert_eq!(Lang::English.plural(2), Plural::Other);
        assert_eq!(number::duration(Lang::English, 3_600), "about 1 hour");
        assert_eq!(number::duration(Lang::French, 3_600), "environ 1 heure");
    }

    #[test]
    fn both_files_have_the_same_keys_and_say_something() {
        let keys = |lang| -> BTreeSet<String> { every(lang).into_iter().map(|(k, _)| k).collect() };
        assert_eq!(keys(Lang::English), keys(Lang::French));
        for lang in Lang::ALL {
            for (key, text) in every(lang) {
                // French's thousands are a narrow space: whitespace, not
                // nothing.
                assert!(!text.is_empty(), "{key} is empty in {lang:?}");
            }
        }
    }

    #[test]
    fn french_typography_is_the_catalogue_s() {
        assert_eq!(
            state::copying(Lang::French, 34),
            "Copie 34\u{202F}%",
            "the file says `Copie {{percent}} %`"
        );
        assert_eq!(
            french("Important : « Gérard » ; vraiment ? oui ! 8:31"),
            "Important\u{202F}: «\u{202F}Gérard\u{202F}»\u{202F}; vraiment\u{202F}? oui\u{202F}! 8:31"
        );
        // Every French text: no plain space where a narrow one goes.
        for (key, text) in every(Lang::French) {
            for wrong in [" :", " ;", " ?", " !", " »", "« ", " %"] {
                assert!(!text.contains(wrong), "{key}: {wrong:?} in {text:?}");
            }
        }
    }

    /// The catalogue's two files, as `build.rs` reads them.
    fn files(en: &str, fr: &str) -> Vec<File> {
        vec![
            File {
                name: "words/en.toml".to_owned(),
                text: en.to_owned(),
            },
            File {
                name: "words/fr.toml".to_owned(),
                text: fr.to_owned(),
            },
        ]
    }

    fn refused(en: &str, fr: &str) -> String {
        match compile(&files(en, fr)) {
            Ok(_) => panic!("compiled:\n{en}\n---\n{fr}"),
            Err(why) => why,
        }
    }

    #[test]
    fn the_build_stops_on_a_missing_key_naming_it() {
        let en = "[state]\nfull = \"Disk full\"\noffline = \"Offline\"\n";
        let fr = "[state]\nfull = \"Disque plein\"\n";
        assert_eq!(
            refused(en, fr),
            "words/fr.toml: state.offline is missing (it is in words/en.toml)"
        );
        assert_eq!(
            refused(fr, en),
            "words/en.toml: state.offline is missing (it is in words/fr.toml)"
        );
        assert_eq!(
            refused("[a]\nb = \"x\"\n", "[c]\nb = \"x\"\n"),
            "words/fr.toml: a is missing (it is in words/en.toml)"
        );
        let mut one = files(en, en);
        one.pop();
        assert_eq!(compile(&one).unwrap_err(), "words/fr.toml is missing");
    }

    #[test]
    fn the_build_stops_on_a_stray_placeholder_naming_it() {
        assert_eq!(
            refused(
                "[a]\nb = \"{name} is up to date.\"\n",
                "[a]\nb = \"{nom} est à jour.\"\n"
            ),
            "words/fr.toml: a.b: {nom} is not one of words/en.toml's placeholders"
        );
        assert_eq!(
            refused(
                "[a]\nb = \"{name} at {at}.\"\n",
                "[a]\nb = \"{name} plus tard.\"\n"
            ),
            "words/fr.toml: a.b: {at} of words/en.toml is missing"
        );
        assert_eq!(
            refused("[a]\nb = \"x {Name}\"\n", "[a]\nb = \"x\"\n"),
            "words/en.toml: a.b: {Name} is not a named placeholder (`{name}`; braces are written {{ and }})"
        );
    }

    #[test]
    fn the_build_stops_on_a_plural_without_its_forms_naming_it() {
        let en = "[a]\nmails = { one = \"{n} mail\", other = \"{n} mails\" }\n";
        assert_eq!(
            refused(en, "[a]\nmails = { other = \"{n} mails\" }\n"),
            "words/fr.toml: a.mails is a plural without its form one"
        );
        assert_eq!(
            refused(en, "[a]\nmails = \"{n} mails\"\n"),
            "words/fr.toml: a.mails is a text, and a plural in words/en.toml"
        );
        assert_eq!(
            refused(
                "[a]\nmonths = [\"Jan\", \"Feb\"]\n",
                "[a]\nmonths = [\"janv.\"]\n"
            ),
            "words/fr.toml: a.months has 1 items, words/en.toml 2"
        );
    }

    #[test]
    fn the_build_stops_on_hocus_owl_in_a_text_but_as_the_command() {
        let why = "says hocus-owl: the name is Hocus Owl (hocus-owl only as the command, \
                   `hocus-owl status`)";
        assert_eq!(
            refused(
                "[a]\nb = \"hocus-owl could not do it.\"\n",
                "[a]\nb = \"Hocus Owl n’a pas pu le faire.\"\n"
            ),
            format!("words/en.toml: a.b {why}")
        );
        assert_eq!(
            refused(
                "[a]\nb = \"Remove {name} from Hocus Owl\"\n",
                "[a]\nb = \"Retirer {name} de hocus-owl\"\n"
            ),
            format!("words/fr.toml: a.b {why}")
        );
        let plural = "[a]\nn = { one = \"{n} in Hocus-Owl\", other = \"{n} in Hocus Owl\" }\n";
        assert_eq!(refused(plural, plural), format!("words/en.toml: a.n {why}"));
        let list = "[a]\nl = [\"Hocus Owl\", \"hocus-owl’s\"]\n";
        assert_eq!(refused(list, list), format!("words/en.toml: a.l {why}"));

        for name in [
            "hocus-owl",
            "Hocus-Owl’s window",
            "in hocus-owl.",
            "(hocus-owl)",
            "hocus-owl stopped",
            "de hocus-owl : x",
        ] {
            assert!(names_the_repository(name), "{name}");
        }
        for command in [
            "Hocus Owl",
            "run hocus-owl status",
            "hocus-owl mcp --agent NAME",
            "hocus-owl check travail",
            "hocus-owl --version",
            "`hocus-owl` shows the window",
            "hocus-owl-window",
            "hocus-owl.desktop",
            "~/.local/share/hocus-owl/travail",
            "$XDG_RUNTIME_DIR/hocus-owl",
        ] {
            assert!(!names_the_repository(command), "{command}");
        }
        let fine = "[a]\nb = \"`hocus-owl status` follows Hocus Owl’s copy.\"\n";
        assert!(compile(&files(fine, fine)).is_ok());
    }

    #[test]
    fn good_files_compile() {
        let en =
            "[a]\nmails = { one = \"{n} mail\", other = \"{n} mails\" }\nb = \"{x} and {y}\"\n";
        let fr = "[a]\nmails = { one = \"un mail\", other = \"{n} mails\" }\nb = \"{y} et {x}\"\n";
        let rust = compile(&files(en, fr)).unwrap();
        assert!(
            rust.contains("pub fn mails(lang: Lang, n: impl Count)"),
            "{rust}"
        );
        assert!(rust.contains("pub struct B<"), "{rust}");
    }

    #[test]
    fn placeholders_take_their_values() {
        assert_eq!(
            sign_in::goa_missing(Lang::English, "ada@example.com"),
            "ada@example.com is no longer in GNOME's online accounts. Add it again, or sign in \
             another way."
        );
        assert_eq!(state::copying(Lang::English, 7), "Copying 7%");
        assert_eq!(
            status::cli::held(
                Lang::English,
                status::cli::Held {
                    n: 1,
                    id: "travail",
                    messages: "1",
                    size: "2 kB"
                }
            ),
            "travail: 1 message here, 2 kB on disk."
        );
    }
}
