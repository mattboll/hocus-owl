//! Who a reply goes to (writing.md, section 3; CONT-02, CONT-03, CONT-04),
//! its subject and its threading headers (CONT-32).
//!
//! Répondre goes to `Mail-Reply-To`, else `Reply-To`, else `From`; to
//! `From` when `Reply-To` is the list's own `List-Post` address; to the
//! original's To when it is the user's own sent message. Répondre à tous
//! adds the original's To, and its Cc as Cc, or takes `Mail-Followup-To`
//! instead of both, without any of the user's addresses; when the user
//! was in neither To nor Cc of a mail that did not come through a list,
//! he was Bcc'd, and it goes to the author alone.

use owl_types::same_identity;
use owl_words::Lang;

use crate::original::{Original, Read, read};
use crate::{Draft, Heading, Mailbox};

/// The longest `References` field, its name included: RFC 5322's line
/// (CONT-32, after RFC 5537).
const REFERENCES_LINE: usize = 998;

/// What the reply answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Répondre: the author alone.
    Reply,
    /// Répondre à tous.
    ReplyAll,
}

/// The user's addresses across every account, and his known aliases
/// (CONT-03): an address is his whatever its case, its local part's
/// `+tag`, and on gmail.com its dots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Me {
    /// Without their `+tag`.
    addresses: Vec<String>,
}

impl Me {
    pub fn new<S: AsRef<str>>(addresses: impl IntoIterator<Item = S>) -> Me {
        Me {
            addresses: addresses
                .into_iter()
                .map(|a| untagged(a.as_ref()))
                .collect(),
        }
    }

    pub fn contains(&self, address: &str) -> bool {
        let address = untagged(address);
        self.addresses.iter().any(|me| same_identity(me, &address))
    }

    fn any(&self, people: &[Mailbox]) -> bool {
        people.iter().any(|m| self.contains(&m.address))
    }
}

/// The address without its local part's `+tag`.
fn untagged(address: &str) -> String {
    let address = address.trim();
    if let Some((local, domain)) = address.rsplit_once('@')
        && let Some((base, _)) = local.split_once('+')
        && !base.is_empty()
    {
        return format!("{base}@{domain}");
    }
    address.to_owned()
}

/// A reply to `original` from the account's `from`, its text empty: its
/// recipients, its subject (`Re: ` and the original's without its
/// prefixes), `In-Reply-To` and `References`, fixed now for every version
/// of the draft (CONT-32), and the original quoted. `None` when the
/// original cannot be read.
pub fn reply(
    original: &Original<'_>,
    answer: Answer,
    me: &Me,
    from: Mailbox,
    lang: Lang,
) -> Option<Draft> {
    let read = read(original)?;
    let (to, cc) = recipients(&read, answer, me);
    let mut references = read.references.clone();
    if let Some(id) = &read.message_id
        && !references.contains(id)
    {
        references.push(id.clone());
    }
    Some(Draft {
        from,
        to,
        cc,
        bcc: vec![],
        subject: owl_types::subject::answer("Re: ", &read.subject),
        text: String::new(),
        quote: Some(read.quote(Heading::Reply)),
        in_reply_to: read.message_id.clone(),
        references: trimmed(references),
        attachments: vec![],
        inline: vec![],
        lang,
    })
}

