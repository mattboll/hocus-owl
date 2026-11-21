//! `hocus-owl dev add-account`: a developer command for Sprint 3 only
//! (copy.md section 11), removed in Sprint 5 when the window's "Ajouter un
//! compte" replaces it. It asks the background process, which alone writes
//! the configuration and the keyring, through the requests the window will
//! use: `add_account`, then `start_copy` on the user's go.

use std::io::{self, BufRead, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::process::ExitCode;

use owl_config::{Presence, SignInMethod};
use owl_link::{AppPassword, CallError, Client, CopyFacts};
use zeroize::Zeroizing;

use crate::size;

pub const TEMPORARY: &str = "This developer command is temporary: it is removed in Sprint 5, \
replaced by the window's \"Ajouter un compte\".";

pub const HELP: &str =
    "usage: hocus-owl dev add-account --name NAME --address ADDRESS [--app-password]
                                 [--presence notify|window|on-demand]

A developer command for Sprint 3 only: it is removed in Sprint 5, replaced by
the window's \"Ajouter un compte\".

Adds a Gmail account to the background process, which signs in, looks at the
mailbox and says what the copy will take, then asks before copying anything.
Nothing changes on Gmail.

  --name NAME          the account's name (\"Travail\"); its id is made from it
  --address ADDRESS    the Gmail address
  --app-password       sign in with an app password, asked for and never
                       shown, kept in the keyring; without it, through GNOME's
                       online accounts (the Google account with that address)
  --presence PRESENCE  notify (the default), window or on-demand
";

/// What the command was given.
#[derive(Debug, PartialEq, Eq)]
pub struct AddAccount {
    pub name: String,
    pub address: String,
    pub sign_in: SignInMethod,
    pub presence: Presence,
}

/// What the arguments ask: the help, or an account to add.
#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    Help,
    Add(AddAccount),
}

/// Reads `add-account`'s arguments. A password is never one: it is asked.
pub fn parse(args: &[&str]) -> Result<Parsed, String> {
    let mut name = None;
    let mut address = None;
    let mut sign_in = SignInMethod::Goa;
    let mut presence = Presence::Notify;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .map(|v| (*v).to_owned())
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match *arg {
            "--help" | "-h" => return Ok(Parsed::Help),
            "--name" => name = Some(value("--name")?),
            "--address" => address = Some(value("--address")?),
            "--app-password" => sign_in = SignInMethod::AppPassword,
            "--presence" => {
                presence = match value("--presence")?.as_str() {
                    "notify" => Presence::Notify,
                    "window" => Presence::Window,
                    "on-demand" => Presence::OnDemand,
                    other => {
                        return Err(format!(
                            "--presence is notify, window or on-demand, not \"{other}\""
                        ));
                    }
                }
            }
            other if other.starts_with("--app-password=") => {
                return Err(
                    "an app password is never an argument: --app-password asks for it".to_owned(),
                );
            }
            other => return Err(format!("\"{other}\" is not an option of add-account")),
        }
    }
    Ok(Parsed::Add(AddAccount {
        name: name.ok_or("--name is missing")?,
        address: address.ok_or("--address is missing")?,
        sign_in,
        presence,
    }))
}

