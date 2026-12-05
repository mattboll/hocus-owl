//! The background process and the user's session (daily-use.md, sections
//! 3.1 to 3.3, 3.9): `--session` asks the user's service manager for the
//! unit, when it knows it; the windows started from the unit are moved
//! into a scope of their own, so a restart or a stop of the service never
//! takes one with it; and the session's bus closing stops the process, so
//! none outlives its session. With no service manager, each does nothing
//! and hocus-owl runs the same.

#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
use tokio::io::AsyncWriteExt;

#[cfg(target_os = "linux")]
use zbus::export::futures_core::Stream;
#[cfg(target_os = "linux")]
use zbus::{OwnedObjectPath, Variant as Value};

/// The user's service (`/usr/lib/systemd/user/hocus-owl.service`).
pub const UNIT: &str = "hocus-owl.service";
/// A window's move into its scope is waited for this long at most.
#[cfg(target_os = "linux")]
const SCOPE_WAIT: Duration = Duration::from_secs(2);
/// The service manager's answer to `StartUnit` is waited for this long.
#[cfg(target_os = "linux")]
const ASK_WAIT: Duration = Duration::from_secs(10);

#[cfg(target_os = "linux")]
#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    fn start_transient_unit(
        &self,
        name: &str,
        mode: &str,
        properties: &[(&str, Value<'_>)],
        aux: &[(&str, &[(&str, Value<'_>)])],
    ) -> zbus::Result<OwnedObjectPath>;

    fn subscribe(&self) -> zbus::Result<()>;

    #[zbus(signal)]
    fn job_removed(
        &self,
        id: u32,
        job: OwnedObjectPath,
        unit: &str,
        result: &str,
    ) -> zbus::Result<()>;
}

/// What systemd sets for each run of a unit.
pub const INVOCATION: &str = "INVOCATION_ID";

/// Whether this process is the user's service.
pub fn in_unit() -> bool {
    std::env::var_os(INVOCATION).is_some_and(|id| !id.is_empty())
}

/// What `--session` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// The service manager starts the unit (a no-op when it runs).
    Started,
    /// No service manager, or none that knows the unit: this process is
    /// the background process.
    Myself,
}

/// `hocus-owl-daemon --session` (section 3.2): asks the session bus's
/// service manager to start [`UNIT`].
#[cfg(target_os = "linux")]
pub async fn ask_for_unit(bus: Option<&str>) -> Asked {
    let Some(bus) = bus else {
        tracing::info!("no session bus: running as the background process");
        return Asked::Myself;
    };
    let asked = async {
        let connection = zbus::connection::Builder::address(bus).build().await?;
        let manager = ManagerProxy::new(&connection).await?;
        manager.start_unit(UNIT, "replace").await
    };
    match tokio::time::timeout(ASK_WAIT, asked).await {
        Ok(Ok(_job)) => {
            tracing::info!(unit = UNIT, "the user's service manager starts it");
            Asked::Started
        }
        Ok(Err(e)) => {
            // No systemd on the bus, or one that does not know the unit.
            tracing::info!(error = %e, "no service for hocus-owl: running as the background process");
            Asked::Myself
        }
        Err(_) => {
            tracing::warn!("the service manager did not answer: running as the background process");
            Asked::Myself
        }
    }
}

/// A window started held at its start ([`held`]): moved into a scope of
/// its own by the user's service manager, then let go, whatever came of
/// the move.
#[cfg(target_os = "linux")]
pub async fn into_scope(bus: String, pid: u32, mut release: tokio::process::ChildStdin) {
    let name = format!("app-hocus\\x2dowl-{pid}.scope");
    let moved = tokio::time::timeout(SCOPE_WAIT, move_into(&bus, &name, pid)).await;
    match moved {
        Ok(Ok(())) => tracing::info!(pid, "the window moved into a scope of its own"),
        Ok(Err(e)) => tracing::warn!(pid, error = %e, "the window's scope"),
        Err(_) => tracing::warn!(pid, "the window's scope: no answer in time"),
    }
    let _ = release.write_all(b"\n").await;
}

#[cfg(target_os = "linux")]
async fn move_into(bus: &str, name: &str, pid: u32) -> zbus::Result<()> {
    let connection = zbus::connection::Builder::address(bus).build().await?;
    let manager = ManagerProxy::new(&connection).await?;
    let mut removed = manager.receive_job_removed().await?;
    manager.subscribe().await?;
    let properties = [
        ("PIDs", Value::from(vec![pid])),
        ("CollectMode", Value::from("inactive-or-failed")),
    ];
    let job = manager
        .start_transient_unit(name, "fail", &properties, &[])
        .await?;
    // Done once its job is.
    while let Some(signal) = next(&mut removed).await {
        if signal.args().is_ok_and(|args| args.job == job) {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx)).await
}

/// `program`, held at its start: the shell its process starts as waits
/// for a line on its input (or the input's end) before it runs the
/// program in its place, the same PID, its input then nothing. Time for
/// [`into_scope`] to move it, the line written to its input then.
pub fn held(program: &std::path::Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(SHELL);
    command
        .arg("-c")
        .arg(r#"read -r _; exec "$0" "$@" < /dev/null"#)
        .arg(program)
        .stdin(std::process::Stdio::piped());
    command
}

/// The shell that holds a window at its start.
const SHELL: &str = "/bin/sh";

/// Ends once the session's bus at `address` has closed: logging out ends
/// it (section 3.3). Never, when it cannot be reached at start.
#[cfg(target_os = "linux")]
pub async fn bus_closed(address: Option<String>) {
    let Some(address) = address else {
        return std::future::pending().await;
    };
    let connected = async {
        zbus::connection::Builder::address(address.as_str())
            .build()
            .await
    };
    let connection = match connected.await {
        Ok(connection) => connection,
        Err(e) => {
            tracing::warn!(error = %e, "the session's bus, to stop with it");
            return std::future::pending().await;
        }
    };
    let mut messages = zbus::MessageStream::from(&connection);
    tracing::info!("following the session's bus, to stop with it");
    // Its stream ends, or errs, once the socket closed.
    loop {
        match next(&mut messages).await {
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                tracing::info!(error = %e, "the session's bus closed");
                return;
            }
            None => return,
        }
    }
}

/// No service manager to ask off Linux (a LaunchAgent on macOS, later:
/// docs/spikes/14-macos.md).
#[cfg(not(target_os = "linux"))]
pub async fn ask_for_unit(_bus: Option<&str>) -> Asked {
    tracing::info!(
        unit = UNIT,
        "no service manager: running as the background process"
    );
    Asked::Myself
}

/// No scope to move a window into: let go at once.
#[cfg(not(target_os = "linux"))]
pub async fn into_scope(_bus: String, _pid: u32, mut release: tokio::process::ChildStdin) {
    use tokio::io::AsyncWriteExt;
    let _ = release.write_all(b"\n").await;
}

/// No session bus to follow: never.
#[cfg(not(target_os = "linux"))]
pub async fn bus_closed(_address: Option<String>) {
    std::future::pending().await
}