/// To and Cc.
fn recipients(read: &Read<'_>, answer: Answer, me: &Me) -> (Vec<Mailbox>, Vec<Mailbox>) {
    let from_me = !read.from.is_empty() && read.from.iter().all(|m| me.contains(&m.address));
    let author = if !read.mail_reply_to.is_empty() {
        read.mail_reply_to.clone()
    } else if !read.reply_to.is_empty() && !is_list_post(read) {
        read.reply_to.clone()
    } else if from_me && !read.to.is_empty() {
        read.to.clone()
    } else {
        read.from.clone()
    };
    let bcc = !from_me && !read.through_list && !me.any(&read.to) && !me.any(&read.cc);
    if answer == Answer::Reply || bcc {
        return (once(author, &[]), vec![]);
    }
    let (to, cc) = if read.mail_followup_to.is_empty() {
        let mut to = author;
        to.extend(read.to.iter().cloned());
        (to, read.cc.clone())
    } else {
        (read.mail_followup_to.clone(), vec![])
    };
    let not_me = |list: Vec<Mailbox>| -> Vec<Mailbox> {
        list.into_iter()
            .filter(|m| !me.contains(&m.address))
            .collect()
    };
    let to = once(not_me(to), &[]);
    let cc = once(not_me(cc), &to);
    (to, cc)
}

/// Whether every `Reply-To` address is the list's own `List-Post` one: a
/// list that sets Reply-To to itself (CONT-04).
fn is_list_post(read: &Read<'_>) -> bool {
    !read.list_post.is_empty()
        && read
            .reply_to
            .iter()
            .all(|m| read.list_post.iter().any(|l| same_identity(l, &m.address)))
}

/// Each address once, the first name it came with, none of `already`.
fn once(list: Vec<Mailbox>, already: &[Mailbox]) -> Vec<Mailbox> {
    let mut out: Vec<Mailbox> = Vec::with_capacity(list.len());
    for m in list {
        let seen = |other: &Mailbox| same_identity(&other.address, &m.address);
        if !already.iter().any(seen) && !out.iter().any(seen) {
            out.push(m);
        }
    }
    out
}

/// `References` under [`REFERENCES_LINE`], keeping the last identifier,
/// the one before it and the first, then as many of the latest as fit
/// (CONT-32, RFC 5537): what does not fit, in that order, stops the
/// keeping.
fn trimmed(ids: Vec<String>) -> Vec<String> {
    const NAME: usize = "References:".len();
    // ` <id>` each.
    let cost = |id: &String| id.len() + 3;
    if NAME + ids.iter().map(cost).sum::<usize>() <= REFERENCES_LINE {
        return ids;
    }
    let n = ids.len();
    let mut order = vec![n - 1];
    if n >= 2 {
        order.push(n - 2);
    }
    if n >= 3 {
        order.push(0);
        order.extend((1..n - 2).rev());
    }
    let mut room = REFERENCES_LINE - NAME;
    let mut kept = Vec::new();
    for i in order {
        let Some(left) = room.checked_sub(cost(&ids[i])) else {
            break;
        };
        room = left;
        kept.push(i);
    }
    kept.sort_unstable();
    kept.into_iter().map(|i| ids[i].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_dropped_but_not_plus_signs_alone() {
        assert_eq!(untagged("_me.perso+news@gmail.com"), "_me.perso@gmail.com");
        assert_eq!(untagged("+news@x.example"), "+news@x.example");
        assert_eq!(untagged("a+b+c@x.example"), "a@x.example");
        assert_eq!(untagged("plain@x.example"), "plain@x.example");
    }

    #[test]
    fn references_keep_the_first_and_the_last_two() {
        let ids: Vec<String> = (0..60)
            .map(|i| format!("{i:02}.{}@mail.example", "x".repeat(30)))
            .collect();
        let kept = trimmed(ids.clone());
        let line = format!("References: <{}>", kept.join("> <"));
        assert!(line.len() <= REFERENCES_LINE, "{}", line.len());
        assert!(line.len() > REFERENCES_LINE - 50, "{}", line.len());
        assert_eq!(kept.first(), ids.first());
        assert_eq!(kept[kept.len() - 2..], ids[ids.len() - 2..]);
        let short = ids[..3].to_vec();
        assert_eq!(trimmed(short.clone()), short);
        // One identifier longer than the line: nothing kept rather than a
        // field no server takes.
        assert!(trimmed(vec!["y".repeat(1000)]).is_empty());
    }
}
