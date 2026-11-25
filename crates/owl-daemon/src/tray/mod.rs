//! The tray icon (window-reading.md, section 11): a StatusNotifierItem on
//! the session's bus, registered with `org.kde.StatusNotifierWatcher` and
//! again whenever one appears; with none, no icon, and nothing else
//! changes. The owl's dot says the inboxes of the accounts that notify:
//! red for an unread important mail, blue for any unread mail, none
//! otherwise; read again once a second at most after the stores change.
//! A click starts the window, brings it to the front, or closes it when
//! it is in front (#133). No menu.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use owl_config::Presence;
use owl_store::{InboxUnread, Reader};
use owl_types::AccountId;
use owl_words::Lang;
use tokio::sync::watch;
use tokio::time::Instant;
use zbus::export::futures_core::Stream;
use zbus::object_server::SignalEmitter;

use crate::daemon::Daemon;

pub mod pixmap;

use pixmap::{Dot, Pixmap};

/// The item's object, as hosts look for it.
const PATH: &str = "/StatusNotifierItem";
/// The application's name, on the item and its tooltip.
const APP: &str = "hocus-owl";
/// The dot is read again at most this often.
const EVERY: Duration = Duration::from_secs(1);

/// The name hosts know the item by: one an item, by process.
fn bus_name() -> String {
    format!("org.kde.StatusNotifierItem-{}-1", std::process::id())
}

/// What the icon says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub dot: Dot,
    /// The tooltip's lines, one a notifying account.
    pub lines: Vec<String>,
    /// The first notifying account with an important unread mail: where a
    /// click opens the window.
    pub important: Option<AccountId>,
}

/// An account that notifies, and its inbox: in the configuration's order.
pub struct Counted {
    pub id: AccountId,
    pub name: String,
    pub inbox: InboxUnread,
}

impl Look {
    pub fn of(accounts: &[Counted], lang: Lang) -> Look {
        let important = accounts.iter().find(|a| a.inbox.important > 0);
        let dot = if important.is_some() {
            Dot::Red
        } else if accounts.iter().any(|a| a.inbox.unread > 0) {
            Dot::Blue
        } else {
            Dot::None
        };
        let lines = accounts
            .iter()
            .map(|a| {
                let name = a.name.as_str();
                let InboxUnread { unread, important } = a.inbox;
                if important > 0 {
                    owl_words::tray::important(
                        lang,
                        owl_words::tray::Important { n: important, name },
                    )
                } else if unread > 0 {
                    owl_words::tray::unread(lang, owl_words::tray::Unread { n: unread, name })
                } else {
                    owl_words::tray::all_read(lang, name)
                }
            })
            .collect();
        Look {
            dot,
            lines,
            important: important.map(|a| a.id.clone()),
        }
    }

    fn status(&self) -> &'static str {
        if self.dot == Dot::Red {
            "NeedsAttention"
        } else {
            "Active"
        }
    }
}

/// Serves the icon on the bus at `address` until the task is dropped.
pub async fn run(daemon: Arc<Daemon>, address: String) {
    let lang = Lang::from_env();
    // Followed before the first reading: no change falls between the two.
    let wake = daemon.wake.subscribe();
    let pixmaps = Arc::new(Dot::ALL.map(|dot| (dot, pixmap::pixmaps(dot))));
    let look = Arc::new(Mutex::new(look(&daemon, lang).await));
    let item = Item {
        look: look.clone(),
        pixmaps,
        daemon: daemon.clone(),
        token: Mutex::default(),
    };
    let name = bus_name();
    let connection = zbus::connection::Builder::address(address.as_str())
        .serve_at(PATH, item)
        .name(name.as_str())
        .build()
        .await;
    let connection = match connection {
        Ok(connection) => connection,
        Err(e) => {
            tracing::warn!(error = %e, "no tray icon: the session's bus refused it");
            return;
        }
    };
    let emitter = match SignalEmitter::new(&connection, PATH) {
        Ok(emitter) => emitter,
        Err(e) => {
            tracing::error!(error = %e, "the tray icon's signals");
            return;
        }
    };
    // Both until the task is dropped.
    tokio::join!(
        follow_watchers(connection.clone(), name),
        keep_up(&daemon, wake, &look, &emitter, lang)
    );
}

