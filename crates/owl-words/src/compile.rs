//! The catalogue's compiler, shared by `build.rs` (which writes its Rust
//! into `OUT_DIR`) and the crate's tests (which feed it faulty files).
//!
//! Ported from Hocuspanda's `hocus-words` (MIT, same maintainer), made
//! stricter for two languages: English the reference, French checked
//! against it, both the same keys, the same placeholders, the same kind of
//! entry; a plural gives both its forms in both files. French typography
//! (narrow no-break spaces) is applied here, so the files are written with
//! plain spaces. The name a text says is Hocus Owl: `hocus-owl` only as
//! the command (opening.md, section 1).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The languages, as the files name them and as `Lang` does: the
/// reference first.
const LANGS: [(&str, &str); 2] = [("en", "English"), ("fr", "French")];

/// A plural's forms. French counts 0 and 1 as one, English 1 only.
const FORMS: [&str; 2] = ["one", "other"];

/// Narrow no-break space, French's before `: ; ! ? » %` and after `«`.
const NARROW: char = '\u{202F}';

/// The repository's name, which the command, the programs and the folders
/// keep; people read Hocus Owl.
const REPOSITORY: &str = "hocus-owl";

/// What follows `hocus-owl` in a text that gives the command: its
/// commands, as its usage lists them.
const COMMANDS: [&str; 6] = ["status", "check", "mcp", "mailto:", "--version", "--help"];

/// One catalogue file: its name for messages (`words/fr.toml`) and text.
pub struct File {
    pub name: String,
    pub text: String,
}

/// The Rust of the catalogue, or why not, naming the file and the key.
pub fn compile(files: &[File]) -> Result<String, String> {
    let mut tables = Vec::new();
    for (code, _) in LANGS {
        let wanted = format!("words/{code}.toml");
        let Some(file) = files.iter().find(|f| f.name == wanted) else {
            return Err(format!("{wanted} is missing"));
        };
        let table: toml::Table = file
            .text
            .parse()
            .map_err(|e| format!("{}: {e}", file.name))?;
        tables.push(table);
    }
    if let Some(other) = files.iter().find(|f| {
        !LANGS
            .iter()
            .any(|(c, _)| f.name == format!("words/{c}.toml"))
    }) {
        return Err(format!(
            "{}: not a language of the catalogue (en, fr)",
            other.name
        ));
    }
    let mut out = String::new();
    let mut every = String::new();
    module(&mut out, &mut every, &tables, &[])?;
    let _ = writeln!(
        out,
        "/// Every key, said in `lang`: plural keys for 0, 1 and 2, the other\n\
         /// arguments as `{{name}}`, lists item by item.\n\
         pub fn every(lang: Lang) -> Vec<(String, String)> {{\n\
         let mut all = Vec::new();\n{every}all\n}}"
    );
    Ok(out)
}

fn file(lang: usize) -> String {
    format!("words/{}.toml", LANGS[lang].0)
}

/// What one key is in one language.
#[derive(Debug)]
enum Said {
    Text(String),
    Plural(BTreeMap<String, String>),
    List(Vec<String>),
}

impl Said {
    fn kind(&self) -> &'static str {
        match self {
            Said::Text(_) => "a text",
            Said::Plural(_) => "a plural",
            Said::List(_) => "a list",
        }
    }

    /// Each text it holds: a text's one, a plural's forms, a list's items.
    fn texts(&self) -> Vec<&str> {
        match self {
            Said::Text(t) => vec![t.as_str()],
            Said::Plural(p) => p.values().map(String::as_str).collect(),
            Said::List(l) => l.iter().map(String::as_str).collect(),
        }
    }
}

/// Whether `text` says `hocus-owl` as a name, in any case: not the command
/// (`hocus-owl status`, `` `hocus-owl` ``), a program (`hocus-owl-window`),
/// a file (`hocus-owl.desktop`) or a folder (`~/.config/hocus-owl/`).
pub fn names_the_repository(text: &str) -> bool {
    // ASCII's lower case keeps every offset.
    let lower = text.to_ascii_lowercase();
    lower.match_indices(REPOSITORY).any(|(at, _)| {
        let part_of = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | '.');
        match lower[..at].chars().next_back() {
            // Code: the command written as such.
            Some('`') => return false,
            Some(c) if part_of(c) => return false,
            _ => {}
        }
        let after = &lower[at + REPOSITORY.len()..];
        let mut next = after.chars();
        match next.next() {
            Some(c) if c.is_alphanumeric() || matches!(c, '-' | '_' | '/') => false,
            Some('.') => !next.next().is_some_and(char::is_alphanumeric),
            Some(' ') => !COMMANDS
                .iter()
                .any(|command| after[1..].starts_with(command)),
            _ => true,
        }
    })
}

