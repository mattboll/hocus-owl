//! hocus-owl: the command. Without argument, the window; with a `mailto:`
//! link (the desktop's `Exec=hocus-owl %u`), the window on a new message
//! from it (daily-use.md, section 6.3); `status` and
//! `check` ask the background process; `mcp --agent NAME` is the MCP
//! server for an agent, on stdio. Everything else is the window's
//! (window-reading.md, section 15).

mod words;

use std::fmt::Write as _;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::ExitCode;

use owl_config::Paths;
use owl_link::{
    CallError, Client, Hello, LinkError, Phase, Request, ShowAnswer, Speaker, StatusAnswer,
    SyncState, SyncStatus, WindowRequest, WireStatus,
};
use owl_types::{AccountId, AgentName};

use owl_words::status;

use crate::words::{LANG, duration, grouped, size};

const USAGE: &str = "usage: hocus-owl                  the window (shown, when it is open already)
       hocus-owl mailto:…         the window, on a new message from the link
       hocus-owl status [--json] [--wire]
                                  each account's copy, in words; --json as objects;
                                  --wire with the IMAP commands sent and refused
       hocus-owl check [ACCOUNT]  every file of the stores checked against its hash
       hocus-owl mcp --agent NAME the MCP server, on stdio, for the agent NAME: it reads
                                  what the user lets agents read, and changes nothing";

/// What a command prints, and how it ends: its answer on stdout, which
/// a script reads (`status --json`), why it failed on stderr.
struct Said {
    out: String,
    err: String,
    code: ExitCode,
}

fn main() -> ExitCode {
    owl_config::program::read_at_start();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => return window(None),
        // The window reads it, refusing it whole when it does not decode.
        [link] if owl_types::address::is_mailto(link) => return window(Some(link.to_owned())),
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
        ["check"] => Command::Check(None),
        ["check", account] => match AccountId::try_from(account.to_owned()) {
            Ok(id) => Command::Check(Some(id)),
            Err(e) => {
                eprintln!("hocus-owl: {e}");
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
            println!("hocus-owl {}", owl_link::version());
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (paths, runtime) = match ready("hocus-owl") {
        Ok(ready) => ready,
        Err(code) => return code,
    };
    let said = runtime.block_on(run(&paths, command));
    print!("{}", said.out);
    eprint!("{}", said.err);
    said.code
}

/// The paths and a runtime of one thread; `who` says why not.
fn ready(who: &str) -> Result<(Paths, tokio::runtime::Runtime), ExitCode> {
    let paths = Paths::from_env().map_err(|e| {
        eprintln!("{who}: {e}");
        ExitCode::FAILURE
    })?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            eprintln!("{who}: {e}");
            ExitCode::FAILURE
        })?;
    Ok((paths, runtime))
}

/// No background process listens on the socket.
fn nobody_answers(e: &LinkError) -> bool {
    matches!(e, LinkError::Io(e) if matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    ))
}

/// The window's program, beside this one.
const WINDOW: &str = "hocus-owl-window";

