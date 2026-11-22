//! hocus-owl: the command. Without argument, the window; `status`, `check`
//! and `copy` ask the background process; `mcp --agent NAME` is the MCP
//! server for an agent, on stdio. `dev …` are developer commands, removed
//! in Sprint 5 when the window replaces them.

mod dev;
mod words;

use std::fmt::Write as _;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::ExitCode;

use owl_config::Paths;
use owl_link::{
    AccountStatus, CallError, Client, CopyAction, Hello, LinkError, PROTOCOL, Phase, Request,
    ShowAnswer, StatusAnswer, SyncState, SyncStatus, WireStatus,
};
use owl_types::{AccountId, AgentName, Origin};

use owl_words::status;

use crate::words::{LANG, duration, grouped, size};

const USAGE: &str = "usage: hocus-owl                  the window (shown, when it is open already)
       hocus-owl status [--json] [--wire]
                                  each account's copy, in words; --json as objects;
                                  --wire with the IMAP commands sent and refused
       hocus-owl copy pause|resume [ACCOUNT]
                                  pause or resume the copy (every account's without one)
       hocus-owl check [ACCOUNT]  every file of the stores checked against its hash
       hocus-owl mcp --agent NAME the MCP server, on stdio, for the agent NAME: it reads
                                  what the user lets agents read, and changes nothing
       hocus-owl dev add-account|agents|search ...
                                  developer commands, removed in Sprint 5 (dev --help)";

/// What a command prints, and how it ends.
struct Said {
    out: String,
    code: ExitCode,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => return window(),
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
        ["dev", ref rest @ ..] => match dev::parse(rest) {
            Ok(dev::Parsed::Help(help)) => {
                print!("{help}");
                return ExitCode::SUCCESS;
            }
            Ok(dev::Parsed::Run(command)) => {
                println!("{}\n", command.temporary());
                Command::Dev(command)
            }
            Err(wrong) => {
                eprintln!(
                    "hocus-owl dev {}: {}\n\n{}",
                    wrong.command, wrong.words, wrong.help
                );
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

/// The window's program, beside this one.
const WINDOW: &str = "hocus-owl-window";

/// The window (window-reading.md, section 2): a background process that
/// answers shows it, telling the window connected or starting one; with
/// none, the window runs in this process's place, and starts it.
fn window() -> ExitCode {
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
    let shown = runtime.block_on(async {
        let hello = Hello {
            protocol: PROTOCOL,
            client: Origin::Cli,
            agent: None,
        };
        let client = match Client::connect(&paths.socket(), hello).await {
            Ok(client) => client,
            Err(LinkError::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(ShowAnswer::Nothing);
            }
            Err(e) => return Err(e.to_string()),
        };
        client
            .typed::<ShowAnswer>(Request::ShowWindow { account: None })
            .await
            .map_err(|e| e.to_string())
    });
    drop(runtime);
    match shown {
        Ok(ShowAnswer::Told | ShowAnswer::Started | ShowAnswer::Starting) => ExitCode::SUCCESS,
        // No background process, or none with a window to start.
        Ok(ShowAnswer::Nothing) => {
            let program = match std::env::current_exe() {
                Ok(me) => me.with_file_name(WINDOW),
                Err(e) => {
                    eprintln!("hocus-owl: {e}");
                    return ExitCode::FAILURE;
                }
            };
            // Only returns when it could not run.
            let e = std::process::Command::new(&program).exec();
            eprintln!("hocus-owl: cannot run {}: {e}", program.display());
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("hocus-owl: {e}");
            ExitCode::FAILURE
        }
    }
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
    Dev(dev::Command),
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
        // It prints as it goes: add-account asks the user.
        Command::Dev(command) => Said {
            code: dev::run(&client, command).await,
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
        return format!("{}\n", status::cli::NO_ACCOUNT.get(LANG));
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
        let _ = writeln!(
            out,
            "{}",
            status::cli::account(LANG, status::cli::Account { said, who })
        );
        let _ = writeln!(
            out,
            "  {}",
            status::cli::held(
                LANG,
                status::cli::Held {
                    n: account.messages,
                    id: &account.id,
                    messages: grouped(account.messages),
                    size: size(account.size),
                }
            )
        );
        if wire {
            out.push_str(&wire_words(account.wire.as_ref()));
        }
    }
    out
}

fn sync_words(sync: &SyncStatus) -> String {
    let budget = status::cli::budget(
        LANG,
        status::cli::Budget {
            of: size(sync.budget.of),
            used: size(sync.budget.used),
        },
    );
    match sync.state {
        SyncState::Copying => {
            let copy = &sync.copy;
            let (what, [done, of]) = match copy.phase {
                Phase::NotStarted | Phase::Headers => {
                    (status::phase::HEADERS.get(LANG), copy.headers)
                }
                Phase::Recent => (status::phase::RECENT.get(LANG), copy.recent),
                Phase::Rest | Phase::Done => (status::phase::REST.get(LANG), copy.rest),
            };
            let mut said = status::cli::copying(
                LANG,
                status::cli::Copying {
                    budget,
                    done: grouped(done),
                    of: grouped(of),
                    what,
                },
            );
            if let Some(left) = copy.seconds_left {
                said.push_str(&status::cli::left(LANG, duration(left)));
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
        return format!("  {}\n", status::cli::NOTHING_SENT.get(LANG));
    };
    let list = |verbs: &std::collections::BTreeMap<String, u64>| {
        if verbs.is_empty() {
            status::cli::NONE.get(LANG).to_owned()
        } else {
            verbs
                .iter()
                .map(|(verb, n)| format!("{verb} {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    format!(
        "  {}\n  {}\n  {}\n",
        status::cli::sent(LANG, list(&wire.sent)),
        status::cli::refused(LANG, list(&wire.refused)),
        status::cli::received(LANG, size(wire.received))
    )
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
