//! `hocus-owl dev set-apart ACCOUNT --list` and `dev set-apart ACCOUNT
//! CONVERSATION [--off]` (search-mcp.md section 9): what is set apart for
//! agents in an account, for the user to review before opening it, and a
//! conversation set apart by hand, or brought back. The background process
//! answers both (`set_apart_list`, `set_apart`), for the user only.

use std::fmt::Write as _;
use std::process::ExitCode;

use owl_link::{Client, SetApartCounts, SetApartListed};
use owl_types::AccountId;

use super::{person, said, temporary, when};
use crate::words::grouped;

pub const REPLACED_BY: &str =
    "the window's account settings and \"Pas pour les agents\" on a conversation";

pub fn help() -> String {
    format!(
        "usage: hocus-owl dev set-apart ACCOUNT --list
       hocus-owl dev set-apart ACCOUNT CONVERSATION [--off]

{}

--list: what agents would see of ACCOUNT (its id) as set apart, under its
settings as they are now: the count of conversations by reason, then each
one's date, id, sender and subject, newest first. For you only: an agent
never sees this list. Look at it before opening an account to agents.

CONVERSATION (its id, as `dev search` or --list shows it, `t1832`): set it
apart by hand, its new messages too; --off brings it back. Kept on this
computer only, never on Gmail.
",
        temporary(REPLACED_BY)
    )
}

#[derive(Debug, PartialEq, Eq)]
pub struct SetApart {
    pub account: AccountId,
    pub what: What,
}

#[derive(Debug, PartialEq, Eq)]
pub enum What {
    List,
    ByHand { conversation: String, on: bool },
}

/// Reads the arguments: the command, or `None` for the help.
pub fn parse(args: &[&str]) -> Result<Option<SetApart>, String> {
    let mut words = Vec::new();
    let mut list = false;
    let mut off = false;
    for arg in args {
        match *arg {
            "--help" | "-h" => return Ok(None),
            "--list" => list = true,
            "--off" => off = true,
            other if other.starts_with('-') => {
                return Err(format!("\"{other}\" is not an option of set-apart"));
            }
            other => words.push(other),
        }
    }
    let what = match (words.as_slice(), list, off) {
        ([_], true, false) => What::List,
        ([_, conversation], false, off) => What::ByHand {
            conversation: (*conversation).to_owned(),
            on: !off,
        },
        ([], ..) => return Err("ACCOUNT is missing".to_owned()),
        ([_], true, true) => return Err("--off goes with a CONVERSATION, not --list".to_owned()),
        ([_], false, _) => return Err("--list, or a CONVERSATION to set apart".to_owned()),
        _ => return Err("--list, or one CONVERSATION, not both".to_owned()),
    };
    let account = AccountId::try_from(words[0].to_owned()).map_err(|e| e.to_string())?;
    Ok(Some(SetApart { account, what }))
}

pub async fn run(client: &Client, set_apart: SetApart) -> ExitCode {
    match set_apart.what {
        What::List => list(client, set_apart.account).await,
        What::ByHand { conversation, on } => {
            match client.set_apart(set_apart.account, &conversation, on).await {
                Ok(done) => {
                    println!("{}", done.words);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    println!("{}", said(&e));
                    ExitCode::FAILURE
                }
            }
        }
    }
}

/// Every page, printed as it comes.
async fn list(client: &Client, account: AccountId) -> ExitCode {
    let mut cursor = None;
    let mut first = true;
    loop {
        let page = match client.set_apart_list(account.clone(), cursor).await {
            Ok(page) => page,
            Err(e) => {
                println!("{}", said(&e));
                return ExitCode::FAILURE;
            }
        };
        if first {
            print!("{}", counts_words(&page.counts));
            first = false;
        }
        for listed in &page.conversations {
            print!("{}", listed_words(listed));
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return ExitCode::SUCCESS,
        }
    }
}

fn counts_words(counts: &SetApartCounts) -> String {
    if counts.conversations == 0 {
        return "Nothing is set apart: agents allowed to read this account would read all of \
                it.\n"
            .to_owned();
    }
    let mut out = format!(
        "{} conversations set apart: agents see only their senders and dates.\n",
        grouped(counts.conversations)
    );
    for (n, why) in [
        (counts.secret, "a password, a code or a key"),
        (counts.confidential, "marked confidential"),
        (counts.sender, "from a sender you named"),
        (counts.by_hand, "set apart by you"),
        (counts.unsure, "could not be checked (encrypted, damaged)"),
        (
            counts.unchecked,
            "not checked yet: the background process is on it",
        ),
    ] {
        if n > 0 {
            let _ = writeln!(out, "  {:>7}  {why}", grouped(n));
        }
    }
    out.push('\n');
    out
}

fn listed_words(listed: &SetApartListed) -> String {
    let date = when(&listed.date);
    let from = listed.from.as_ref().map(person).unwrap_or_default();
    let messages = if listed.messages > 1 {
        format!(" ({} messages)", listed.messages)
    } else {
        String::new()
    };
    format!(
        "{date}  {}  {from}  [{}]\n    {}{messages}\n",
        listed.conversation,
        listed.reasons.join(", "),
        listed.subject
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_or_one_conversation() {
        let list = parse(&["travail", "--list"]).unwrap().unwrap();
        assert_eq!(list.what, What::List);
        let off = parse(&["travail", "t12", "--off"]).unwrap().unwrap();
        assert_eq!(
            off.what,
            What::ByHand {
                conversation: "t12".to_owned(),
                on: false
            }
        );
        assert!(parse(&["travail"]).is_err());
        assert!(parse(&["travail", "t12", "--list"]).is_err());
        assert!(parse(&["travail", "--list", "--off"]).is_err());
    }
}