/// Adds the account, prints the facts, and starts the copy on "y" only.
pub async fn add_account(client: &Client, add: AddAccount) -> ExitCode {
    let app_password = match add.sign_in {
        SignInMethod::Goa => None,
        SignInMethod::AppPassword => {
            let prompt = format!("App password for {} (not shown): ", add.address);
            match read_secret(&prompt) {
                Ok(password) if !password.is_empty() => Some(AppPassword::new(password.as_str())),
                Ok(_) => {
                    println!("No app password given: nothing was added.");
                    return ExitCode::FAILURE;
                }
                Err(e) => {
                    println!("hocus-owl: reading the app password: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    };
    let through = match add.sign_in {
        SignInMethod::Goa => "GNOME's online accounts",
        SignInMethod::AppPassword => "its app password",
    };
    println!(
        "Signing in to {} through {through}, and looking at the mailbox (nothing changes there)…",
        add.address
    );
    let added = match client
        .add_account(
            &add.name,
            &add.address,
            add.sign_in,
            add.presence,
            app_password,
        )
        .await
    {
        Ok(added) => added,
        Err(CallError::Answer(problem)) => {
            println!("{problem}");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            println!("hocus-owl: {e}");
            return ExitCode::FAILURE;
        }
    };
    print!(
        "{}",
        facts(&add.name, &add.address, &added.store, &added.facts)
    );
    if added.started {
        println!("{}'s copy has started already.", add.name);
        return ExitCode::SUCCESS;
    }
    let go = match ask("Start the copy? [y/N] ") {
        Ok(answer) => matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"),
        Err(e) => {
            println!("hocus-owl: {e}");
            false
        }
    };
    if !go {
        println!(
            "Nothing is copied. {} stays added, its copy waiting: run this command again to \
             start it.",
            add.name
        );
        return ExitCode::SUCCESS;
    }
    match client.start_copy(added.account).await {
        Ok(started) => {
            println!("{}", started.words);
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The survey's facts, as the "Avant de copier" sheet will say them.
pub fn facts(name: &str, address: &str, store: &Path, facts: &CopyFacts) -> String {
    let mut out = format!("\nBefore copying {name} ({address}):\n");
    let from = if facts.gmail {
        "from All Mail and the Trash"
    } else {
        "from every mailbox"
    };
    let mut what = format!(
        "{} messages, {}, {from}",
        grouped(facts.messages),
        size(facts.bytes)
    );
    if facts.junk_messages > 0 {
        let junk = if facts.gmail { "Spam" } else { "Junk" };
        what.push_str(&format!(
            "; {} in {junk}, their headers only",
            grouped(facts.junk_messages)
        ));
    }
    out.push_str(&format!("  What:      {what}.\n"));
    let disk = match facts.free_disk {
        Some(free) => format!(", on a disk with {} free", size(free)),
        None => String::new(),
    };
    out.push_str(&format!("  Where:     {}{disk}.\n", store.display()));
    out.push_str(&format!(
        "  How long:  the last 30 days first ({} messages, {}): {}; everything: {}, at most {} \
         a day.\n",
        grouped(facts.recent_messages),
        size(facts.recent_bytes),
        duration(facts.recent_seconds),
        duration(facts.all_seconds),
        size(facts.budget),
    ));
    let server = if facts.gmail { "Gmail" } else { "Server" };
    out.push_str(&format!(
        "  {:<11}nothing changes there; the copy only reads.\n",
        format!("{server}:")
    ));
    if let Some(quota) = facts.quota {
        out.push_str(&format!(
            "  Storage:   {} of {} used there.\n",
            size(quota.used),
            size(quota.limit)
        ));
    }
    for warning in &facts.warnings {
        let words = match warning.as_str() {
            "all_mail_hidden" => {
                "Gmail hides All Mail from IMAP (its settings, Labels, \"Show in IMAP\"): the \
                 copy cannot be complete until it is shown."
            }
            "folder_limit" => {
                "All Mail holds exactly a folder size limit's count: Gmail's settings may limit \
                 IMAP folders (Forwarding and POP/IMAP, \"Folder size limits\"); the copy cannot \
                 be complete while they do."
            }
            _ => continue,
        };
        out.push_str(&format!("  Warning:   {words}\n"));
    }
    out
}

/// A duration as people read an estimate.
fn duration(seconds: u64) -> String {
    const HOUR: u64 = 60 * 60;
    const DAY: u64 = 24 * HOUR;
    match seconds {
        0..HOUR => "under an hour".to_owned(),
        HOUR..DAY => {
            let hours = seconds.div_ceil(HOUR);
            format!("about {hours} hours")
        }
        _ => {
            let days = (seconds + DAY / 2) / DAY;
            if days == 1 {
                "about a day".to_owned()
            } else {
                format!("about {days} days")
            }
        }
    }
}

/// 48213 as "48,213".
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A line from the user, after `prompt`.
fn ask(prompt: &str) -> io::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(line)
}

/// A line from the user, not echoed when it is typed at a terminal; wiped
/// from memory once dropped.
fn read_secret(prompt: &str) -> io::Result<Zeroizing<String>> {
    print!("{prompt}");
    io::stdout().flush()?;
    let stdin = io::stdin();
    let mut line = Zeroizing::new(String::new());
    let terminal = rustix::termios::isatty(stdin.as_fd());
    let before = if terminal {
        let before = rustix::termios::tcgetattr(stdin.as_fd())?;
        let mut quiet = before.clone();
        quiet.local_modes.remove(rustix::termios::LocalModes::ECHO);
        quiet
            .local_modes
            .insert(rustix::termios::LocalModes::ECHONL);
        rustix::termios::tcsetattr(stdin.as_fd(), rustix::termios::OptionalActions::Now, &quiet)?;
        Some(before)
    } else {
        None
    };
    let read = stdin.lock().read_line(&mut line);
    if let Some(before) = before {
        rustix::termios::tcsetattr(
            stdin.as_fd(),
            rustix::termios::OptionalActions::Now,
            &before,
        )?;
    } else {
        println!();
    }
    read?;
    let end = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(end);
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_never_an_argument() {
        assert!(parse(&["--name", "P", "--address", "a@b", "--app-password=x"]).is_err());
        assert_eq!(
            parse(&[
                "--name",
                "Perso",
                "--address",
                "ada@example.net",
                "--app-password",
                "--presence",
                "on-demand"
            ]),
            Ok(Parsed::Add(AddAccount {
                name: "Perso".to_owned(),
                address: "ada@example.net".to_owned(),
                sign_in: SignInMethod::AppPassword,
                presence: Presence::OnDemand,
            }))
        );
        assert_eq!(parse(&["--help"]), Ok(Parsed::Help));
        assert!(parse(&["--name", "P"]).is_err());
    }

    #[test]
    fn numbers_and_durations_read_as_people_read_them() {
        assert_eq!(grouped(48_213), "48,213");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000_000), "1,000,000");
        assert_eq!(duration(500), "under an hour");
        assert_eq!(duration(5_000), "about 2 hours");
        assert_eq!(duration(10 * 86_400 + 1_000), "about 10 days");
    }
}
