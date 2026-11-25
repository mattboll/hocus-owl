//! hocus-owl-window: the window. `hocus-owl` without argument starts it,
//! and so does the background process when the tray or a notification
//! asks for it, with `--account ID` for the account to show, and
//! `--conversation ID` for the conversation to open (daily-use.md, section
//! 1.8); a Wayland compositor's token in `XDG_ACTIVATION_TOKEN`.

use std::process::ExitCode;

use owl_config::Paths;
use owl_types::{AccountId, ConversationId};
use owl_window::Boot;
use owl_window::link::Daemon;
use owl_words::Lang;

const USAGE: &str = "usage: hocus-owl-window [--account ACCOUNT [--conversation CONVERSATION]]

The window of hocus-owl; `hocus-owl` starts it.";

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (account, conversation) = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => (None, None),
        ["--account", id] => (Some(id), None),
        ["--account", id, "--conversation", conversation] => (Some(id), Some(conversation)),
        ["--version"] => {
            println!("hocus-owl-window {}", owl_link::VERSION);
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let account = match account
        .map(|id| AccountId::try_from(id.to_owned()))
        .transpose()
    {
        Ok(account) => account,
        Err(e) => {
            eprintln!("hocus-owl-window: {e}");
            return ExitCode::from(2);
        }
    };
    let conversation = match conversation
        .map(|c| ConversationId::try_from(c.to_owned()))
        .transpose()
    {
        Ok(conversation) => conversation,
        Err(e) => {
            eprintln!("hocus-owl-window: {e}");
            return ExitCode::from(2);
        }
    };
    // A notification's click: the focus its token gives, once the window
    // is open.
    let activation_token = owl_window::activate::from_env();
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("hocus-owl-window: {e}");
            return ExitCode::FAILURE;
        }
    };
    let daemon = match Daemon::beside_me() {
        Ok(daemon) => daemon,
        Err(e) => {
            eprintln!("hocus-owl-window: where am I? {e}");
            return ExitCode::FAILURE;
        }
    };
    let session_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    let boot = Boot {
        lang: Lang::from_env(),
        paths,
        daemon,
        account,
        conversation,
        activation_token,
        desktop: owl_window::desktop::Desktop::session(session_bus.clone()),
        session_bus,
        clock: owl_window::clock::Clock::System,
    };
    match owl_window::run(boot) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "the window");
            ExitCode::FAILURE
        }
    }
}
