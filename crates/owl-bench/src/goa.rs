//! A fake GNOME Online Accounts (copy.md, section 13; spike 12): the
//! interfaces hocus-owl reads, served on a bench's private bus only, with
//! accounts the test makes: dotted identities, Mail on or off, attention
//! needed, tokens that expire. Its tokens are the ones the proxy's Gmail
//! layer takes ([`crate::Gmail::tokens`]).
//!
//! It runs on a thread and a runtime of its own, so that it answers while
//! the test blocks, whatever runtime the test has, if any.

use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use zbus::{DBusError, fdo::ObjectManager, interface};

use crate::{PrivateBus, connect};

/// GOA's name on the bus.
pub const GOA_NAME: &str = "org.gnome.OnlineAccounts";
/// Its object manager's path; accounts are below, in `Accounts/`.
pub const GOA_PATH: &str = "/org/gnome/OnlineAccounts";

/// The access tokens Google gave, as Gmail checks them: who they are for,
/// until when, and whether they were revoked. Cloned, it is the same set.
#[derive(Debug, Clone, Default)]
pub struct Tokens {
    issued: Arc<Mutex<Vec<Token>>>,
}

#[derive(Debug)]
struct Token {
    value: String,
    identity: String,
    expires: Instant,
    revoked: bool,
}

/// Tokens are unique in the test's process, whatever set issued them.
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

impl Tokens {
    /// A new token for `identity`, good for `lifetime`.
    pub fn issue(&self, identity: &str, lifetime: Duration) -> String {
        self.issue_until(identity, Instant::now() + lifetime)
    }

    fn issue_until(&self, identity: &str, expires: Instant) -> String {
        let n = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let value = format!("ya29.owl-bench-{:x}-{n}", std::process::id());
        self.lock().push(Token {
            value: value.clone(),
            identity: identity.to_owned(),
            expires,
            revoked: false,
        });
        value
    }

    /// Whether Gmail takes `token` from `user` now: issued for that
    /// address (dots aside, on gmail.com), not expired, not revoked.
    pub fn accepts(&self, user: &str, token: &str) -> bool {
        let now = Instant::now();
        self.lock().iter().any(|t| {
            t.value == token && same_identity(&t.identity, user) && !t.revoked && now < t.expires
        })
    }

    /// Every token issued so far, for a test to look for in logs.
    pub fn issued(&self) -> Vec<String> {
        self.lock().iter().map(|t| t.value.clone()).collect()
    }