/// Whether a table is a plural's forms rather than a section: its keys
/// are forms only (`one` and `other` are reserved for them).
fn is_plural(table: &toml::Table) -> bool {
    !table.is_empty() && table.keys().all(|k| FORMS.contains(&k.as_str()))
}

fn said(value: &toml::Value, at: &str, file: &str) -> Result<Said, String> {
    let wrong = || format!("{file}: {at} is not a text, a list of texts or {{ one, other }}");
    match value {
        toml::Value::String(s) => Ok(Said::Text(s.clone())),
        toml::Value::Array(items) => items
            .iter()
            .map(|i| i.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .map(Said::List)
            .ok_or_else(wrong),
        toml::Value::Table(t) if is_plural(t) => {
            let forms = t
                .iter()
                .map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect::<Option<BTreeMap<_, _>>>()
                .ok_or_else(wrong)?;
            let missing: Vec<&str> = FORMS
                .iter()
                .copied()
                .filter(|f| !forms.contains_key(*f))
                .collect();
            if !missing.is_empty() {
                return Err(format!(
                    "{file}: {at} is a plural without its form {}",
                    missing.join(" and ")
                ));
            }
            Ok(Said::Plural(forms))
        }
        _ => Err(wrong()),
    }
}

fn table_at<'a>(words: &'a toml::Table, path: &[String]) -> Option<&'a toml::Table> {
    path.iter()
        .try_fold(words, |t, key| t.get(key).and_then(toml::Value::as_table))
}

fn module(
    out: &mut String,
    every: &mut String,
    tables: &[toml::Table],
    path: &[String],
) -> Result<(), String> {
    let here: Vec<&toml::Table> = tables
        .iter()
        .enumerate()
        .map(|(lang, t)| {
            table_at(t, path)
                .ok_or_else(|| format!("{}: [{}] is missing", file(lang), path.join(".")))
        })
        .collect::<Result<_, _>>()?;
    // The same keys in every file: a key one lacks is named in the other.
    for (lang, table) in here.iter().enumerate() {
        for (other, theirs) in here.iter().enumerate() {
            if let Some(key) = table.keys().find(|k| !theirs.contains_key(*k)) {
                return Err(format!(
                    "{}: {} is missing (it is in {})",
                    file(other),
                    dotted(path, key),
                    file(lang)
                ));
            }
        }
    }
    for (key, value) in here[0] {
        let at = dotted(path, key);
        ident(key, &at)?;
        if let toml::Value::Table(t) = value
            && !is_plural(t)
        {
            let mut inner = path.to_vec();
            inner.push(key.clone());
            let _ = writeln!(
                out,
                "pub mod {} {{\n#[allow(unused_imports)] use crate::{{Count, Lang, List, Plural, Text}};",
                raw(key)
            );
            module(out, every, tables, &inner)?;
            out.push_str("}\n");
            continue;
        }
        let all: Vec<Said> = here
            .iter()
            .enumerate()
            .map(|(lang, t)| said(&t[key.as_str()], &at, &file(lang)))
            .collect::<Result<_, _>>()?;
        for (lang, s) in all.iter().enumerate().skip(1) {
            if s.kind() != all[0].kind() {
                return Err(format!(
                    "{}: {at} is {}, and {} in {}",
                    file(lang),
                    s.kind(),
                    all[0].kind(),
                    file(0)
                ));
            }
        }
        for (lang, s) in all.iter().enumerate() {
            if s.texts().into_iter().any(names_the_repository) {
                return Err(format!(
                    "{}: {at} says {REPOSITORY}: the name is Hocus Owl ({REPOSITORY} only as \
                     the command, `{REPOSITORY} status`)",
                    file(lang)
                ));
            }
        }
        let all: Vec<Said> = all
            .into_iter()
            .enumerate()
            .map(|(lang, s)| typeset(lang, s))
            .collect();
        entry(out, every, path, key, &all)?;
    }
    Ok(())
}

/// French's narrow no-break spaces, where the file has plain ones.
fn typeset(lang: usize, said: Said) -> Said {
    if LANGS[lang].0 != "fr" {
        return said;
    }
    match said {
        Said::Text(t) => Said::Text(french(&t)),
        Said::Plural(p) => Said::Plural(p.into_iter().map(|(k, v)| (k, french(&v))).collect()),
        Said::List(l) => Said::List(l.iter().map(|i| french(i)).collect()),
    }
}

/// `Important : x` → `Important\u{202F}: x`, `« mot »` → `«\u{202F}mot\u{202F}»`.
pub fn french(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let before = i.checked_sub(1).and_then(|j| chars.get(j)).copied();
        let narrow = *c == ' '
            && (matches!(next, Some(':' | ';' | '!' | '?' | '»' | '%')) || before == Some('«'));
        out.push(if narrow { NARROW } else { *c });
    }
    out
}

