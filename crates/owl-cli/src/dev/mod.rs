//! `hocus-owl dev …`: the temporary developer commands, each removed in
//! Sprint 5 when the window replaces it (copy.md section 11, search-mcp.md
//! section 9). Each asks the background process through the link requests
//! the window will use: it alone writes the configuration, the keyring and
//! the stores.

pub mod add_account;
mod agents;
mod search;
mod set_apart;

use std::process::ExitCode;

use owl_link::Client;

pub const HELP: &str = "usage: hocus-owl dev COMMAND [--help]

Developer commands, each temporary: removed in Sprint 5, when the window
replaces it.

  add-account --name NAME --address ADDRESS [--app-password]
                     add a Gmail account, then start its copy
  agents ACCOUNT [--read all|all-but-set-apart|nothing]
                     what agents may read in an account, and the line that
                     plugs the secretary in
  search ACCOUNT|all 'QUERY'
                     your own search, nothing filtered
  set-apart ACCOUNT --list
  set-apart ACCOUNT CONVERSATION [--off]
                     what is set apart for agents; set apart by hand
";

/// The words each command says first, in its help and when run.
pub fn temporary(replaced_by: &str) -> String {
    format!(
        "This developer command is temporary: it is removed in Sprint 5, replaced by \
         {replaced_by}."
    )
}

/// A developer command, as its arguments asked.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    AddAccount(add_account::AddAccount),
    Agents(agents::Agents),
    Search(search::Search),
    SetApart(set_apart::SetApart),
}

impl Command {
    /// What [`temporary`] says when it runs.
    pub fn temporary(&self) -> String {
        temporary(match self {
            Command::AddAccount(_) => add_account::REPLACED_BY,
            Command::Agents(_) => agents::REPLACED_BY,
            Command::Search(_) => search::REPLACED_BY,
            Command::SetApart(_) => set_apart::REPLACED_BY,
        })
    }
}

/// What `dev`'s arguments ask.
#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    Help(String),
    Run(Command),
}

/// Arguments that do not read: what was wrong, and the help to show.
#[derive(Debug, PartialEq, Eq)]
pub struct Wrong {
    pub command: &'static str,
    pub words: String,
    pub help: String,
}

pub fn parse(args: &[&str]) -> Result<Parsed, Wrong> {
    let Some((name, rest)) = args.split_first() else {
        return Ok(Parsed::Help(HELP.to_owned()));
    };
    let (command, help, parsed): (&'static str, String, Result<Option<Command>, String>) =
        match *name {
            "add-account" => (
                "add-account",
                add_account::HELP.to_owned(),
                add_account::parse(rest).map(|a| a.map(Command::AddAccount)),
            ),
            "agents" => (
                "agents",
                agents::help(),
                agents::parse(rest).map(|a| a.map(Command::Agents)),
            ),
            "search" => (
                "search",
                search::help(),
                search::parse(rest).map(|a| a.map(Command::Search)),
            ),
            "set-apart" => (
                "set-apart",
                set_apart::help(),
                set_apart::parse(rest).map(|a| a.map(Command::SetApart)),
            ),
            "--help" | "-h" | "help" => return Ok(Parsed::Help(HELP.to_owned())),
            other => {
                return Err(Wrong {
                    command: "",
                    words: format!("\"{other}\" is not a developer command"),
                    help: HELP.to_owned(),
                });
            }
        };
    match parsed {
        Ok(Some(command)) => Ok(Parsed::Run(command)),
        Ok(None) => Ok(Parsed::Help(help)),
        Err(words) => Err(Wrong {
            command,
            words,
            help,
        }),
    }
}

/// Runs the command; it prints as it goes.
pub async fn run(client: &Client, command: Command) -> ExitCode {
    match command {
        Command::AddAccount(add) => add_account::add_account(client, add).await,
        Command::Agents(agents) => agents::run(client, agents).await,
        Command::Search(search) => search::run(client, search).await,
        Command::SetApart(set_apart) => set_apart::run(client, set_apart).await,
    }
}

/// The background process's refusal, or the link's problem, in words.
fn said(e: &owl_link::CallError) -> String {
    match e {
        owl_link::CallError::Answer(problem) => problem.words.clone(),
        e => format!("hocus-owl: {e}"),
    }
}

/// `2018-03-02T10:14:00Z` as `2018-03-02 10:14`.
fn when(date: &str) -> String {
    date.get(..16)
        .map(|d| d.replace('T', " "))
        .unwrap_or_else(|| date.to_owned())
}

fn person(p: &owl_link::Person) -> String {
    match &p.name {
        Some(name) => format!("{name} <{}>", p.address),
        None => p.address.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_says_it_is_temporary_in_its_help() {
        for name in ["add-account", "agents", "search", "set-apart"] {
            let Ok(Parsed::Help(help)) = parse(&[name, "--help"]) else {
                panic!("{name} has no help");
            };
            assert!(help.contains("removed in Sprint 5"), "{name}: {help}");
        }
        assert!(HELP.contains("removed in Sprint 5"));
        assert!(parse(&["nothing"]).is_err());
        assert_eq!(when("2018-03-02T10:14:00Z"), "2018-03-02 10:14");
    }
}