    /// Every token of `identity` refused from now on, as when the user
    /// revoked hocus-owl's access or changed their password.
    pub fn revoke(&self, identity: &str) {
        for token in self.lock().iter_mut() {
            if same_identity(&token.identity, identity) {
                token.revoked = true;
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Token>> {
        self.issued.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Gmail ignores dots in a gmail.com address's local part, and case; GOA
/// keeps the identity as the user typed it (spike 12).
fn same_identity(a: &str, b: &str) -> bool {
    fn plain(address: &str) -> String {
        let lower = address.to_lowercase();
        match lower.rsplit_once('@') {
            Some((local, "gmail.com" | "googlemail.com")) => {
                format!("{}@gmail.com", local.replace('.', ""))
            }
            _ => lower,
        }
    }
    plain(a) == plain(b)
}

/// A Google account in the fake GOA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoaAccount {
    /// GOA's id, which names its object: `account_1763000000_0`.
    pub id: String,
    /// The address as the user typed it at Google's sign-in, dots and all.
    pub identity: String,
    pub mail_disabled: bool,
    pub attention_needed: bool,
    /// How long each new access token lasts.
    pub token_lifetime: Duration,
}

impl GoaAccount {
    /// A Google account with Mail on, whose tokens last an hour.
    pub fn google(id: &str, identity: &str) -> GoaAccount {
        GoaAccount {
            id: id.to_owned(),
            identity: identity.to_owned(),
            mail_disabled: false,
            attention_needed: false,
            token_lifetime: Duration::from_secs(3600),
        }
    }

    pub fn path(&self) -> String {
        account_path(&self.id)
    }
}

fn account_path(id: &str) -> String {
    format!("{GOA_PATH}/Accounts/{id}")
}

/// The fake GOA, serving on a private bus until dropped.
#[derive(Debug)]
pub struct FakeGoa<'b> {
    shared: Arc<Shared>,
    /// Closed when dropped, which ends the service.
    commands: Option<mpsc::UnboundedSender<Command>>,
    thread: Option<JoinHandle<()>>,
    _bus: PhantomData<&'b ()>,
}

#[derive(Debug)]
struct Shared {
    accounts: Mutex<Vec<Held>>,
    tokens: Tokens,
}

/// An account and the token GOA holds for it, until it expires.
#[derive(Debug)]
struct Held {
    account: GoaAccount,
    current: Option<(String, Instant)>,
}

#[derive(Debug)]
enum Command {
    /// An account's flags changed: `PropertiesChanged`.
    Changed(String),
    /// The user added an account in GNOME's Settings.
    Add(String),
    Remove(String),
}

impl Shared {
    fn with<R>(&self, id: &str, f: impl FnOnce(&mut Held) -> R) -> Option<R> {
        let mut accounts = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        accounts.iter_mut().find(|h| h.account.id == id).map(f)
    }

    fn account(&self, id: &str) -> GoaAccount {
        self.with(id, |h| h.account.clone())
            .unwrap_or_else(|| GoaAccount {
                id: id.to_owned(),
                identity: String::new(),
                mail_disabled: true,
                attention_needed: true,
                token_lifetime: Duration::ZERO,
            })
    }

    /// GOA's token for `id`: the one it holds while it lasts, else a new one.
    fn token(&self, id: &str) -> Result<(String, i32), GoaError> {
        let now = Instant::now();
        self.with(id, |held| {
            if held.account.attention_needed {
                return Err(GoaError::NotAuthorized(
                    "Google needs the user to sign in again".to_owned(),
                ));
            }
            let (token, expires) = match &held.current {
                Some((token, expires)) if *expires > now => (token.clone(), *expires),
                _ => {
                    let expires = now + held.account.token_lifetime;
                    let token = self.tokens.issue_until(&held.account.identity, expires);
                    held.current = Some((token.clone(), expires));
                    (token, expires)
                }
            };
            let left = expires.saturating_duration_since(now).as_secs();
            Ok((token, i32::try_from(left).unwrap_or(i32::MAX)))
        })
        .unwrap_or_else(|| Err(GoaError::Failed(format!("no account {id}"))))
    }
}

/// GOA's errors, by their D-Bus names.
#[derive(Debug, DBusError)]
#[zbus(prefix = "org.gnome.OnlineAccounts.Error")]
enum GoaError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotAuthorized(String),
    Failed(String),
}

impl<'b> FakeGoa<'b> {
    /// Serves `accounts` on `bus`, a bench's private bus: [`connect`]
    /// refuses any other. Returns once it owns GOA's name.
    pub fn start(bus: &'b PrivateBus<'_>, accounts: impl IntoIterator<Item = GoaAccount>) -> Self {
        let shared = Arc::new(Shared {
            accounts: Mutex::new(
                accounts
                    .into_iter()
                    .map(|account| Held {
                        account,
                        current: None,
                    })
                    .collect(),
            ),
            tokens: Tokens::default(),
        });
        let (commands, receiver) = mpsc::unbounded_channel();
        let (ready, started) = std::sync::mpsc::channel();
        let address = bus.address().to_owned();
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("fake-goa".into())
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a runtime for the fake GOA");
                    runtime.block_on(serve(&address, shared, receiver, ready));
                })
                .expect("cannot start the fake GOA's thread")
        };
        match started.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => panic!("the fake GOA did not start: {why}"),
            Err(_) => panic!("the fake GOA ended before serving"),
        }
        FakeGoa {
            shared,
            commands: Some(commands),
            thread: Some(thread),
            _bus: PhantomData,
        }
    }

    /// The tokens it gives, for the proxy's Gmail layer.
    pub fn tokens(&self) -> &Tokens {
        &self.shared.tokens
    }

    pub fn set_mail_disabled(&self, id: &str, disabled: bool) {
        self.change(id, |a| a.mail_disabled = disabled);
    }

    pub fn set_attention_needed(&self, id: &str, needed: bool) {
        self.change(id, |a| a.attention_needed = needed);
    }

    /// Gmail refuses the account's tokens from now on; GOA still gives the
    /// one it holds until it expires, as it cannot know.
    pub fn revoke(&self, id: &str) {
        let identity = self.shared.account(id).identity;
        self.shared.tokens.revoke(&identity);
    }

    /// The user signed in again in GNOME's Settings: no attention needed,
    /// and a new token at the next ask.
    pub fn sign_in_again(&self, id: &str) {
        self.shared.with(id, |held| held.current = None);
        self.change(id, |a| a.attention_needed = false);
    }

    /// The user added `account` in GNOME's Settings: served from now on,
    /// its interfaces announced.
    pub fn add(&self, account: GoaAccount) {
        let id = account.id.clone();
        self.shared
            .accounts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Held {
                account,
                current: None,
            });
        self.send(Command::Add(id));
    }

    /// The user removed the account.
    pub fn remove(&self, id: &str) {
        self.send(Command::Remove(id.to_owned()));
    }

    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }

    fn change(&self, id: &str, f: impl FnOnce(&mut GoaAccount)) {
        self.shared
            .with(id, |held| f(&mut held.account))
            .unwrap_or_else(|| panic!("the fake GOA has no account {id}"));
        self.send(Command::Changed(id.to_owned()));
    }
}