/// The icon read again after the stores change, once a second at most.
async fn keep_up(
    daemon: &Daemon,
    mut wake: watch::Receiver<()>,
    look: &Mutex<Look>,
    emitter: &SignalEmitter<'_>,
    lang: Lang,
) {
    let mut read_at = Instant::now();
    loop {
        if wake.changed().await.is_err() {
            return;
        }
        tokio::time::sleep_until(read_at + EVERY).await;
        // What changed while it waited is read now.
        wake.borrow_and_update();
        read_at = Instant::now();
        let now = self::look(daemon, lang).await;
        let before = std::mem::replace(&mut *lock(look), now.clone());
        if let Err(e) = tell(emitter, &before, &now).await {
            tracing::warn!(error = %e, "telling the tray its icon changed");
        }
    }
}

/// The signals hosts read the item again on.
async fn tell(emitter: &SignalEmitter<'_>, before: &Look, now: &Look) -> zbus::Result<()> {
    if before.dot != now.dot {
        tracing::info!(dot = ?now.dot, "the tray's dot");
        Item::new_icon(emitter).await?;
        Item::new_attention_icon(emitter).await?;
        Item::new_status(emitter, now.status()).await?;
    }
    if before.lines != now.lines {
        Item::new_tool_tip(emitter).await?;
    }
    Ok(())
}

/// The notifying accounts' inboxes, read on a blocking thread.
async fn look(daemon: &Daemon, lang: Lang) -> Look {
    let (accounts, _) = daemon.every_account();
    let notifying: Vec<_> = accounts
        .into_iter()
        // A kept copy is never connected: nothing new to tell.
        .filter(|(settings, _)| settings.presence == Presence::Notify && !settings.kept)
        .filter_map(|(settings, dir)| Some((settings.id, settings.name, dir.ok()?)))
        .collect();
    let counted = tokio::task::spawn_blocking(move || {
        notifying
            .into_iter()
            .filter_map(|(id, name, dir)| {
                let read = Reader::open(&dir, &id)
                    .map_err(|e| e.to_string())
                    .and_then(|reader| reader.inbox_unread().map_err(|e| e.to_string()));
                match read {
                    Ok(inbox) => Some(Counted { id, name, inbox }),
                    Err(e) => {
                        tracing::error!(account = %id, error = %e, "reading the inbox for the tray");
                        None
                    }
                }
            })
            .collect::<Vec<_>>()
    })
    .await;
    match counted {
        Ok(counted) => Look::of(&counted, lang),
        Err(e) => {
            tracing::error!(error = %e, "reading the inboxes for the tray: its thread ended badly");
            Look::of(&[], lang)
        }
    }
}

#[zbus::proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_service = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
trait Watcher {
    fn register_status_notifier_item(&self, service: &str) -> zbus::Result<()>;
}

/// Registers the item with the watcher now, and again each time one
/// appears (the desktop's shell restarted).
async fn follow_watchers(connection: zbus::Connection, name: String) {
    let watcher = match WatcherProxy::builder(&connection)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
    {
        Ok(watcher) => watcher,
        Err(e) => {
            tracing::error!(error = %e, "following the tray's watcher");
            return;
        }
    };
    // Followed before the first try, so none is missed between the two.
    let mut owners = match watcher.inner().receive_owner_changed().await {
        Ok(owners) => owners,
        Err(e) => {
            tracing::error!(error = %e, "following the tray's watcher");
            return;
        }
    };
    register(&watcher, &name).await;
    while let Some(owner) = next(&mut owners).await {
        if owner.is_some() {
            register(&watcher, &name).await;
        }
    }
}

async fn register(watcher: &WatcherProxy<'_>, name: &str) {
    match watcher.register_status_notifier_item(name).await {
        Ok(()) => tracing::info!("the tray icon registered"),
        Err(e) => tracing::info!(error = %e, "no tray to show the icon in, for now"),
    }
}

async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx)).await
}

/// The item hosts read: org.kde.StatusNotifierItem.
struct Item {
    look: Arc<Mutex<Look>>,
    pixmaps: Arc<[(Dot, Vec<Pixmap>); 3]>,
    daemon: Arc<Daemon>,
    /// The compositor's token for the click a host is about to tell
    /// (`ProvideXdgActivationToken`), spent by that click.
    token: Mutex<Option<String>>,
}

