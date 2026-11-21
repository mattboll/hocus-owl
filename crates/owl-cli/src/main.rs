//! hocus-owl: the command. `status` and `check` ask the background
//! process; later `mcp --agent NAME` and, without argument, the window.
//! `dev add-account` is a developer command for Sprint 3 only.

mod dev;

use std::fmt::Write as _;
use std::io;
use std::process::ExitCode;

use owl_config::Paths;
use owl_link::{AccountStatus, CallError, Client, Hello, LinkError, PROTOCOL};
use owl_types::{AccountId, Origin};

const USAGE: &str = "usage: hocus-owl status          each account's state, messages and size
       hocus-owl check [ACCOUNT]  every file of the stores checked against its hash
       hocus-owl dev add-account --name NAME --address ADDRESS [--app-password]
                                  a developer command, removed in Sprint 5 (--help)";

/// What a command prints, and how it ends.
struct Said {
    out: String,
    code: ExitCode,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => Command::Status,
        ["check"] => Command::Check(None),
        ["check", account] => match AccountId::try_from(account.to_owned()) {
            Ok(id) => Command::Check(Some(id)),
            Err(e) => {
                eprintln!("hocus-owl: {e}");
                return ExitCode::from(2);
            }
        },
        ["dev", "add-account", ref rest @ ..] => match dev::parse(rest) {
            Ok(dev::Parsed::Help) => {
                print!("{}", dev::HELP);
                return ExitCode::SUCCESS;
            }
            Ok(dev::Parsed::Add(add)) => {
                println!("{}\n", dev::TEMPORARY);
                Command::AddAccount(add)
            }
            Err(e) => {
                eprintln!("hocus-owl dev add-account: {e}\n\n{}", dev::HELP);
                return ExitCode::from(2);
            }
        },
        ["--version"] => {
            println!("hocus-owl {}", owl_link::VERSION);
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("hocus-owl: {e}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("hocus-owl: {e}");
            return ExitCode::FAILURE;
        }
    };
    let said = runtime.block_on(run(&paths, command));
    print!("{}", said.out);
    said.code
}

enum Command {
    Status,
    Check(Option<AccountId>),
    AddAccount(dev::AddAccount),
}

async fn run(paths: &Paths, command: Command) -> Said {
    let hello = Hello {
        protocol: PROTOCOL,
        client: Origin::Cli,
        agent: None,
    };
    let socket = paths.socket();
    let client = match Client::connect(&socket, hello).await {
        Ok(client) => client,
        Err(LinkError::Io(e))
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return failed(format!(
                "No background process runs (nothing answers at {}): start hocus-owl-daemon.\n",
                socket.display()
            ));
        }
        Err(e) => return failed(format!("hocus-owl: {e}\n")),
    };
    match command {
        Command::Status => match client.status().await {
            Ok(status) => Said {
                out: status_table(&status.accounts),
                code: ExitCode::SUCCESS,
            },
            Err(e) => failed(format!("hocus-owl: {e}\n")),
        },
        Command::Check(account) => check(&client, account).await,
        // Interactive: it prints as it goes.
        Command::AddAccount(add) => Said {
            code: dev::add_account(&client, add).await,
            out: String::new(),
        },
    }
}

fn failed(out: String) -> Said {
    Said {
        out,
        code: ExitCode::FAILURE,
    }
}

fn status_table(accounts: &[AccountStatus]) -> String {
    if accounts.is_empty() {
        return "The background process runs, with no account yet.\n".to_owned();
    }
    let rows: Vec<[String; 5]> = accounts
        .iter()
        .map(|a| {
            [
                a.id.to_string(),
                a.name.clone(),
                a.state.clone(),
                a.messages.to_string(),
                size(a.size),
            ]
        })
        .collect();
    let header = ["ACCOUNT", "NAME", "STATE", "MESSAGES", "SIZE"].map(str::to_owned);
    let widths: Vec<usize> = (0..5)
        .map(|i| {
            std::iter::once(&header)
                .chain(&rows)
                .map(|row| row[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let line = |row: &[String; 5]| {
        format!(
            "{:<w0$}  {:<w1$}  {:<w2$}  {:>w3$}  {:>w4$}\n",
            row[0],
            row[1],
            row[2],
            row[3],
            row[4],
            w0 = widths[0],
            w1 = widths[1],
            w2 = widths[2],
            w3 = widths[3],
            w4 = widths[4],
        )
    };
    let mut out = line(&header);
    for (row, account) in rows.iter().zip(accounts) {
        out.push_str(&line(row));
        if let Some(words) = &account.words {
            let _ = writeln!(out, "  {words}");
        }
    }
    out
}

/// Bytes as people read them, in powers of 1000 as GNOME's tools do.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

async fn check(client: &Client, account: Option<AccountId>) -> Said {
    let accounts: Vec<AccountId> = match account {
        Some(id) => vec![id],
        None => client
            .welcome()
            .accounts
            .iter()
            .map(|a| a.id.clone())
            .collect(),
    };
    if accounts.is_empty() {
        return Said {
            out: "No account to check.\n".to_owned(),
            code: ExitCode::SUCCESS,
        };
    }
    let mut out = String::new();
    let mut code = ExitCode::SUCCESS;
    for id in accounts {
        match client.check(id.clone()).await {
            Ok(checked) if checked.damaged.is_empty() => {
                let _ = writeln!(
                    out,
                    "{id}: {} messages, every file intact.",
                    checked.messages
                );
            }
            Ok(checked) => {
                code = ExitCode::FAILURE;
                let ids: Vec<String> = checked.damaged.iter().map(|m| m.0.to_string()).collect();
                let _ = writeln!(
                    out,
                    "{id}: {} messages, {} damaged ({}): their file is missing or altered on \
                     this disk, and they are never shown.",
                    checked.messages,
                    checked.damaged.len(),
                    ids.join(", "),
                );
            }
            Err(CallError::Answer(problem)) => {
                code = ExitCode::FAILURE;
                let _ = writeln!(out, "{id}: {problem}");
            }
            Err(e) => return failed(format!("{out}hocus-owl: {e}\n")),
        }
    }
    Said { out, code }
}