/// The window (window-reading.md, section 2): a background process that
/// answers shows it, telling the window connected or starting one; with
/// none, the window runs in this process's place, and starts it. A
/// `mailto:` link goes with it.
fn window(mailto: Option<String>) -> ExitCode {
    let (paths, runtime) = match ready("hocus-owl") {
        Ok(ready) => ready,
        Err(code) => return code,
    };
    let shown = runtime.block_on(async {
        let hello = Hello::new(Speaker::Cli);
        let client = match Client::connect(&paths.socket(), hello).await {
            Ok(client) => client,
            Err(e) if nobody_answers(&e) => return Ok(ShowAnswer::Nothing),
            Err(e) => return Err(e.to_string()),
        };
        client
            .typed::<ShowAnswer>(Request::Window(WindowRequest::ShowWindow {
                account: None,
                mailto: mailto.clone(),
            }))
            .await
            .map_err(|e| e.to_string())
    });
    drop(runtime);
    match shown {
        Ok(ShowAnswer::Told | ShowAnswer::Started | ShowAnswer::Starting) => ExitCode::SUCCESS,
        // No background process, or none with a window to start.
        Ok(ShowAnswer::Nothing) => {
            let program = owl_config::program::beside(WINDOW);
            let mut command = std::process::Command::new(&program);
            if let Some(link) = &mailto {
                command.arg("--mailto").arg(link);
            }
            // Only returns when it could not run.
            let e = command.exec();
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
    let (paths, runtime) = match ready("hocus-owl mcp") {
        Ok(ready) => ready,
        Err(code) => return code,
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
    Check(Option<AccountId>),
}

async fn run(paths: &Paths, command: Command) -> Said {
    let hello = Hello::new(Speaker::Cli);
    let socket = paths.socket();
    let client = match Client::connect(&socket, hello).await {
        Ok(client) => client,
        Err(e) if nobody_answers(&e) => {
            return failed(format!(
                "No background process runs (nothing answers at {}): start hocus-owl-daemon.\n",
                socket.display()
            ));
        }
        Err(e) => return failed(format!("hocus-owl: {e}\n")),
    };
    match command {
        Command::Status { json, wire } => match client.status().await {
            Ok(status) if json => said(format!("{}\n", as_json(&status)), ExitCode::SUCCESS),
            Ok(status) => {
                let pid = holder(paths);
                said(
                    format!(
                        "{}{}",
                        process_words(&status, pid),
                        status_words(&status, wire)
                    ),
                    ExitCode::SUCCESS,
                )
            }
            Err(e) => failed(format!("hocus-owl: {e}\n")),
        },
        Command::Check(account) => check(&client, account).await,
    }
}

fn said(out: String, code: ExitCode) -> Said {
    Said {
        out,
        err: String::new(),
        code,
    }
}

fn failed(err: String) -> Said {
    Said {
        out: String::new(),
        err,
        code: ExitCode::FAILURE,
    }
}

/// The background process's PID, as its lock says it.
fn holder(paths: &Paths) -> Option<u32> {
    std::fs::read_to_string(paths.lock_file())
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// The first lines (daily-use.md, section 3.8): "Background process
/// 0.1.0+202611251053.g4c6e782, PID 4242,
/// /usr/libexec/hocus-owl/hocus-owl-daemon, systemd service", and the
/// drain before an upgrade while it lasts.
fn process_words(status: &StatusAnswer, pid: Option<u32>) -> String {
    let Some(version) = &status.version else {
        return String::new();
    };
    let fields = status::cli::Process {
        version,
        pid: pid.map_or_else(|| "?".to_owned(), |p| p.to_string()),
        program: status
            .program
            .as_ref()
            .map_or_else(|| "?".to_owned(), |p| p.display().to_string()),
    };
    let mut out = if status.service.is_some() {
        status::cli::process_service(
            LANG,
            status::cli::ProcessService {
                version: fields.version,
                pid: fields.pid,
                program: fields.program,
            },
        )
    } else {
        status::cli::process(LANG, fields)
    };
    out.push('\n');
    if let Some(version) = &status.restarting {
        out.push_str(&status::cli::restarting(LANG, version));
        out.push('\n');
    }
    out
}

fn as_json(status: &StatusAnswer) -> String {
    serde_json::to_string_pretty(status).unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}"))
}

/// Each account in words (copy.md section 10): "Travail, ada@example.com:
/// copying the last 30 days, 812 of 1,904; 1.2 GB of today's 2 GB; about 9
/// days left.", then what is here.
fn status_words(status: &StatusAnswer, wire: bool) -> String {
    let mut out = String::new();
    if status.accounts.is_empty() {
        let _ = writeln!(out, "{}", status::cli::NO_ACCOUNT.get(LANG));
    }
    for account in &status.accounts {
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
        if let Some(pruned) = &account.pruned {
            let _ = writeln!(out, "  {}", pruned_words(pruned));
        }
        if wire {
            out.push_str(&wire_words(account.wire.as_ref()));
        }
    }
    // Daily-use.md, section 1.9: what hocus-owl holds open on the desktop.
    if let Some(notifications) = &status.notifications {
        let said = match &notifications.server {
            Some(server) => status::cli::notifications(
                LANG,
                status::cli::Notifications {
                    n: notifications.open,
                    server,
                },
            ),
            None => status::cli::NO_NOTIFICATIONS.get(LANG).to_owned(),
        };
        let _ = writeln!(out, "{said}");
    }
    // Section 6: a reader outside its namespaces is said, not only logged.
    if let Some(errno) = status.reader_refused {
        let _ = writeln!(out, "{}", status::cli::reader_refused(LANG, errno));
    }
    out
}

/// "Pruned about 2 hours ago: 1,204 records, 3 drafts, 41 MB." (daily-use.md,
/// section 11.2).
fn pruned_words(pruned: &owl_link::PrunedStatus) -> String {
    use status::cli as w;
    w::pruned(
        LANG,
        w::Pruned {
            ago: &duration(pruned.seconds_ago),
            records: &w::pruned_records(
                LANG,
                w::PrunedRecords {
                    n: pruned.records,
                    count: &grouped(pruned.records),
                },
            ),
            drafts: &w::pruned_drafts(
                LANG,
                w::PrunedDrafts {
                    n: pruned.drafts,
                    count: &grouped(pruned.drafts),
                },
            ),
            size: &size(pruned.bytes),
        },
    )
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
        return said("No account to check.\n".to_owned(), ExitCode::SUCCESS);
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
            Err(e) => {
                return Said {
                    out,
                    err: format!("hocus-owl: {e}\n"),
                    code: ExitCode::FAILURE,
                };
            }
        }
    }
    said(out, code)
}