impl Item {
    fn look(&self) -> Look {
        lock(&self.look).clone()
    }

    fn icon(&self) -> Vec<Pixmap> {
        let dot = self.look().dot;
        self.pixmaps
            .iter()
            .find(|(d, _)| *d == dot)
            .map(|(_, pixmaps)| pixmaps.clone())
            .unwrap_or_default()
    }
}

/// A tooltip: an icon's name, its pixmaps, a title and a text.
type ToolTip = (String, Vec<Pixmap>, String, String);

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "Communications"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        APP
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        APP
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        self.look().status()
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        self.icon()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    /// The red owl, for hosts that show this one while it needs attention.
    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
        self.icon()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> ToolTip {
        let text = self
            .look()
            .lines
            .iter()
            .map(|line| markup_escaped(line))
            .collect::<Vec<_>>()
            .join("\n");
        (String::new(), Vec::new(), APP.to_owned(), text)
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    /// A click: the window in front closes; else it is shown, or started,
    /// on the account with an important unread mail if any, with the
    /// click's token when the host gave one.
    fn activate(&self, _x: i32, _y: i32) {
        let token = lock(&self.token).take();
        let important = self.look().important;
        self.daemon.windows.clicked(crate::windows::Showing {
            account: important,
            token,
            ..crate::windows::Showing::default()
        });
    }

    /// The newer hosts' (KDE's, Hocuspanda's) token for the click they
    /// tell next: SNI's `Activate` carries none, and the window, another
    /// process, may take the focus only with one.
    fn provide_xdg_activation_token(&self, token: String) {
        *lock(&self.token) = Some(token);
    }

    // A token given before another gesture is not the next click's.
    fn secondary_activate(&self, _x: i32, _y: i32) {
        lock(&self.token).take();
    }

    fn context_menu(&self, _x: i32, _y: i32) {
        lock(&self.token).take();
    }

    fn scroll(&self, _delta: i32, _orientation: &str) {
        lock(&self.token).take();
    }

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_attention_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

/// The tooltip's text may hold markup (the specification's subset): an
/// account's name is said as written.
fn markup_escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(id: &str, name: &str, unread: u64, important: u64) -> Counted {
        Counted {
            id: AccountId::try_from(id.to_owned()).unwrap(),
            name: name.to_owned(),
            inbox: InboxUnread { unread, important },
        }
    }

    #[test]
    fn the_dot_is_the_most_urgent_account_s_and_a_line_says_each() {
        let none = Look::of(&[counted("leo", "Léo", 0, 0)], Lang::French);
        assert_eq!((none.dot, none.status()), (Dot::None, "Active"));
        let blue = Look::of(
            &[counted("leo", "Léo", 0, 0), counted("perso", "Perso", 3, 0)],
            Lang::French,
        );
        assert_eq!(
            (blue.dot, blue.status(), blue.important),
            (Dot::Blue, "Active", None)
        );
        let accounts = [
            counted("leo", "Léo", 0, 0),
            counted("travail", "Travail", 5, 2),
            counted("perso", "Perso", 1, 1),
        ];
        let red = Look::of(&accounts, Lang::French);
        assert_eq!((red.dot, red.status()), (Dot::Red, "NeedsAttention"));
        assert_eq!(
            red.important.as_ref().map(AccountId::as_str),
            Some("travail")
        );
        assert_eq!(
            red.lines,
            [
                "Léo\u{202F}: tout est lu",
                "Travail\u{202F}: 2 importants non lus",
                "Perso\u{202F}: 1 important non lu"
            ]
        );
        let english = Look::of(&accounts, Lang::English);
        assert_eq!(
            english.lines,
            [
                "Léo: all read",
                "Travail: 2 important unread",
                "Perso: 1 important unread"
            ]
        );
        assert_eq!(Look::of(&[], Lang::English).dot, Dot::None);
    }

    #[test]
    fn a_name_is_said_as_written_in_the_tooltip() {
        assert_eq!(markup_escaped("R&D <bureau>"), "R&amp;D &lt;bureau&gt;");
    }
}
