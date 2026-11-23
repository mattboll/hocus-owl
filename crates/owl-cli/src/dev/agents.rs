//! `hocus-owl dev agents ACCOUNT [--read …]` (search-mcp.md section 9):
//! what agents may read in an account, set by the background process
//! (`set_agents_rights`), which alone writes `config.toml`; then the line
//! that plugs the secretary in, printed for the user to run in the
//! secretary's own folder. hocus-owl never runs it, and never writes Claude
//! Code's files.

use std::path::Path;
use std::process::ExitCode;

use owl_link::{AccountRights, Client};
use owl_types::{AgentName, AgentsDo, AgentsRead};

use super::{said, temporary};

pub const REPLACED_BY: &str = "the agents' rights in the window's account settings";

pub fn help() -> String {
    format!(
        "usage: hocus-owl dev agents ACCOUNT [--read all|all-but-set-apart|nothing]
                               [--agent NAME]

{}

Says what agents may read in ACCOUNT (its id, as `hocus-owl status` shows
it); with --read, asks the background process to set it first, which writes
config.toml. Then prints the line that gives an agent hocus-owl's reading
tools, for you to run in that agent's own folder: hocus-owl never runs it.

  --read all                 everything
  --read all-but-set-apart   everything but what is set apart, of which
                             agents see senders and dates only
  --read nothing             nothing (a new account's default)
  --agent NAME               the agent's name in the printed line
                             (secretary by default)
",
        temporary(REPLACED_BY)
    )
}

#[derive(Debug, PartialEq, Eq)]
pub struct Agents {
    pub account: String,
    pub read: Option<AgentsRead>,
    pub agent: AgentName,
}

/// Reads the arguments: the command, or `None` for the help.
pub fn parse(args: &[&str]) -> Result<Option<Agents>, String> {
    let mut account = None;
    let mut read = None;
    let mut agent = AgentName::new("secretary").map_err(|e| e.to_string())?;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .copied()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match *arg {
            "--help" | "-h" => return Ok(None),
            "--read" => {
                read = Some(match value("--read")? {
                    "all" => AgentsRead::All,
                    "all-but-set-apart" => AgentsRead::AllButSetApart,
                    "nothing" => AgentsRead::Nothing,
                    other => {
                        return Err(format!(
                            "--read is all, all-but-set-apart or nothing, not \"{other}\""
                        ));
                    }
                })
            }
            "--agent" => agent = AgentName::new(value("--agent")?).map_err(|e| e.to_string())?,
            other if other.starts_with('-') => {
                return Err(format!("\"{other}\" is not an option of agents"));
            }
            other if account.is_none() => account = Some(other.to_owned()),
            other => return Err(format!("\"{other}\": one account at a time")),
        }
    }
    Ok(Some(Agents {
        account: account.ok_or("ACCOUNT is missing")?,
        read,
        agent,
    }))
}

pub async fn run(client: &Client, agents: Agents) -> ExitCode {
    if let Some(read) = agents.read {
        match client.set_agents_rights(&agents.account, read).await {
            Ok(set) => println!("{}\n", set.words),
            Err(e) => {
                println!("{}", said(&e));
                return ExitCode::FAILURE;
            }
        }
    }
    let rights = match client.accounts().await {
        Ok(rights) => rights,
        Err(e) => {
            println!("{}", said(&e));
            return ExitCode::FAILURE;
        }
    };
    let Some(account) = rights
        .accounts
        .iter()
        .find(|a| a.id.as_str() == agents.account)
    else {
        let known: Vec<String> = rights
            .accounts
            .iter()
            .map(|a| format!("{} ({})", a.name, a.id))
            .collect();
        println!(
            "There is no account \"{}\". Accounts: {}.",
            agents.account,
            if known.is_empty() {
                "none yet".to_owned()
            } else {
                known.join(", ")
            }
        );
        return ExitCode::FAILURE;
    };
    print!("{}", rights_words(account, rights.agents_on));
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(e) => {
            println!("hocus-owl: where this program is cannot be read: {e}");
            return ExitCode::FAILURE;
        }
    };
    print!("\n{}", plug_in(&program, &agents.agent));
    ExitCode::SUCCESS
}

/// An account's rights for agents, as its settings will show them.
fn rights_words(account: &AccountRights, agents_on: bool) -> String {
    let read = match account.agents_read {
        AgentsRead::All => "everything",
        AgentsRead::AllButSetApart => {
            "everything but what is set apart (of that, senders and dates only)"
        }
        AgentsRead::Nothing => "nothing",
    };
    let wanted = match account.agents_do {
        AgentsDo::Read => "read",
        AgentsDo::Drafts => "drafts",
        AgentsDo::Tidy => "tidy",
    };
    let on = if agents_on {
        "on"
    } else {
        "off: every agent is refused, whatever the accounts say ([agents] on = false)"
    };
    format!(
        "{} ({}):\n  Agents read: {read}.\n  Agents do:   read only (this sprint offers nothing \
         else; agents-do = \"{wanted}\" is kept for later).\n  Agents:      {on}.\n",
        account.name, account.id
    )
}

/// The line that gives `agent` the MCP server, in project scope.
fn plug_in(program: &Path, agent: &AgentName) -> String {
    format!(
        "To give {agent} hocus-owl's reading tools, run this line yourself, in its own folder \
         (project scope: no other Claude Code session gets them). hocus-owl never runs it, and \
         never writes Claude Code's files:\n\n  claude mcp add hocus-owl --scope project -- {} \
         mcp --agent {agent}\n",
        shell_word(&program.to_string_lossy())
    )
}

/// `word` as a shell reads it back: quoted when it holds anything but
/// letters, digits and `/._-+:`.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_the_program_by_its_absolute_path_quoted_when_needed() {
        let agent = AgentName::new("secretary").unwrap();
        let line = plug_in(Path::new("/usr/bin/hocus-owl"), &agent);
        assert!(line.ends_with(
            "  claude mcp add hocus-owl --scope project -- /usr/bin/hocus-owl mcp --agent \
             secretary\n"
        ));
        let line = plug_in(Path::new("/home/a b/it's/hocus-owl"), &agent);
        assert!(
            line.contains(r"-- '/home/a b/it'\''s/hocus-owl' mcp"),
            "{line}"
        );
    }

    #[test]
    fn the_read_right_is_one_of_three() {
        let parsed = parse(&["travail", "--read", "all-but-set-apart"])
            .unwrap()
            .unwrap();
        assert_eq!(parsed.read, Some(AgentsRead::AllButSetApart));
        assert_eq!(parsed.agent.as_str(), "secretary");
        assert!(parse(&["travail", "--read", "some"]).is_err());
        assert!(parse(&["--read", "all"]).is_err());
        assert_eq!(parse(&["--help"]), Ok(None));
    }
}
