//! hocus-owl-window: the window. `hocus-owl` without argument starts it,
//! and so does the background process when the tray or a notification
//! asks for it, with `--account ID` for the account to show, and
//! `--conversation ID` for the conversation to open (daily-use.md, section
//! 1.8) and `--message ID` for its mail to read (smoothness.md, section
//! 5.2), `--sheet reconnect` for its reconnecting sheet (section 4.6),
//! `--place outbox --outbox ID` for a send stuck (section 5.3); a Wayland
//! compositor's token in `XDG_ACTIVATION_TOKEN`. After an upgrade the
//! window runs itself again with `--place`, `--draft`, `--size` and
//! `--maximized` too (section 3.6). `--mailto LINK` opens a new message on
//! a link the desktop handed `hocus-owl` (section 6.3).

use std::process::ExitCode;

use owl_config::Paths;
use owl_link::ShowSheet;
use owl_types::{AccountId, ConversationId, DraftId, LocalId, OutboxId};
use owl_window::link::Daemon;
use owl_window::list::Place;
use owl_window::{Boot, Restart};
use owl_words::Lang;

const USAGE: &str = "usage: hocus-owl-window [--account ACCOUNT [--conversation CONVERSATION
                         [--message MESSAGE]]
                         [--place PLACE] [--draft DRAFT] [--sheet reconnect]
                         [--outbox ENTRY]] [--size WxH] [--maximized]
                         [--mailto LINK]

The window of Hocus Owl; `hocus-owl` starts it.";

/// What the command line asks.
#[derive(Default)]
struct Asked {
    account: Option<AccountId>,
    conversation: Option<ConversationId>,
    restart: Restart,
}

/// The command line, or what is wrong with it.
fn asked(args: &[String]) -> Result<Asked, String> {
    let mut asked = Asked::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--account" => {
                asked.account = Some(AccountId::try_from(value()?).map_err(|e| e.to_string())?)
            }
            "--conversation" => {
                asked.conversation =
                    Some(ConversationId::try_from(value()?).map_err(|e| e.to_string())?);
            }
            "--message" => {
                let id = value()?;
                asked.restart.message = Some(LocalId(
                    id.parse().map_err(|_| format!("{id} is not a message"))?,
                ));
            }
            "--place" => {
                let name = value()?;
                asked.restart.place =
                    Some(Place::named(&name).ok_or_else(|| format!("no place {name}"))?);
            }
            "--draft" => {
                let id = value()?;
                asked.restart.draft = Some(DraftId(
                    id.parse().map_err(|_| format!("{id} is not a draft"))?,
                ));
            }
            "--size" => {
                let size = value()?;
                let (w, h) = size
                    .split_once(['x', '×'])
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .ok_or_else(|| format!("{size} is not a size (W×H)"))?;
                asked.restart.size = Some((w, h));
            }
            "--sheet" => {
                let name = value()?;
                asked.restart.sheet =
                    Some(ShowSheet::named(&name).ok_or_else(|| format!("no sheet {name}"))?);
            }
            "--outbox" => {
                let id = value()?;
                asked.restart.outbox = Some(OutboxId(
                    id.parse()
                        .map_err(|_| format!("{id} is not an outbox entry"))?,
                ));
            }
            "--maximized" => asked.restart.maximized = true,
            "--mailto" => asked.restart.mailto = Some(value()?),
            other => return Err(format!("{other} is not an option")),
        }
    }
    let on_account = asked.conversation.is_some()
        || asked.restart.place.is_some()
        || asked.restart.draft.is_some()
        || asked.restart.sheet.is_some()
        || asked.restart.outbox.is_some();
    if on_account && asked.account.is_none() {
        return Err(
            "--conversation, --place, --draft, --sheet and --outbox need --account".to_owned(),
        );
    }
    // A send's entry is shown in Boîte d'envoi.
    if asked.restart.outbox.is_some() && asked.restart.place.is_none() {
        asked.restart.place = Some(Place::Outbox);
    }
    Ok(asked)
}

fn main() -> ExitCode {
    owl_config::program::read_at_start();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
    log_panics();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("hocus-owl-window {}", owl_link::version());
        return ExitCode::SUCCESS;
    }
    let Asked {
        account,
        conversation,
        restart,
    } = match asked(&args) {
        Ok(asked) => asked,
        Err(e) => {
            eprintln!("hocus-owl-window: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    // The reader and the programs the window before this one started
    // (#232).
    #[cfg(target_os = "linux")]
    owl_link::children::reap_inherited();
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
    let daemon = Daemon::beside_me();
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
        restart,
    };
    match owl_window::run(boot) {
        Ok(()) => {
            tracing::info!("the window ended");
            ExitCode::SUCCESS
        }
        Err(e) => {
            tracing::error!(error = %e, "the window");
            ExitCode::FAILURE
        }
    }
}

/// A panic logged with where it came from before the window ends: the
/// default hook's lines say neither, without `RUST_BACKTRACE` (#172).
fn log_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(panic = %info, %backtrace, "the window ends on a panic");
        default(info);
    }));
}