fn dotted(path: &[String], key: &str) -> String {
    let mut all = path.to_vec();
    all.push(key.to_owned());
    all.join(".")
}

const KEYWORDS: [&str; 38] = [
    "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern", "false",
    "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "static", "struct", "trait", "true", "type", "unsafe", "use", "where",
    "while", "abstract", "final", "try",
];

fn snake(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn ident(key: &str, at: &str) -> Result<(), String> {
    if snake(key) && !["self", "super", "crate", "lang", "every"].contains(&key) {
        Ok(())
    } else {
        Err(format!("{}: {at}: keys are snake_case names", file(0)))
    }
}

fn raw(key: &str) -> String {
    if KEYWORDS.contains(&key) {
        format!("r#{key}")
    } else {
        key.to_owned()
    }
}

/// The names a template's placeholders give, `{name}` or `{name:spec}`.
fn placeholders(template: &str, at: &str, file: &str) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            '{' => {
                let inside: String = chars.by_ref().take_while(|&c| c != '}').collect();
                let name = inside.split(':').next().unwrap_or_default();
                if !snake(name) || name == "lang" || name == "args" || KEYWORDS.contains(&name) {
                    return Err(format!(
                        "{file}: {at}: {{{inside}}} is not a named placeholder (`{{name}}`; braces are written {{{{ and }}}})"
                    ));
                }
                names.insert(name.to_owned());
            }
            '}' => {
                return Err(format!(
                    "{file}: {at}: a lone }} (braces are written {{{{ and }}}})"
                ));
            }
            _ => {}
        }
    }
    Ok(names)
}

