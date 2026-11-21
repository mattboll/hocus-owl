use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::marker::PhantomData;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{Helper, Sandbox};

/// The buses this process's bench started and still runs: the only ones
/// [`connect`] reaches.
static BUSES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A bus the bench did not start: the session's, or anyone's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignBus(pub String);

impl fmt::Display for ForeignBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "refusing the bus `{}`: a test talks only to a private bus the bench started for it, \
             never to the session's",
            self.0
        )
    }
}

impl std::error::Error for ForeignBus {}

/// A connection to `address`, only if it is a private bus this bench
/// started and still runs. Tests reach D-Bus through here alone, so no test
/// can talk to the developer's keyring by mistake.
pub async fn connect(address: &str) -> Result<zbus::Connection, ForeignBus> {
    let ours = BUSES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|a| a == address);
    if !ours {
        return Err(ForeignBus(address.to_owned()));
    }
    let connection = zbus::connection::Builder::address(address)
        .method_timeout(Duration::from_secs(10))
        .build()
        .await
        .unwrap_or_else(|e| panic!("cannot connect to the private bus `{address}`: {e}"));
    Ok(connection)
}

/// A `dbus-daemon` of the test's own. It starts nothing by activation: only
/// what the test starts is on it.
#[derive(Debug)]
pub struct PrivateBus<'s> {
    daemon: Helper,
    address: String,
    _sandbox: PhantomData<&'s Sandbox>,
}

const BUS_CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=RUNTIME</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

impl Sandbox {
    /// Starts a private bus in this sandbox.
    pub fn bus(&self) -> PrivateBus<'_> {
        // No `<servicedir>`: the system's service files would let the bus
        // start a keyring of its own, which no test could stop by PID.
        let config = tempfile::Builder::new()
            .prefix("bus-")
            .suffix(".conf")
            .tempfile_in(self.root())
            .expect("cannot write the bus's configuration");
        let runtime = self.runtime_dir();
        let text = BUS_CONFIG.replace(
            "RUNTIME",
            runtime.to_str().expect("the sandbox's path is UTF-8"),
        );
        fs::write(config.path(), text).expect("cannot write the bus's configuration");
        let (config_file, config_path) =
            config.keep().expect("cannot keep the bus's configuration");
        drop(config_file);

        let mut command = self.command("dbus-daemon");
        command
            .arg(format!("--config-file={}", config_path.display()))
            .args(["--nofork", "--print-address=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        let mut daemon = Helper::spawn("dbus-daemon", command);
        // Printed once it listens.
        let stdout = daemon.child().stdout.take().expect("piped");
        let mut address = String::new();
        BufReader::new(stdout)
            .read_line(&mut address)
            .expect("cannot read dbus-daemon's address");
        let address = address.trim().to_owned();
        assert!(
            !address.is_empty(),
            "dbus-daemon ended without listening: {:?}",
            daemon.ended()
        );
        BUSES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(address.clone());
        PrivateBus {
            daemon,
            address,
            _sandbox: PhantomData,
        }
    }

    /// Starts a private bus with an unlocked `gnome-keyring-daemon` on it,
    /// a Secret Service that keeps its keyrings in the sandbox's `HOME`.
    pub async fn keyring(&self) -> PrivateKeyring<'_> {
        let bus = self.bus();
        let mut command = self.command("gnome-keyring-daemon");
        command
            .args(["--foreground", "--unlock", "--components=secrets"])
            .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        let mut daemon = Helper::spawn("gnome-keyring-daemon", command);
        // `--unlock` reads the login keyring's password until the end of
        // its input; a fresh HOME gets a new keyring with it, unlocked.
        let mut stdin = daemon.child().stdin.take().expect("piped");
        stdin
            .write_all(b"owl-bench")
            .expect("cannot give gnome-keyring-daemon its password");
        drop(stdin);

        let connection = bus.connection().await;
        let dbus = zbus::fdo::DBusProxy::new(&connection)
            .await
            .expect("the bus answers");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let name = "org.freedesktop.secrets".try_into().expect("a bus name");
            if dbus.name_has_owner(name).await.unwrap_or(false) {
                break;
            }
            if let Some(status) = daemon.ended() {
                panic!("gnome-keyring-daemon ended before serving: {status}");
            }
            assert!(
                Instant::now() < deadline,
                "gnome-keyring-daemon did not serve within 10 s"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        PrivateKeyring { daemon, bus }
    }
}

impl PrivateBus<'_> {
    /// The address to give the programs a test starts, as
    /// `DBUS_SESSION_BUS_ADDRESS`.
    pub fn address(&self) -> &str {
        &self.address
    }

    pub async fn connection(&self) -> zbus::Connection {
        connect(&self.address)
            .await
            .expect("a bus the bench started")
    }

    pub fn pid(&self) -> u32 {
        self.daemon.pid()
    }
}

impl Drop for PrivateBus<'_> {
    fn drop(&mut self) {
        BUSES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|a| *a != self.address);
    }
}

/// A Secret Service of the test's own, on its private bus.
#[derive(Debug)]
pub struct PrivateKeyring<'s> {
    // Before the bus: stopped first.
    daemon: Helper,
    bus: PrivateBus<'s>,
}

impl<'s> PrivateKeyring<'s> {
    pub fn bus(&self) -> &PrivateBus<'s> {
        &self.bus
    }

    pub fn pid(&self) -> u32 {
        self.daemon.pid()
    }
}
