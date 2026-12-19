//! Who a reply goes to (writing.md, section 3; CONT-02, CONT-03, CONT-04),
//! its subject and its threading headers (CONT-32).
//!
//! Répondre goes to `Mail-Reply-To`, else `Reply-To`, else `From`; to
//! `From` when `Reply-To` is the list's own `List-Post` address; to the
//! original's To when it is the user's own sent message. Répondre à tous
//! adds the original's To, and its Cc as Cc, or takes `Mail-Followup-To`
//! instead of both, without any of the user's addresses; when the user
//! was in neither To nor Cc of a mail that did not come through a list,
//! he was Bcc'd, and it goes to the author alone. What the composer must
//! say of it comes with it: [`ReplyWhy`].

use owl_types::{ReplyWhy, same_identity};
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

/// The address a reply or a forward goes from (richer-writing.md section
/// 3.2): the first of `offered` the original was written to, in its To,
/// then its Cc, as CONT-03's "me" set matches (case, `+tag`, gmail.com's
/// dots). `None`: the account's default. Only an offered address is ever
/// given, never another of the message's (CONT-01: a colleague at the
/// same domain is never a From).
pub fn received_at<'a>(original: &Original<'_>, offered: &'a [String]) -> Option<&'a str> {
    let read = crate::original::read(original)?;
    received_among(&read.to, &read.cc, offered)
}

fn received_among<'a>(to: &[Mailbox], cc: &[Mailbox], offered: &'a [String]) -> Option<&'a str> {
    to.iter().chain(cc).find_map(|m| {
        offered
            .iter()
            .find(|o| Me::new([o.as_str()]).contains(&m.address))
            .map(String::as_str)
    })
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

/// A reply's draft, and why it goes where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replied {
    pub draft: Draft,
    /// The composer's lines, in this order: a Bcc, a Reply-To, each
    /// address of another account left out, one of the user's own in To.
    pub why: Vec<ReplyWhy>,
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
) -> Option<Replied> {
    let read = read(original)?;
    let Resolved { to, cc, why } = recipients(&read, answer, me, &from.address);
    let mut references = read.references.clone();
    if let Some(id) = &read.message_id
        && !references.contains(id)
    {
        references.push(id.clone());
    }
    let draft = Draft {
        from,
        to,
        cc,
        bcc: vec![],
        subject: owl_types::subject::answer("Re: ", &read.subject),
        text: String::new(),
        formats: None,
        signature: None,
        quote: Some(read.quote(Heading::Reply)),
        in_reply_to: read.message_id.clone(),
        references: trimmed(references),
        attachments: vec![],
        inline: vec![],
        lang,
    };
    Some(Replied { draft, why })
}

/// To, Cc, and why.
struct Resolved {
    to: Vec<Mailbox>,
    cc: Vec<Mailbox>,
    why: Vec<ReplyWhy>,
}

/// To, Cc and why, for the account whose address is `account`.
fn recipients(read: &Read<'_>, answer: Answer, me: &Me, account: &str) -> Resolved {
    let from_me = !read.from.is_empty() && read.from.iter().all(|m| me.contains(&m.address));
    let (author, asked) = if !read.mail_reply_to.is_empty() {
        (read.mail_reply_to.clone(), true)
    } else if !read.reply_to.is_empty() && !is_list_post(read) {
        (read.reply_to.clone(), true)
    } else if from_me && !read.to.is_empty() {
        (read.to.clone(), false)
    } else {
        (read.from.clone(), false)
    };
    // The author asked for another address than his own; the user's own
    // message asking it is no news to him.
    let asked = asked
        && !from_me
        && !author.iter().all(|m| {
            read.from
                .iter()
                .any(|f| same_identity(&f.address, &m.address))
        });
    let asked_why = || ReplyWhy::ReplyTo {
        name: names(&read.from),
    };
    let bcc = !from_me && !read.through_list && !me.any(&read.to) && !me.any(&read.cc);
    if answer == Answer::Reply || bcc {
        let to = once(author, &[]);
        let mut why = Vec::new();
        if bcc && answer == Answer::ReplyAll {
            why.push(ReplyWhy::Bcc { to: names(&to) });
        }
        if asked {
            why.push(asked_why());
        }
        if let Some(mine) = to.iter().find(|m| me.contains(&m.address)) {
            why.push(ReplyWhy::ToMe {
                address: mine.address.clone(),
            });
        }
        return Resolved {
            to,
            cc: vec![],
            why,
        };
    }
    let followup = !read.mail_followup_to.is_empty();
    let (to, cc) = if followup {
        (read.mail_followup_to.clone(), vec![])
    } else {
        let mut to = author;
        to.extend(read.to.iter().cloned());
        (to, read.cc.clone())
    };
    let mut why = Vec::new();
    if asked && !followup {
        why.push(asked_why());
    }
    // The account's own address goes silently; another account's is said.
    let this_account = Me::new([account]);
    // Each once, whatever its `+tag`: as it was first written.
    let mut said = Me::default();
    for m in to.iter().chain(&cc) {
        if me.contains(&m.address)
            && !this_account.contains(&m.address)
            && !said.contains(&m.address)
        {
            said.addresses.push(untagged(&m.address));
            why.push(ReplyWhy::Removed {
                address: m.address.clone(),
            });
        }
    }
    let not_me = |list: Vec<Mailbox>| -> Vec<Mailbox> {
        list.into_iter()
            .filter(|m| !me.contains(&m.address))
            .collect()
    };
    let to = once(not_me(to), &[]);
    let cc = once(not_me(cc), &to);
    Resolved { to, cc, why }
}

/// The people's names, or their addresses when they gave none.
fn names(people: &[Mailbox]) -> String {
    people
        .iter()
        .map(|m| match &m.name {
            Some(name) if !name.trim().is_empty() => name.trim(),
            _ => m.address.as_str(),
        })
        .collect::<Vec<_>>()
        .join(", ")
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
        let Some(left) = ids.get(i).and_then(|id| room.checked_sub(cost(id))) else {
            break;
        };
        room = left;
        kept.push(i);
    }
    kept.sort_unstable();
    kept.into_iter()
        .filter_map(|i| ids.get(i).cloned())
        .collect()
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

    #[test]
    fn a_reply_goes_from_the_offered_address_it_was_written_to() {
        let m = |a: &str| Mailbox {
            name: None,
            address: a.to_owned(),
        };
        let offered = [
            "alex@ondine.example".to_owned(),
            "contact@ondine.example".to_owned(),
            "factures@ondine.example".to_owned(),
        ];
        let at = |to: &[Mailbox], cc: &[Mailbox]| received_among(to, cc, &offered);
        assert_eq!(
            at(&[m("Contact@Ondine.example")], &[]),
            Some("contact@ondine.example")
        );
        assert_eq!(
            at(
                &[m("client@client.example")],
                &[m("factures@ondine.example")]
            ),
            Some("factures@ondine.example")
        );
        // CONT-01: a colleague at the same domain is never a From.
        assert_eq!(at(&[m("camille@ondine.example")], &[]), None);
        let gmail = ["_alexmartin@gmail.com".to_owned()];
        assert_eq!(
            received_among(&[m("_alex.martin+devis@gmail.com")], &[], &gmail),
            Some("_alexmartin@gmail.com")
        );
    }
}