/// `copy_line` → `CopyLine`: a key's arguments' struct.
fn camel(key: &str) -> String {
    key.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn unescape(template: &str) -> String {
    template.replace("{{", "{").replace("}}", "}")
}

fn doc(out: &mut String, english: &str) {
    let _ = writeln!(out, "#[doc = {:?}]", format!("`{english}`"));
}

fn entry(
    out: &mut String,
    every: &mut String,
    path: &[String],
    key: &str,
    all: &[Said],
) -> Result<(), String> {
    let at = dotted(path, key);
    let module = path.iter().map(|p| raw(p)).collect::<Vec<_>>().join("::");
    let module = if module.is_empty() {
        "crate".to_owned()
    } else {
        format!("crate::{module}")
    };
    let name = key.to_ascii_uppercase();
    if let Said::List(reference) = &all[0] {
        let mut fields = String::new();
        for (lang, said) in all.iter().enumerate() {
            let Said::List(items) = said else {
                unreachable!("kinds checked")
            };
            for item in items {
                if !placeholders(item, &at, &file(lang))?.is_empty() {
                    return Err(format!(
                        "{}: {at}: a list's items take no placeholder",
                        file(lang)
                    ));
                }
            }
            if items.len() != reference.len() {
                return Err(format!(
                    "{}: {at} has {} items, {} {}",
                    file(lang),
                    items.len(),
                    file(0),
                    reference.len()
                ));
            }
            let items: Vec<String> = items.iter().map(|i| unescape(i)).collect();
            let _ = write!(fields, "{}: &{items:?},", LANGS[lang].0);
        }
        doc(out, &reference.join(", "));
        let _ = writeln!(out, "pub const {name}: List = List {{ {fields} }};");
        let _ = writeln!(
            every,
            "for (i, item) in {module}::{name}.get(lang).iter().enumerate() {{ all.push((format!(\"{at}[{{i}}]\"), (*item).to_owned())); }}"
        );
        return Ok(());
    }
    let plural = matches!(all[0], Said::Plural(_));
    // Each language's forms; a text is its one form.
    let forms: Vec<Vec<String>> = all
        .iter()
        .map(|said| match said {
            Said::Text(t) => vec![t.clone()],
            Said::Plural(p) => FORMS.iter().map(|f| p[*f].clone()).collect(),
            Said::List(_) => unreachable!("kinds checked"),
        })
        .collect();
    let mut params: Vec<BTreeSet<String>> = Vec::new();
    for (lang, templates) in forms.iter().enumerate() {
        let mut names = BTreeSet::new();
        for template in templates {
            names.extend(placeholders(template, &at, &file(lang))?);
        }
        if plural {
            names.insert("n".to_owned());
        }
        params.push(names);
    }
    for (lang, names) in params.iter().enumerate().skip(1) {
        if let Some(stray) = names.difference(&params[0]).next() {
            return Err(format!(
                "{}: {at}: {{{stray}}} is not one of {}'s placeholders",
                file(lang),
                file(0)
            ));
        }
        if let Some(lost) = params[0].difference(names).next() {
            return Err(format!(
                "{}: {at}: {{{lost}}} of {} is missing",
                file(lang),
                file(0)
            ));
        }
    }
    let params = &params[0];
    let english = unescape(forms[0].last().map_or("", String::as_str));
    if params.is_empty() {
        doc(out, &english);
        let fields: String = forms
            .iter()
            .enumerate()
            .map(|(lang, f)| format!("{}: {:?},", LANGS[lang].0, unescape(&f[0])))
            .collect();
        let _ = writeln!(out, "pub const {name}: Text = Text {{ {fields} }};");
        let _ = writeln!(
            every,
            "all.push((\"{at}\".to_owned(), {module}::{name}.get(lang).to_owned()));"
        );
        return Ok(());
    }
    // `n` first, the others by name.
    let mut ordered: Vec<String> = Vec::new();
    if plural {
        ordered.push("n".to_owned());
    }
    ordered.extend(params.iter().filter(|p| !plural || *p != "n").cloned());
    // One argument: a parameter. More: a struct of named fields, so that
    // two of one type cannot be swapped at the call.
    let named = ordered.len() > 1;
    let bound = |p: &str| {
        if plural && p == "n" {
            "Count"
        } else {
            "::std::fmt::Display"
        }
    };
    let types: Vec<String> = (0..ordered.len()).map(|i| format!("T{i}")).collect();
    let mut camel = camel(key);
    if ["Lang", "Plural", "Text", "List", "Count"].contains(&camel.as_str()) {
        camel.push_str("Args");
    }
    doc(out, &english);
    if named {
        let fields: String = ordered
            .iter()
            .zip(&types)
            .map(|(p, t)| format!("pub {}: {t},", raw(p)))
            .collect();
        let _ = writeln!(
            out,
            "#[derive(Debug, Clone, Copy)]\npub struct {camel}<{}> {{ {fields} }}",
            types.join(", ")
        );
        let generics: String = ordered
            .iter()
            .zip(&types)
            .map(|(p, t)| format!("{t}: {}", bound(p)))
            .collect::<Vec<_>>()
            .join(", ");
        let names: String = ordered
            .iter()
            .map(|p| raw(p))
            .collect::<Vec<_>>()
            .join(", ");
        doc(out, &english);
        let _ = writeln!(
            out,
            "pub fn {}<{generics}>(lang: Lang, args: {camel}<{}>) -> String {{\nlet {camel} {{ {names} }} = args;",
            raw(key),
            types.join(", ")
        );
    } else {
        let p = ordered.first().map_or("", String::as_str);
        let kind = if bound(p) == "Count" {
            "impl Count"
        } else {
            "impl ::std::fmt::Display"
        };
        let _ = writeln!(
            out,
            "pub fn {}(lang: Lang, {}: {kind}) -> String {{",
            raw(key),
            raw(p)
        );
    }
    let _ = writeln!(out, "match lang {{");
    for (lang, f) in forms.iter().enumerate() {
        let variant = LANGS[lang].1;
        if plural {
            let (one, other) = (&f[0], &f[1]);
            if one == other {
                let _ = writeln!(out, "Lang::{variant} => format!({other:?}),");
            } else {
                // A form may leave out `{n}` ("un mail"): it is read all
                // the same, for the plural it chooses.
                let _ = writeln!(
                    out,
                    "Lang::{variant} => match lang.plural(n.count()) {{ Plural::One => format!({one:?}), Plural::Other => format!({other:?}) }},",
                );
            }
        } else {
            let _ = writeln!(out, "Lang::{variant} => format!({:?}),", f[0]);
        }
    }
    out.push_str("}\n}\n");
    let value = |p: &String| {
        if plural && p == "n" {
            "n".to_owned()
        } else {
            format!("\"{{{p}}}\"")
        }
    };
    let call = if named {
        let fields: String = ordered
            .iter()
            .map(|p| {
                let v = value(p);
                if v == *p {
                    format!("{v}, ")
                } else {
                    format!("{}: {v}, ", raw(p))
                }
            })
            .collect();
        format!(
            "{module}::{}(lang, {module}::{camel} {{ {fields} }})",
            raw(key)
        )
    } else {
        format!(
            "{module}::{}(lang, {})",
            raw(key),
            ordered.first().map(value).unwrap_or_default()
        )
    };
    if plural {
        let _ = writeln!(
            every,
            "for n in [0u64, 1, 2] {{ all.push((format!(\"{at}[{{n}}]\"), {call})); }}"
        );
    } else {
        let _ = writeln!(every, "all.push((\"{at}\".to_owned(), {call}));");
    }
    Ok(())
}
