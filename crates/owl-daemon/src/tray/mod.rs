//! The tray icon (window-reading.md, section 11): a StatusNotifierItem on
//! the session's bus, registered with `org.kde.StatusNotifierWatcher` and
//! again whenever one appears; with none, no icon, and nothing else
//! changes. The owl's dot says what came to the inboxes of the accounts
//! that notify since the user last looked (daily-use.md, section 7): red
//! for new important mail, amber while an account needs signing in again
//! (section 4.3), blue for new mail, none otherwise; read again once a
//! second at most after the stores, the syncs' states or a look change.
//! A click starts the window, brings it to the front, or closes it when
//! it is in front (#133). No menu.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use owl_config::Presence;
use owl_store::{InboxNew, Reader};
use owl_sync::Storage;
use owl_types::AccountId;
use owl_words::Lang;
use tokio::sync::watch;
use tokio::time::Instant;
use zbus::export::futures_core::Stream;
use zbus::object_server::SignalEmitter;

use crate::daemon::Daemon;
use crate::syncing::Run;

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
    /// The tooltip's lines, one a notifying account, and one for an
    /// account that makes the dot amber.
    pub lines: Vec<String>,
    /// Where a click with no window opens it: the first notifying account
    /// with new important mail, else with new mail.
    pub open: Option<AccountId>,
}

/// An account the tray says something of: in the configuration's order.
pub struct Counted {
    pub id: AccountId,
    pub name: String,
    /// "Me prévient": its new mail counts.
    pub notifies: bool,
    /// What came to its inbox since the user last looked.
    pub inbox: InboxNew,
    /// It needs signing in again, and section 4.1 would tell it: it
    /// notifies, or something of the user's waits on it.
    pub sign_in: bool,
}

