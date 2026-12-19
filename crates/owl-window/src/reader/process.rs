//! The reader process for the window's life (window-reading.md, section
//! 6; decision 0003): `hocus-owl-reader` started from beside the window,
//! confined by `owl_reader::client`, started again when it dies. Requests
//! go to it from a channel the window holds; its events come back as
//! [`Hosted`] messages. Its input and output run on two tasks, so that a
//! large load and a stream of tiles never wait on each other.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use iced::futures::SinkExt;
use iced::futures::channel::mpsc::Sender;
use owl_reader::{Event, Isolation, Reader, Request};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// Waited before starting a reader again; doubled while it dies within
/// [`STEADY`], up to [`MOST`].
const FIRST: Duration = Duration::from_millis(200);
const MOST: Duration = Duration::from_secs(5);
/// A reader that ran this long died by chance, not at start.
const STEADY: Duration = Duration::from_secs(10);

/// The program, beside the window's.
pub fn beside_me() -> PathBuf {
    owl_config::program::beside(owl_reader::PROGRAM)
}

/// What the reader process does, as the window hears it.
#[derive(Debug, Clone)]
pub enum Hosted {
    /// Started, and ready for requests on `requests`.
    Ready {
        requests: mpsc::UnboundedSender<Request>,
        pid: u32,
        isolation: Isolation,
    },
    Event(Box<Event>),
    /// It died (or would not start): what it held is gone; another is
    /// started soon.
    Gone,
}

/// Runs readers at `program` with `env` (`owl_reader::font_env`), one
/// after the other, until `out` closes.
pub async fn run(program: PathBuf, env: Vec<(String, OsString)>, mut out: Sender<Hosted>) {
    let mut wait = FIRST;
    // Its layer, said once for the window's life where it is less than
    // an empty root, as the extractor's is.
    let mut said_layer = false;
    loop {
        let started = Instant::now();
        match Reader::start_with(&program, &env).await {
            Ok(reader) => {
                let isolation = reader.isolation();
                if isolation != Isolation::Namespaces && !said_layer {
                    said_layer = true;
                    match isolation {
                        Isolation::Landlock { errno, abi } => tracing::info!(
                            errno,
                            abi,
                            "the system refuses the reader namespaces of its own: Landlock and \
                             seccomp confine it instead"
                        ),
                        _ => tracing::warn!(
                            confinement = ?isolation,
                            "the system refuses the reader its confinement: it runs with the \
                             user's files in reach, with no network code and its cleaning step"
                        ),
                    }
                }
                let pid = reader.id().unwrap_or_default();
                let (mut requests, mut events, child) = reader.into_parts();
                let (to_reader, mut asked) = mpsc::unbounded_channel::<Request>();
                let writer = tokio::spawn(async move {
                    while let Some(request) = asked.recv().await {
                        if requests.send(&request).await.is_err() {
                            break;
                        }
                    }
                });
                let ready = Hosted::Ready {
                    requests: to_reader,
                    pid,
                    isolation,
                };
                if out.send(ready).await.is_err() {
                    writer.abort();
                    return;
                }
                loop {
                    match events.next().await {
                        Ok(event) => {
                            if out.send(Hosted::Event(Box::new(event))).await.is_err() {
                                writer.abort();
                                return;
                            }
                        }
                        Err(e) => {
                            tracing::warn!(pid, error = %e, "the reader died: starting another");
                            break;
                        }
                    }
                }
                writer.abort();
                // Killed, if it is not gone already, and waited for: a
                // child dropped is reaped only when tokio gets to it
                // (#232). Apart, so that one stuck in the kernel does not
                // hold the next.
                let mut child = child;
                tokio::spawn(async move {
                    if let Err(e) = child.kill().await {
                        tracing::warn!(pid, error = %e, "the reader's end");
                    }
                });
            }
            Err(e) => {
                tracing::error!(
                    program = %program.display(),
                    error = %e,
                    "the reader does not start"
                );
            }
        }
        if out.send(Hosted::Gone).await.is_err() {
            return;
        }
        // A reader that ran a while is started again soon; one that keeps
        // dying, less and less often.
        let pause = if started.elapsed() > STEADY {
            FIRST
        } else {
            wait
        };
        wait = (pause * 2).min(MOST);
        tokio::time::sleep(pause).await;
    }
}
