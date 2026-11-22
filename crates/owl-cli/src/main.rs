//! hocus-owl: the command. `status`, `check` and `copy` ask the background
//! process; `mcp --agent NAME` is the MCP server for an agent, on stdio;
//! later, without argument, the window. `dev add-account` is a developer
//! command for Sprint 3 only.

mod dev;

use std::fmt::Write as _;
use std::io;
use std::process::ExitCode;

use owl_config::Paths;
use owl_link::{
    AccountStatus, CallError, Client, CopyAction, Hello, LinkError, PROTOCOL, Phase, StatusAnswer,
    SyncState, SyncStatus, WireStatus,
};
use owl_types::{AccountId, AgentName, Origin};

const USAGE: &str = "usage: hocus-owl status [--json] [--wire]
                                  each account's copy, in words; --json as objects;
                                  --wire with the IMAP commands sent and refused
       hocus-owl copy pause|resume [ACCOUNT]
                                  pause or resume the copy (every account's without one)
       hocus-owl check [ACCOUNT]  every file of the stores checked against its hash
       hocus-owl mcp --agent NAME the MCP server, on stdio, for the agent NAME: it reads
                                  what the user lets agents read, and changes nothing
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
        ["status", ref options @ ..] => {
            let (mut json, mut wire) = (false, false);
            for option in options {
                match *option {
                    "--json" => json = true,
                    "--wire" => wire = true,
                    _ => {
                        eprintln!("{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            Command::Status { json, wire }
        }
        ["copy", action, ref account @ ..] if account.len() <= 1 => {
            let action = match action {
                "pause" => CopyAction::Pause,
                "resume" => CopyAction::Resume,
                _ => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            };
            match account
                .first()
                .map(|a| AccountId::try_from((*a).to_owned()))
            {
                None => Command::Copy(action, None),
                Some(Ok(id)) => Command::Copy(action, Some(id)),
                Some(Err(e)) => {
                    eprintln!("hocus-owl: {e}");
                    return ExitCode::from(2);
                }
            }
        }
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
        ["mcp", "--agent", agent] => match AgentName::new(agent) {
            Ok(agent) => return mcp(agent),
            Err(e) => {
                eprintln!("hocus-owl mcp: {e}");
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

/// The MCP server: stdout is the protocol's, so everything said goes to
/// stderr.
fn mcp(agent: AgentName) -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("hocus-owl mcp: {e}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("hocus-owl mcp: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(owl_mcp::serve(paths.socket(), agent)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hocus-owl mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

enum Command {
    Status { json: bool, wire: bool },
    Copy(CopyAction, Option<AccountId>),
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
        Command::Status { json, wire } => match client.status().await {
            Ok(status) if json => Said {
                out: format!("{}\n", as_json(&status)),
                code: ExitCode::SUCCESS,
            },
            Ok(status) => Said {
                out: status_words(&status.accounts, wire),
                code: ExitCode::SUCCESS,
            },
            Err(e) => failed(format!("hocus-owl: {e}\n")),
        },
        Command::Copy(action, account) => copy(&client, action, account).await,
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

fn as_json(status: &StatusAnswer) -> String {
    serde_json::to_string_pretty(status).unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}"))
}

/// Each account in words (copy.md section 10): "Travail, ada@example.com:
/// copying the last 30 days, 812 of 1,904; 1.2 GB of today's 2 GB; about 9
/// days left.", then what is here.
fn status_words(accounts: &[AccountStatus], wire: bool) -> String {
    if accounts.is_empty() {
        return "The background process runs, with no account yet.\n".to_owned();
    }
    let mut out = String::new();
    for account in accounts {
        let who = match &account.address {
            Some(address) => format!("{}, {address}", account.name),
            None => account.name.clone(),
        };
        let said = match (&account.sync, &account.words) {
            (Some(sync), _) => sync_words(sync),
            (None, Some(words)) => words.clone(),
            (None, None) => account.state.clone(),
        };
        let _ = writeln!(out, "{who}: {said}");
        let _ = writeln!(
            out,
            "  {}: {} messages here, {} on disk.",
            account.id,
            grouped(account.messages),
            size(account.size)
        );
        if wire {
            out.push_str(&wire_words(account.wire.as_ref()));
        }
    }
    out
}

fn sync_words(sync: &SyncStatus) -> String {
    let budget = format!(
        "{} of today's {}",
        size(sync.budget.used),
        size(sync.budget.of)
    );
    match sync.state {
        SyncState::Copying => {
            let copy = &sync.copy;
            let (what, [done, of]) = match copy.phase {
                Phase::NotStarted | Phase::Headers => ("the headers", copy.headers),
                Phase::Recent => ("the last 30 days", copy.recent),
                Phase::Rest | Phase::Done => ("the rest, newest first", copy.rest),
            };
            let mut said = format!(
                "copying {what}, {} of {}; {budget}",
                grouped(done),
                grouped(of)
            );
            if let Some(left) = copy.seconds_left {
                let _ = write!(said, "; {} left", duration(left));
            }
            said.push('.');
            said
        }
        SyncState::Paused | SyncState::Limited => format!("{} ({budget}.)", sync.words),
        _ => sync.words.clone(),
    }
}

/// The IMAP commands sent and refused (copy.md section 3): verbs only.
fn wire_words(wire: Option<&WireStatus>) -> String {
    let Some(wire) = wire else {
        return "  Wire: nothing sent.\n".to_owned();
    };
    let list = |verbs: &std::collections::BTreeMap<String, u64>| {
        if verbs.is_empty() {
            "none".to_owned()
        } else {
            verbs
                .iter()
                .map(|(verb, n)| format!("{verb} {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    format!(
        "  Sent: {}.\n  Refused: {}.\n  Received: {}.\n",
        list(&wire.sent),
        list(&wire.refused),
        size(wire.received)
    )
}

/// An estimate as people read it.
fn duration(seconds: u64) -> String {
    const HOUR: u64 = 60 * 60;
    const DAY: u64 = 24 * HOUR;
    match seconds {
        0..HOUR => "under an hour".to_owned(),
        HOUR..DAY => format!("about {} hours", seconds.div_ceil(HOUR)),
        _ => match (seconds + DAY / 2) / DAY {
            1 => "about a day".to_owned(),
            days => format!("about {days} days"),
        },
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

async fn copy(client: &Client, action: CopyAction, account: Option<AccountId>) -> Said {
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
        return failed("No account: there is no copy to pause or resume.\n".to_owned());
    }
    let mut out = String::new();
    let mut code = ExitCode::SUCCESS;
    for id in accounts {
        match client.copy(id.clone(), action).await {
            Ok(answer) => {
                let _ = writeln!(out, "{}", answer.words);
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
        // "2 GB", not "2.0 GB".
        let tenths = format!("{value:.1}");
        let shown = tenths.strip_suffix(".0").unwrap_or(&tenths);
        format!("{shown} {}", UNITS[unit])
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