impl Drop for FakeGoa<'_> {
    fn drop(&mut self) {
        // The channel closed, its loop ends, and the connection with it.
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn serve(
    address: &str,
    shared: Arc<Shared>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) {
    let connection = match connect(address).await {
        Ok(connection) => connection,
        Err(refused) => {
            let _ = ready.send(Err(refused.to_string()));
            return;
        }
    };
    let server = connection.object_server();
    let ids: Vec<String> = shared
        .accounts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|h| h.account.id.clone())
        .collect();
    let served = async {
        // The manager first: the accounts are then its objects from the
        // start.
        server.at(GOA_PATH, ObjectManager).await?;
        for id in ids {
            let path = account_path(&id);
            let object = |id: &str| Object {
                shared: Arc::clone(&shared),
                id: id.to_owned(),
            };
            server.at(path.as_str(), Account(object(&id))).await?;
            server.at(path.as_str(), OAuth2Based(object(&id))).await?;
            server.at(path.as_str(), Mail(object(&id))).await?;
        }
        connection.request_name(GOA_NAME).await
    }
    .await;
    if let Err(e) = served {
        let _ = ready.send(Err(e.to_string()));
        return;
    }
    let _ = ready.send(Ok(()));
    while let Some(command) = commands.recv().await {
        match command {
            Command::Changed(id) => {
                let Ok(account) = server.interface::<_, Account>(account_path(&id)).await else {
                    continue;
                };
                let emitter = account.signal_emitter();
                let account = account.get().await;
                let _ = account.attention_needed_changed(emitter).await;
                let _ = account.mail_disabled_changed(emitter).await;
            }
            Command::Add(id) => {
                let path = account_path(&id);
                let object = |id: &str| Object {
                    shared: Arc::clone(&shared),
                    id: id.to_owned(),
                };
                let _ = server.at(path.as_str(), Account(object(&id))).await;
                let _ = server.at(path.as_str(), OAuth2Based(object(&id))).await;
                let _ = server.at(path.as_str(), Mail(object(&id))).await;
            }
            Command::Remove(id) => {
                let path = account_path(&id);
                let _ = server.remove::<Mail, _>(path.as_str()).await;
                let _ = server.remove::<OAuth2Based, _>(path.as_str()).await;
                let _ = server.remove::<Account, _>(path.as_str()).await;
                let _ = shared
                    .accounts
                    .lock()
                    .map(|mut accounts| accounts.retain(|h| h.account.id != id));
            }
        }
    }
}

