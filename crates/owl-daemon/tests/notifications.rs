//! The desktop's notification server, faked on the bench's private bus
//! (daily-use.md, section 1.10): it owns `org.freedesktop.Notifications`,
//! answers its capabilities (with or without `actions`), records each
//! `Notify` and `CloseNotification`, and plays the user: a click, a
//! button, a dismissal. The tests of `notify::`, `signin::` and `outbox::`
//! share it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use owl_bench::PrivateBus;
use zbus::OwnedVariant;
use zbus::object_server::SignalEmitter;

use crate::common::Daemon;

const PATH: &str = "/org/freedesktop/Notifications";
const NAME: &str = "org.freedesktop.Notifications";
/// Long enough for a copy of a few mails and its keeping up, under load.
const PATIENCE: Duration = Duration::from_secs(60);

/// What the fake server was asked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    Notify(Notified),
    Close(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Notified {
    pub(crate) id: u32,
    pub(crate) replaces: u32,
    pub(crate) app: String,
    pub(crate) icon: String,
    pub(crate) summary: String,
    pub(crate) body: String,
    pub(crate) actions: Vec<String>,
    pub(crate) category: Option<String>,
    pub(crate) urgency: Option<u8>,
    pub(crate) transient: Option<bool>,
    /// The `image-data` hint's width and height.
    pub(crate) image: Option<(i32, i32)>,
    pub(crate) desktop_entry: Option<String>,
    pub(crate) expire: i32,
}

/// The desktop's notification server, as the test plays it.
struct FakeServer {
    calls: Arc<Mutex<Vec<Call>>>,
    next: Arc<AtomicU32>,
    actions: bool,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl FakeServer {
    fn get_capabilities(&self) -> Vec<String> {
        let mut capabilities = vec!["body".to_owned(), "body-markup".to_owned()];
        if self.actions {
            capabilities.push("actions".to_owned());
        }
        capabilities
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "Fake".to_owned(),
            "hocus-owl's tests".to_owned(),
            "1.0".to_owned(),
            "1.2".to_owned(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.next.fetch_add(1, Ordering::SeqCst)
        };
        let hint = |name: &str| hints.get(name).and_then(|v| v.try_clone().ok());
        let image = hint("image-data").and_then(|v| {
            <(i32, i32, i32, bool, i32, i32, Vec<u8>)>::try_from(v)
                .ok()
                .map(|(w, h, ..)| (w, h))
        });
        let notified = Notified {
            id,
            replaces: replaces_id,
            app: app_name,
            icon: app_icon,
            summary,
            body,
            actions,
            category: hint("category").and_then(|v| String::try_from(v).ok()),
            urgency: hint("urgency").and_then(|v| u8::try_from(v).ok()),
            transient: hint("transient").and_then(|v| bool::try_from(v).ok()),
            image,
            desktop_entry: hint("desktop-entry").and_then(|v| String::try_from(v).ok()),
            expire: expire_timeout,
        };
        self.calls.lock().unwrap().push(Call::Notify(notified));
        id
    }

    async fn close_notification(
        &self,
        id: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        self.calls.lock().unwrap().push(Call::Close(id));
        let _ = FakeServer::notification_closed(&emitter, id, 3).await;
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn activation_token(
        emitter: &SignalEmitter<'_>,
        id: u32,
        activation_token: &str,
    ) -> zbus::Result<()>;
}

/// The fake on the bench's bus, owning the server's name.
pub(crate) struct Server {
    connection: zbus::Connection,
    calls: Arc<Mutex<Vec<Call>>>,
    next: Arc<AtomicU32>,
}

impl Server {
    pub(crate) async fn start(bus: &PrivateBus<'_>, actions: bool) -> Server {
        Server::again(bus, actions, Arc::default(), Arc::new(AtomicU32::new(1))).await
    }

    pub(crate) async fn again(
        bus: &PrivateBus<'_>,
        actions: bool,
        calls: Arc<Mutex<Vec<Call>>>,
        next: Arc<AtomicU32>,
    ) -> Server {
        let connection = bus.connection().await;
        let fake = FakeServer {
            calls: calls.clone(),
            next: next.clone(),
            actions,
        };
        connection.object_server().at(PATH, fake).await.unwrap();
        connection.request_name(NAME).await.unwrap();
        Server {
            connection,
            calls,
            next,
        }
    }

    /// The server's process ends: its name has no owner.
    pub(crate) async fn stop(self) -> (Arc<Mutex<Vec<Call>>>, Arc<AtomicU32>) {
        self.connection.release_name(NAME).await.unwrap();
        (self.calls, self.next)
    }

    pub(crate) fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    pub(crate) fn notified(&self) -> Vec<Notified> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Notify(n) => Some(n),
                Call::Close(_) => None,
            })
            .collect()
    }

    pub(crate) fn closed(&self) -> Vec<u32> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Close(id) => Some(id),
                Call::Notify(_) => None,
            })
            .collect()
    }

    /// Waits until the calls are `done`.
    pub(crate) async fn until(&self, daemon: &Daemon, what: &str, done: impl Fn(&[Call]) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(&self.calls()) {
            assert!(
                Instant::now() < deadline,
                "never {what}: {:#?}\n{}",
                self.calls(),
                daemon.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The `n`-th notification sent (from 0), once it is.
    pub(crate) async fn nth(&self, daemon: &Daemon, n: usize) -> Notified {
        self.until(daemon, &format!("{} notifications", n + 1), |calls| {
            calls
                .iter()
                .filter(|c| matches!(c, Call::Notify(_)))
                .count()
                > n
        })
        .await;
        self.notified()[n].clone()
    }

    pub(crate) async fn closes(&self, daemon: &Daemon, id: u32) {
        self.until(daemon, &format!("closed {id}"), |calls| {
            calls.contains(&Call::Close(id))
        })
        .await;
    }

    pub(crate) fn emitter(&self) -> SignalEmitter<'_> {
        SignalEmitter::new(&self.connection, PATH).unwrap()
    }

    /// A click on the notification: the compositor's token, then the
    /// default action (Notifications 1.2).
    pub(crate) async fn click(&self, id: u32, token: &str) {
        FakeServer::activation_token(&self.emitter(), id, token)
            .await
            .unwrap();
        FakeServer::action_invoked(&self.emitter(), id, "default")
            .await
            .unwrap();
    }

    pub(crate) async fn action(&self, id: u32, key: &str) {
        FakeServer::action_invoked(&self.emitter(), id, key)
            .await
            .unwrap();
    }

    /// The user's ✕.
    pub(crate) async fn dismiss(&self, id: u32) {
        FakeServer::notification_closed(&self.emitter(), id, 2)
            .await
            .unwrap();
    }
}
