//! `hocus-owl dev search ACCOUNT|all QUERY` (search-mcp.md section 9): the
//! user's own search, nothing filtered, through the link's `search` as the
//! window's field will ask it: counts, conversations by year, each
//! conversation with its people and attachments.

use std::fmt::Write as _;
use std::process::ExitCode;

use owl_link::{Client, Found, Person, SearchAnswer};

use super::{said, temporary};
use crate::words::grouped;

pub const REPLACED_BY: &str = "the window's search field";

pub fn help() -> String {
    format!(
        "usage: hocus-owl dev search ACCOUNT|all QUERY [--limit N] [--cursor CURSOR]

{}

Your own search in ACCOUNT (its id), or in every account with `all`: what
the window's search field will find, nothing set apart nor filtered. QUERY
is the language agents use too: words, \"a phrase\", word*, -word, from:,
to:, subject:, filename:, has:attachment, is:unread, is:read, in:,
label:, before:, after:, older_than:, newer_than:. Quote it for the shell.

  --limit N          conversations a page, 1 to 200 (50 by default)
  --cursor CURSOR    the next page, as the last one said
",
        temporary(REPLACED_BY)
    )
}

#[derive(Debug, PartialEq, Eq)]
pub struct Search {
    pub account: String,
    pub query: String,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}

/// Reads the arguments: the command, or `None` for the help. Words after
/// the account are the query, `-word` included.
pub fn parse(args: &[&str]) -> Result<Option<Search>, String> {
    let mut account = None;
    let mut words = Vec::new();
    let mut limit = None;
    let mut cursor = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .copied()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match *arg {
            "--help" | "-h" => return Ok(None),
            "--limit" => {
                let n = value("--limit")?;
                limit = Some(
                    n.parse()
                        .map_err(|_| format!("--limit takes a number, not \"{n}\""))?,
                );
            }
            "--cursor" => cursor = Some(value("--cursor")?.to_owned()),
            word if account.is_none() => account = Some(word.to_owned()),
            word => words.push(word),
        }
    }
    Ok(Some(Search {
        account: account.ok_or("ACCOUNT is missing")?,
        query: words.join(" "),
        limit,
        cursor,
    }))
}

pub async fn run(client: &Client, search: Search) -> ExitCode {
    match client
        .search(&search.account, &search.query, search.limit, search.cursor)
        .await
    {
        Ok(found) => {
            print!("{}", found_words(&found, &search.account, &search.query));
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("{}", said(&e));
            ExitCode::FAILURE
        }
    }
}

/// The answer as the user reads it.
fn found_words(found: &SearchAnswer, account: &str, query: &str) -> String {
    let mut out = format!(
        "{} conversations, {} messages.",
        grouped(found.count.conversations),
        grouped(found.count.messages)
    );
    if !found.years.is_empty() {
        let years: Vec<String> = found
            .years
            .iter()
            .rev()
            .map(|(year, n)| format!("{year}: {n}"))
            .collect();
        let _ = write!(out, " By year: {}.", years.join(", "));
    }
    out.push('\n');
    let all = found.account == "all";
    for conversation in &found.conversations {
        out.push('\n');
        out.push_str(&conversation_words(conversation, all));
    }
    for left in &found.left_out {
        let _ = writeln!(out, "\nLeft out: {}", left.why);
    }
    if let Some(cursor) = &found.next_cursor {
        let _ = writeln!(
            out,
            "\nMore: hocus-owl dev search {account} '{}' --cursor {cursor}",
            query.replace('\'', r"'\''")
        );
    }
    out
}

fn conversation_words(found: &Found, all: bool) -> String {
    match found {
        Found::Whole(c) => {
            let id = if all {
                format!("{}/{}", c.account, c.conversation)
            } else {
                c.conversation.clone()
            };
            let mut out = format!("{}  {id}  {}\n", when(&c.newest), c.subject);
            let people: Vec<String> = c.people.iter().map(person).collect();
            let _ = write!(
                out,
                "    {}; {} messages, {} matching",
                people.join(", "),
                c.messages,
                c.matching
            );
            if !c.attachments.is_empty() {
                let _ = write!(out, "; attachments: {}", c.attachments.join(", "));
            }
            if c.copied.as_deref() == Some("headers") {
                out.push_str("; headers only so far");
            }
            if c.deleted_on_server {
                out.push_str("; gone from the server, kept here");
            }
            out.push('\n');
            out
        }
        Found::Apart(stub) => format!(
            "{}  {}  (set apart){}\n",
            when(&stub.newest),
            stub.conversation,
            stub.from
                .as_ref()
                .map(|p| format!(", from {}", person(p)))
                .unwrap_or_default()
        ),
    }
}

/// `2018-03-02T10:14:00Z` as `2018-03-02 10:14`.
fn when(date: &str) -> String {
    date.get(..16)
        .map(|d| d.replace('T', " "))
        .unwrap_or_else(|| date.to_owned())
}

fn person(p: &Person) -> String {
    match &p.name {
        Some(name) => format!("{name} <{}>", p.address),
        None => p.address.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_after_the_account_are_the_query() {
        let parsed = parse(&["all", "vauquois", "-from:noreply", "--limit", "20"])
            .unwrap()
            .unwrap();
        assert_eq!(parsed.account, "all");
        assert_eq!(parsed.query, "vauquois -from:noreply");
        assert_eq!(parsed.limit, Some(20));
        assert!(parse(&["travail", "--limit", "many"]).is_err());
        assert_eq!(when("2018-03-02T10:14:00Z"), "2018-03-02 10:14");
    }
}
