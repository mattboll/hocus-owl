use std::fmt;

use serde::{Deserialize, Serialize};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// An account's id: readable and permanent, the name of its store's folder
/// (foundations.md, section 2). Made from the name at creation; renaming
/// the account never changes it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AccountId(String);

/// Long enough to read, short enough for a folder's name in a socket's or a
/// store's path.
const MAX_LEN: usize = 40;

impl AccountId {
    /// An id for a new account named `name`: its slug, or `-2`, `-3`… after
    /// it when `taken` says the slug is someone else's.
    pub fn from_name(name: &str, taken: impl Fn(&AccountId) -> bool) -> AccountId {
        let base = slug(name);
        let first = AccountId(base.clone());
        if !taken(&first) {
            return first;
        }
        (2..=u32::MAX)
            .map(|n| AccountId(format!("{base}-{n}")))
            .find(|id| !taken(id))
            // No one has four billion accounts of one name.
            .unwrap_or(first)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `name` as an id's letters: accents and ligatures folded to ASCII, lower
/// case, anything else a single dash; `account` when nothing is left (a
/// name in another script).
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.nfd().filter(|c| !is_combining_mark(*c)) {
        let folded: &str = match c {
            'œ' | 'Œ' => "oe",
            'æ' | 'Æ' => "ae",
            'ß' => "ss",
            _ => "",
        };
        if !folded.is_empty() {
            folded.chars().for_each(|c| push(&mut out, &mut dash, c));
        } else if c.is_ascii_alphanumeric() {
            push(&mut out, &mut dash, c.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    // Cut at a character boundary (all ASCII by now), never on a dash.
    out.truncate(MAX_LEN);
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("account");
    }
    out
}

/// One letter of a slug, after a dash if something not a letter came before
/// it (never at the start).
fn push(out: &mut String, dash: &mut bool, c: char) {
    if *dash && !out.is_empty() {
        out.push('-');
    }
    *dash = false;
    out.push(c);
}

/// A string that is not an account id, read from a file or a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidAccountId(pub String);

impl fmt::Display for InvalidAccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not an account id: lower-case letters, digits and single dashes, at most {MAX_LEN}",
            self.0
        )
    }
}

impl std::error::Error for InvalidAccountId {}

impl TryFrom<String> for AccountId {
    type Error = InvalidAccountId;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        // Ids made by `from_name` (its suffix included) can be longer than a
        // slug; an id read back must only be safe as a folder's name.
        let ok = !s.is_empty()
            && s.len() <= MAX_LEN + 8
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !s.starts_with('-')
            && !s.ends_with('-')
            && !s.contains("--");
        if ok {
            Ok(AccountId(s))
        } else {
            Err(InvalidAccountId(s))
        }
    }
}

impl From<AccountId> for String {
    fn from(id: AccountId) -> String {
        id.0
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether two addresses are the same mail identity. Case never matters;
/// on gmail.com and googlemail.com the local part's dots do not either,
/// and GNOME's accounts keep the address as the user typed it, dots
/// included (spike 12), so they must be compared this way.
pub fn same_identity(a: &str, b: &str) -> bool {
    canonical(a) == canonical(b)
}

fn canonical(address: &str) -> String {
    let address = address.trim().to_lowercase();
    match address.rsplit_once('@') {
        Some((local, domain)) if domain == "gmail.com" || domain == "googlemail.com" => {
            format!("{}@{domain}", local.replace('.', ""))
        }
        _ => address,
    }
}