impl Look {
    pub fn of(accounts: &[Counted], lang: Lang) -> Look {
        let notifying = || accounts.iter().filter(|a| a.notifies);
        let important = notifying().find(|a| a.inbox.important > 0);
        let new = notifying().find(|a| a.inbox.new > 0);
        // Red wins: new important mail is the more urgent.
        let dot = if important.is_some() {
            Dot::Red
        } else if accounts.iter().any(|a| a.sign_in) {
            Dot::Amber
        } else if new.is_some() {
            Dot::Blue
        } else {
            Dot::None
        };
        let lines = accounts
            .iter()
            .filter(|a| a.notifies || a.sign_in)
            .map(|a| line(a, lang))
            .collect();
        Look {
            dot,
            lines,
            open: important.or(new).map(|a| a.id.clone()),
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

/// "Travail : 3 nouveaux, dont 1 important", "Perso : rien de nouveau",
/// "Perso : à reconnecter".
fn line(account: &Counted, lang: Lang) -> String {
    use owl_words::tray as w;
    let name = account.name.as_str();
    let InboxNew { new, important } = account.inbox;
    if account.sign_in {
        return owl_words::notify::sign_in(lang, name);
    }
    if new == 0 {
        return w::nothing_new(lang, name);
    }
    let mut line = w::new(lang, w::New { n: new, name });
    if important > 0 {
        line.push_str(&w::of_them_important(lang, important));
    }
    line
}

/// Serves the icon on the bus at `address` until the task is dropped.
pub async fn run(daemon: Arc<Daemon>, address: String) {
    let lang = Lang::from_env();
    // Followed before the first reading: no change falls between the two.
    let wake = Wake {
        stores: daemon.wake.subscribe(),
        runs: daemon.runs.subscribe(),
        looked: daemon.looked.subscribe(),
    };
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

/// What the icon is read again after: a store's change, a sync's state,
/// the user's look.
struct Wake {
    stores: watch::Receiver<()>,
    runs: watch::Receiver<()>,
    looked: watch::Receiver<Option<i64>>,
}

impl Wake {
    /// The next change; `false` once the process ends.
    async fn changed(&mut self) -> bool {
        tokio::select! {
            changed = self.stores.changed() => changed.is_ok(),
            changed = self.runs.changed() => changed.is_ok(),
            changed = self.looked.changed() => changed.is_ok(),
        }
    }

    /// What changed while it waited is read now.
    fn seen(&mut self) {
        self.stores.borrow_and_update();
        self.runs.borrow_and_update();
        self.looked.borrow_and_update();
    }
}

/// The icon read again after a change, once a second at most.
async fn keep_up(
    daemon: &Daemon,
    mut wake: Wake,
    look: &Mutex<Look>,
    emitter: &SignalEmitter<'_>,
    lang: Lang,
) {
    let mut read_at = Instant::now();
    loop {
        if !wake.changed().await {
            return;
        }
        tokio::time::sleep_until(read_at + EVERY).await;
        wake.seen();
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

/// The accounts the tray speaks of: their inboxes read on a blocking
/// thread, from when the user last looked (this run's look, or the latest
/// any store kept: looking is at every account at once).
async fn look(daemon: &Daemon, lang: Lang) -> Look {
    let (accounts, _) = daemon.every_account();
    let mut speaking = Vec::new();
    for (settings, dir) in accounts {
        // A kept copy is never connected: nothing new to tell.
        if settings.kept {
            continue;
        }
        let Ok(dir) = dir else { continue };
        let notifies = settings.presence == Presence::Notify;
        let sign_in = needs_sign_in(daemon, &settings.id, notifies).await;
        if notifies || sign_in {
            speaking.push((settings.id, settings.name, dir, notifies, sign_in));
        }
    }
    // Mail that comes while a window is focused is seen as it comes: he
    // is looking.
    if daemon.windows.any_focused() {
        daemon.still_looking();
    }
    let looked = *daemon.looked.borrow();
    let counted = tokio::task::spawn_blocking(move || {
        let readers: Vec<_> = speaking
            .into_iter()
            .filter_map(|(id, name, dir, notifies, sign_in)| {
                match Reader::open(&dir, &id) {
                    Ok(reader) => Some((reader, id, name, notifies, sign_in)),
                    Err(e) => {
                        tracing::error!(account = %id, error = %e, "reading the inbox for the tray");
                        None
                    }
                }
            })
            .collect();
        let since = readers
            .iter()
            .filter_map(|(reader, id, ..)| match reader.looked_at() {
                Ok(at) => at,
                Err(e) => {
                    tracing::error!(account = %id, error = %e, "reading when the user looked");
                    None
                }
            })
            .chain(looked)
            .max();
        readers
            .into_iter()
            .filter_map(|(reader, id, name, notifies, sign_in)| {
                let inbox = if notifies {
                    match reader.inbox_new(since) {
                        Ok(inbox) => inbox,
                        Err(e) => {
                            tracing::error!(account = %id, error = %e, "reading the inbox for the tray");
                            return None;
                        }
                    }
                } else {
                    InboxNew::default()
                };
                Some(Counted {
                    id,
                    name,
                    notifies,
                    inbox,
                    sign_in,
                })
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

/// Whether the account needs signing in again where section 4.1 would
/// tell it: one that notifies, or one where something of the user's waits.
async fn needs_sign_in(daemon: &Daemon, id: &AccountId, notifies: bool) -> bool {
    let refused = match daemon.running(id).map(|r| r.run) {
        Some(Run::NeedsSignIn(words)) => words
            .reason()
            .is_some_and(crate::notify::said::tells_sign_in),
        _ => false,
    };
    if !refused || notifies {
        return refused;
    }
    let Ok((writer, _)) = daemon.writer(id) else {
        return false;
    };
    match writer.run(|store| store.unsent()).await {
        Ok(Ok(unsent)) => unsent.any(),
        Ok(Err(e)) => {
            tracing::error!(account = %id, error = %e, "counting what waits on the account");
            false
        }
        Err(owl_sync::Gone) => false,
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
    pixmaps: Arc<[(Dot, Vec<Pixmap>); 4]>,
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
    /// on the account with new important mail, else new mail, with the
    /// click's token when the host gave one.
    fn activate(&self, _x: i32, _y: i32) {
        let token = lock(&self.token).take();
        let open = self.look().open;
        self.daemon.windows.clicked(crate::windows::Showing {
            account: open,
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

    fn counted(id: &str, name: &str, new: u64, important: u64) -> Counted {
        Counted {
            id: AccountId::try_from(id.to_owned()).unwrap(),
            name: name.to_owned(),
            notifies: true,
            inbox: InboxNew { new, important },
            sign_in: false,
        }
    }

    fn refused(mut account: Counted, notifies: bool) -> Counted {
        account.sign_in = true;
        account.notifies = notifies;
        account
    }

    #[test]
    fn the_dot_is_the_most_urgent_account_s_and_a_line_says_each() {
        let none = Look::of(&[counted("leo", "Léo", 0, 0)], Lang::French);
        assert_eq!(
            (none.dot, none.status(), none.open),
            (Dot::None, "Active", None)
        );
        assert_eq!(none.lines, ["Léo\u{202F}: rien de nouveau"]);
        let blue = Look::of(
            &[counted("leo", "Léo", 0, 0), counted("perso", "Perso", 3, 0)],
            Lang::French,
        );
        assert_eq!((blue.dot, blue.status()), (Dot::Blue, "Active"));
        assert_eq!(blue.open.as_ref().map(AccountId::as_str), Some("perso"));
        let accounts = [
            counted("leo", "Léo", 0, 0),
            counted("perso", "Perso", 1, 0),
            counted("travail", "Travail", 3, 1),
        ];
        let red = Look::of(&accounts, Lang::French);
        assert_eq!((red.dot, red.status()), (Dot::Red, "NeedsAttention"));
        assert_eq!(red.open.as_ref().map(AccountId::as_str), Some("travail"));
        assert_eq!(
            red.lines,
            [
                "Léo\u{202F}: rien de nouveau",
                "Perso\u{202F}: 1 nouveau",
                "Travail\u{202F}: 3 nouveaux, dont 1 important"
            ]
        );
        let english = Look::of(&accounts, Lang::English);
        assert_eq!(
            english.lines,
            [
                "Léo: nothing new",
                "Perso: 1 new",
                "Travail: 3 new, 1 important"
            ]
        );
        let two = Look::of(&[counted("travail", "Travail", 2, 2)], Lang::French);
        assert_eq!(
            two.lines,
            ["Travail\u{202F}: 2 nouveaux, dont 2 importants"]
        );
        assert_eq!(Look::of(&[], Lang::English).dot, Dot::None);
    }

    /// Section 4.3: amber while an account needs signing in, its line said
    /// so; red still wins. One that does not notify is said only then.
    #[test]
    fn an_account_to_sign_in_again_makes_it_amber_and_red_wins() {
        let amber = Look::of(
            &[
                counted("travail", "Travail", 1, 0),
                refused(counted("perso", "Perso", 0, 0), true),
            ],
            Lang::French,
        );
        assert_eq!((amber.dot, amber.status()), (Dot::Amber, "Active"));
        assert_eq!(
            amber.lines,
            ["Travail\u{202F}: 1 nouveau", "Perso\u{202F}: à reconnecter"]
        );
        let red = Look::of(
            &[
                counted("travail", "Travail", 1, 1),
                refused(counted("perso", "Perso", 0, 0), false),
            ],
            Lang::English,
        );
        assert_eq!((red.dot, red.status()), (Dot::Red, "NeedsAttention"));
        assert_eq!(
            red.lines,
            ["Travail: 1 new, 1 important", "Perso: sign in again"]
        );
        // Not "Me prévient", nothing waiting: not said at all.
        let mut quiet = counted("perso", "Perso", 4, 4);
        quiet.notifies = false;
        let none = Look::of(&[quiet], Lang::English);
        assert_eq!(
            (none.dot, none.lines.len(), none.open),
            (Dot::None, 0, None)
        );
    }

    #[test]
    fn a_name_is_said_as_written_in_the_tooltip() {
        assert_eq!(markup_escaped("R&D <bureau>"), "R&amp;D &lt;bureau&gt;");
    }
}
