use std::fmt;

/// Plain words for people about an account, shown by the window and by
/// `hocus-owl status`. They name the account, its address included, so
/// they are never logged: their `Debug` says nothing of them, and only
/// [`Words::as_str`] and `Display` give them.
#[derive(Clone, PartialEq, Eq)]
pub struct Words(String);

impl Words {
    pub fn new(words: impl Into<String>) -> Words {
        Words(words.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Words(…)")
    }
}