/// What each of an account's interfaces reads.
#[derive(Debug)]
struct Object {
    shared: Arc<Shared>,
    id: String,
}

impl Object {
    fn account(&self) -> GoaAccount {
        self.shared.account(&self.id)
    }
}

#[derive(Debug)]
struct Account(Object);

#[interface(name = "org.gnome.OnlineAccounts.Account")]
impl Account {
    #[zbus(property)]
    fn id(&self) -> String {
        self.0.id.clone()
    }

    #[zbus(property)]
    fn provider_type(&self) -> String {
        "google".to_owned()
    }

    #[zbus(property)]
    fn provider_name(&self) -> String {
        "Google".to_owned()
    }

    #[zbus(property)]
    fn identity(&self) -> String {
        self.0.account().identity
    }

    #[zbus(property)]
    fn presentation_identity(&self) -> String {
        self.0.account().identity
    }

    #[zbus(property)]
    fn attention_needed(&self) -> bool {
        self.0.account().attention_needed
    }

    #[zbus(property)]
    fn mail_disabled(&self) -> bool {
        self.0.account().mail_disabled
    }

    /// The seconds the credentials still last.
    #[zbus(out_args("expires_in"))]
    fn ensure_credentials(&self) -> Result<i32, GoaError> {
        self.0.shared.token(&self.0.id).map(|(_, left)| left)
    }
}

#[derive(Debug)]
struct OAuth2Based(Object);

#[interface(name = "org.gnome.OnlineAccounts.OAuth2Based")]
impl OAuth2Based {
    #[zbus(out_args("access_token", "expires_in"))]
    fn get_access_token(&self) -> Result<(String, i32), GoaError> {
        self.0.shared.token(&self.0.id)
    }
}

#[derive(Debug)]
struct Mail(Object);

#[interface(name = "org.gnome.OnlineAccounts.Mail")]
impl Mail {
    #[zbus(property)]
    fn email_address(&self) -> String {
        self.0.account().identity
    }

    #[zbus(property)]
    fn imap_supported(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn imap_host(&self) -> String {
        "imap.gmail.com".to_owned()
    }

    #[zbus(property)]
    fn imap_user_name(&self) -> String {
        self.0.account().identity
    }

    #[zbus(property)]
    fn imap_use_ssl(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities_compare_as_gmail_does() {
        assert!(same_identity(
            "_Ada.Lovelace@gmail.com",
            "_adalovelace@gmail.com"
        ));
        assert!(same_identity(
            "_ada.lovelace@googlemail.com",
            "_adalovelace@gmail.com"
        ));
        assert!(!same_identity(
            "ada.lovelace@example.com",
            "adalovelace@example.com"
        ));
        assert!(same_identity("Ada@Example.com", "ada@example.com"));
    }

    #[test]
    fn a_token_lasts_its_lifetime_and_no_more() {
        let tokens = Tokens::default();
        let token = tokens.issue("_ada.lovelace@gmail.com", Duration::from_secs(60));
        assert!(tokens.accepts("_adalovelace@gmail.com", &token));
        assert!(!tokens.accepts("_bruno@gmail.com", &token));
        assert!(!tokens.accepts("_adalovelace@gmail.com", "ya29.other"));
        let gone = tokens.issue("ada@example.com", Duration::ZERO);
        assert!(!tokens.accepts("ada@example.com", &gone));
        tokens.revoke("_adalovelace@gmail.com");
        assert!(!tokens.accepts("_adalovelace@gmail.com", &token));
    }
}
