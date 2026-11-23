//! What the copy does with each mailbox, in phase 1's order (copy.md
//! section 2).

use owl_imap::{Mailbox, Role};

use crate::survey::Warning;

/// What the copy does with a mailbox (copy.md section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// Its messages, headers then whole.
    Whole,
    /// Junk: headers only.
    Headers,
    /// Gmail's INBOX and Drafts: their UIDs only, the messages being in
    /// `\All`.
    Located,
}

#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub(crate) wire: String,
    pub(crate) role: Option<Role>,
    pub(crate) how: How,
}

/// The mailboxes to copy, in phase 1's order, and what stands in the way
/// of a complete copy. Known by their special use, never by name.
pub(crate) fn plan(mailboxes: &[Mailbox], gmail: bool) -> (Vec<Place>, Vec<Warning>) {
    let selectable = || mailboxes.iter().filter(|m| m.selectable);
    let has_all = selectable().any(|m| m.role == Some(Role::All));
    let mut warnings = Vec::new();
    let mut places: Vec<Place> = if gmail && has_all {
        selectable()
            .filter_map(|m| {
                let how = match m.role {
                    Some(Role::All | Role::Trash) => How::Whole,
                    Some(Role::Junk) => How::Headers,
                    Some(Role::Inbox | Role::Drafts) => How::Located,
                    _ => return None,
                };
                Some(Place {
                    wire: m.wire.clone(),
                    role: m.role,
                    how,
                })
            })
            .collect()
    } else {
        if gmail {
            // Copied from every mailbox that shows, the same message once
            // by its Gmail id; never called complete.
            warnings.push(Warning::AllMailHidden);
        }
        selectable()
            .map(|m| Place {
                wire: m.wire.clone(),
                role: m.role,
                how: if m.role == Some(Role::Junk) {
                    How::Headers
                } else {
                    How::Whole
                },
            })
            .collect()
    };
    let rank = |p: &Place| match p.role {
        Some(Role::All) => 0,
        Some(Role::Inbox) if p.how != How::Located => 1,
        None => 2,
        Some(Role::Trash) => 4,
        Some(Role::Junk) => 5,
        Some(Role::Drafts) if p.how != How::Located => 6,
        Some(Role::Inbox | Role::Drafts) => 7,
        Some(_) => 3,
    };
    places.sort_by_key(rank);
    (places, warnings)
}

pub(crate) fn special_use(role: Option<Role>) -> Option<&'static str> {
    Some(match role? {
        Role::Inbox => return None,
        Role::All => "\\All",
        Role::Archive => "\\Archive",
        Role::Drafts => "\\Drafts",
        Role::Flagged => "\\Flagged",
        Role::Important => "\\Important",
        Role::Junk => "\\Junk",
        Role::Sent => "\\Sent",
        Role::Trash => "\\Trash",
    })
}
