//! What a row says of a message (docs/spec/window-reading.md, sections 5,
//! 6 and 14): rules as data, no I/O. Whether a program or a list sent it
//! (*automated*), whether a person wrote to the account directly
//! (*direct*), the *fold* it joins in the inbox, what the account's own
//! server says of its *authentication*, and its *deceptive links*. Only
//! standard headers are read, never a list of known senders.
//!
//! The background process works the facts out where it stores a message
//! (`of_message`, with the `mime` feature) and the store keeps them in
//! columns (migration 0006); the window reads them back through the same
//! types (`Auth::from_column`, `links::from_column`).

pub mod auth;
mod automated;
pub mod links;
mod unsubscribe;

pub use auth::Auth;
pub use automated::no_reply;
pub use links::Deception;
pub use unsubscribe::Unsubscribe;

/// The rules' version: bumped whenever a rule changes, so every stored
/// message gets its facts again (the rescan). A test pins the rules' data
/// files to it.
pub const VERSION: u32 = 4;

/// The account a mail was received in: who "you" are, and whose
/// `Authentication-Results` count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The account's address, as configured: compared by Gmail's dots
    /// rule where it applies.
    pub address: String,
    pub server: Server,
}

/// The server that received the account's mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Server {
    /// Its results are the topmost field of `mx.google.com`.
    Gmail,
    /// Its results are the topmost field whose authserv-id has the same
    /// registrable domain as `host`, the IMAP server's.
    Imap { host: String },
}

/// What the inbox folds a mail under (section 5): automated mail of one
/// source, from two conversations on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fold {
    /// The `List-Id`'s id, else the sender's address; lower case.
    pub source: String,
    /// The source as the headers name it: the `List-Id`'s phrase, else
    /// the sender's display name, else the address.
    pub title: String,
}

/// A message's facts. The default is a message nothing is known of: not
/// automated, not direct, unfolded, unauthenticated, no deceptive link.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// A program or a list sent it.
    pub automated: bool,
    /// A person wrote to you directly: the account's address in To, the
    /// sender not you, the mail not automated, and not suspect (a mail
    /// failing both checks is never important). The red dot (section 5).
    pub direct: bool,
    /// Automated mail only.
    pub fold: Option<Fold>,
    /// What the account's own server checked; `None` when it says
    /// nothing (or only its headers are here).
    pub auth: Option<Auth>,
    /// Each deceptive link's domains, once (section 6's second check).
    pub deceptive_links: Vec<Deception>,
    /// The safest way it offers to unsubscribe (gmail-misses.md 1.2).
    pub unsubscribe: Unsubscribe,
}

impl Facts {
    /// "Suspect" needs both checks (choice 8): authentication failing and
    /// a deceptive link.
    pub fn suspect(&self) -> bool {
        self.auth.as_ref().is_some_and(Auth::fails) && !self.deceptive_links.is_empty()
    }
}

/// The facts of a parsed message (a whole one, or only its header fields)
/// received in `account`.
#[cfg(feature = "mime")]
pub fn of_message(message: &owl_mime::Message, account: &Account) -> Facts {
    use owl_mime::Role;
    use owl_types::same_identity;

    let from: Vec<&owl_mime::Address> = message
        .addresses
        .iter()
        .filter(|a| a.role == Role::From)
        .collect();
    let sender = from.first().copied();
    let automated = automated::automated(&message.automation, sender.map(|a| a.address.as_str()));
    let me = |a: &&owl_mime::Address| same_identity(&a.address, &account.address);
    let auth = auth::of_message(message, &account.server);
    let deceptive_links = links::deceptions(
        message
            .links
            .iter()
            .map(|l| (l.text.as_str(), l.target.as_str())),
    );
    let mut facts = Facts {
        automated,
        direct: false,
        fold: if automated {
            automated::fold(&message.automation, sender)
        } else {
            None
        },
        auth,
        deceptive_links,
        unsubscribe: Unsubscribe::None,
    };
    // One place for it: the list, the reader and the tray read it.
    facts.direct = !automated
        && !facts.suspect()
        && !from.is_empty()
        && !from.iter().any(me)
        && message
            .addresses
            .iter()
            .filter(|a| a.role == Role::To)
            .any(|a| me(&a));
    let refused = from.iter().any(me)
        || facts.auth.as_ref().is_some_and(Auth::fails)
        || !facts.deceptive_links.is_empty();
    facts.unsubscribe = unsubscribe::of_message(message, &account.server, refused);
    facts
}
