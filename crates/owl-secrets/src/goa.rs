//! GNOME Online Accounts (decision 0006, spike 12, copy.md section 5): the
//! account found by its id, else by its address; its flags checked; a token
//! asked for each connection, held in memory only.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use oo7::zbus;
use oo7::zbus::{OwnedObjectPath, OwnedVariant, Variant};
use owl_types::same_identity;
use sha2::{Digest, Sha256};

use crate::keyring::is_absent;
use crate::sign_in::{Credentials, SignIn, SignInOutcome, Who};
use crate::{Secret, words};

const GOA: &str = "org.gnome.OnlineAccounts";
const GOA_PATH: &str = "/org/gnome/OnlineAccounts";
const ACCOUNT: &str = "org.gnome.OnlineAccounts.Account";
const OAUTH2_BASED: &str = "org.gnome.OnlineAccounts.OAuth2Based";
/// GOA's refusal: the user must sign in again in GNOME's Settings.
const NOT_AUTHORIZED: &str = "org.gnome.OnlineAccounts.Error.NotAuthorized";
/// GOA asks Google over the network: a slow answer is not a dead one.
const PATIENCE: Duration = Duration::from_secs(30);
/// A token's life when GOA says none (`expires_in` 0 or less): Google's
/// last an hour, and one taken as already over would be asked for again
/// and again.
pub const UNKNOWN_LIFETIME: Duration = Duration::from_secs(50 * 60);

/// Signing in through GNOME's accounts.
#[derive(Debug, Clone)]
pub struct GoaSignIn {
    bus: Bus,
    /// Whether a token with no lifetime was logged: once is enough.
    told_no_lifetime: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
enum Bus {
    /// No session bus: GNOME's accounts cannot be reached.
    None,
    /// The session bus, at this address, connected to for each ask: GOA
    /// may have come up, or been restarted, since the last one.
    Session(String),
    /// A test's private bus.
    Private(zbus::Connection),
}

/// GOA's managed objects: interfaces and their properties, by path.
type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

/// A Google account GOA has.
struct Found {
    path: OwnedObjectPath,
    id: String,
    identity: String,
    mail_disabled: bool,
    attention_needed: bool,
}

impl GoaSignIn {
    /// GNOME's accounts on the session bus at `address`, the value of
    /// `DBUS_SESSION_BUS_ADDRESS`; none when it is unset.
    pub fn session(address: Option<String>) -> GoaSignIn {
        GoaSignIn {
            bus: address.map_or(Bus::None, Bus::Session),
            told_no_lifetime: Arc::default(),
        }
    }

    /// GNOME's accounts on `connection`: a test's private bus.
    pub fn on(connection: zbus::Connection) -> GoaSignIn {
        GoaSignIn {
            bus: Bus::Private(connection),
            told_no_lifetime: Arc::default(),
        }
    }

    async fn connection(&self) -> Option<zbus::Connection> {
        match &self.bus {
            Bus::None => None,
            Bus::Private(connection) => Some(connection.clone()),
            Bus::Session(address) => zbus::connection::Builder::address(address.as_str())
                .method_timeout(PATIENCE)
                .build()
                .await
                .inspect_err(|error| tracing::warn!(%error, "no session bus"))
                .ok(),
        }
    }
}

/// Whether GNOME's accounts have a Google account for an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoaLookup {
    /// GNOME's id of the account.
    Found(String),
    /// GNOME's accounts answered, with no Google account for the address.
    Missing,
    /// They could not be asked: why, as signing in would say it.
    Unanswered(SignInOutcome),
}

impl GoaSignIn {
    /// The Google account GNOME's accounts have for `who`: by its id, else
    /// by the dots rule. Its flags are not looked at: signing in does.
    pub async fn find(&self, who: &Who<'_>) -> GoaLookup {
        match self.lookup(who).await {
            Ok((_, found)) => GoaLookup::Found(found.id),
            Err(None) => GoaLookup::Missing,
            Err(Some(outcome)) => GoaLookup::Unanswered(outcome),
        }
    }

    /// The bus and the account; `Err(None)` when there is none for the
    /// address.
    async fn lookup(
        &self,
        who: &Who<'_>,
    ) -> Result<(zbus::Connection, Found), Option<SignInOutcome>> {
        let Some(connection) = self.connection().await else {
            return Err(Some(SignInOutcome::Unavailable {
                words: words::goa_unavailable(who.name),
            }));
        };
        let objects = match call(&connection, GOA_PATH, OBJECT_MANAGER, "GetManagedObjects").await {
            Ok(reply) => reply.body().deserialize::<Objects>(),
            Err(e) => Err(e),
        };
        let objects = match objects {
            Ok(objects) => objects,
            Err(error) => return Err(Some(refused(who, &error))),
        };
        let mut found = google_accounts(&objects);
        let by_id = who.goa_account.and_then(|id| {
            found
                .iter()
                .position(|f| f.id == id && same_identity(&f.identity, who.address))
        });
        let at = by_id.or_else(|| {
            found
                .iter()
                .position(|f| same_identity(&f.identity, who.address))
        });
        match at {
            Some(at) => Ok((connection, found.swap_remove(at))),
            None => Err(None),
        }
    }

    /// Whether GNOME's accounts would give `who` a token now, by its flags
    /// alone (no token is asked): what a repaired account is told by
    /// (daily-use.md, section 4.4).
    pub async fn standing(&self, who: &Who<'_>) -> GoaStanding {
        match self.lookup(who).await {
            Ok((_, found)) if found.mail_disabled || found.attention_needed => {
                GoaStanding::Refusing {
                    path: found.path.to_string(),
                }
            }
            Ok((_, found)) => GoaStanding::Fine {
                path: found.path.to_string(),
            },
            Err(None) => GoaStanding::Missing,
            Err(Some(_)) => GoaStanding::Unanswered,
        }
    }
}

/// What GNOME's accounts say of an account now, by its flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoaStanding {
    /// There, mail on, no attention needed: its object's path.
    Fine { path: String },
    /// There, but mail off or attention needed.
    Refusing { path: String },
    /// No Google account for the address.
    Missing,
    /// GNOME's accounts could not be asked.
    Unanswered,
}

/// A Google account of GNOME's, as the add sheet lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleAccount {
    /// GNOME's own id of the account.
    pub id: String,
    /// The address, as the user typed it at Google's sign-in.
    pub identity: String,
    pub mail_disabled: bool,
}

impl GoaSignIn {
    /// GNOME's Google accounts; `None` when they cannot be asked (no bus,
    /// GOA not running).
    pub async fn google_accounts(&self) -> Option<Vec<GoogleAccount>> {
        let connection = self.connection().await?;
        let reply = call(&connection, GOA_PATH, OBJECT_MANAGER, "GetManagedObjects")
            .await
            .inspect_err(|e| tracing::debug!(error = %e, "GNOME's accounts not listed"))
            .ok()?;
        let objects: Objects = reply.body().deserialize().ok()?;
        Some(
            google_accounts(&objects)
                .into_iter()
                .map(|found| GoogleAccount {
                    id: found.id,
                    identity: found.identity,
                    mail_disabled: found.mail_disabled,
                })
                .collect(),
        )
    }

    /// What tells that GNOME's accounts changed: an account added or
    /// removed, its flags, GOA started or stopped. `None` without a bus.
    pub async fn changes(&self) -> Option<GoaChanges> {
        let connection = self.connection().await?;
        let accounts = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .path_namespace(GOA_PATH)
            .build()
            .ok()?;
        let owner = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .arg(0, GOA)
            .build()
            .ok()?;
        let accounts = zbus::MessageStream::for_match_rule(accounts, &connection, None)
            .await
            .inspect_err(|e| tracing::warn!(error = %e, "following GNOME's accounts"))
            .ok()?;
        let owner = zbus::MessageStream::for_match_rule(owner, &connection, None)
            .await
            .inspect_err(|e| tracing::warn!(error = %e, "following GNOME's accounts"))
            .ok()?;
        Some(GoaChanges {
            accounts,
            owner,
            _connection: connection,
        })
    }
}

/// GNOME's accounts' signals, as they come.
pub struct GoaChanges {
    accounts: zbus::MessageStream,
    owner: zbus::MessageStream,
    _connection: zbus::Connection,
}

impl std::fmt::Debug for GoaChanges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoaChanges").finish_non_exhaustive()
    }
}

/// What a change of GNOME's accounts touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touched {
    /// An account's object, by its path: its properties changed, or its
    /// interfaces were added or removed.
    Account(String),
    /// GNOME's accounts started or stopped.
    Owner,
    /// A signal under GNOME's path that names no account.
    Other,
}

impl GoaChanges {
    /// The next change; false once the bus is gone.
    pub async fn next(&mut self) -> bool {
        self.next_touched().await.is_some()
    }

    /// The next change, and what it touched; `None` once the bus is gone.
    pub async fn next_touched(&mut self) -> Option<Touched> {
        use std::task::Poll;
        use zbus::export::futures_core::Stream;
        std::future::poll_fn(|cx| {
            match std::pin::Pin::new(&mut self.owner).poll_next(cx) {
                Poll::Ready(Some(_)) => return Poll::Ready(Some(Touched::Owner)),
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => {}
            }
            match std::pin::Pin::new(&mut self.accounts).poll_next(cx) {
                Poll::Ready(Some(Ok(message))) => Poll::Ready(Some(touched(&message))),
                Poll::Ready(Some(Err(_))) => Poll::Ready(Some(Touched::Other)),
                Poll::Ready(None) => Poll::Ready(None),
                Poll::Pending => Poll::Pending,
            }
        })
        .await
    }
}

/// The account a signal under GNOME's path is about: the object it comes
/// from, or the one its object manager added or removed.
fn touched(message: &zbus::Message) -> Touched {
    let header = message.header();
    let member = header.member().map(|m| m.as_str().to_owned());
    let added_or_removed = matches!(
        member.as_deref(),
        Some("InterfacesAdded" | "InterfacesRemoved")
    );
    if added_or_removed {
        return match message
            .body()
            .deserialize::<(OwnedObjectPath, Vec<String>)>()
        {
            Ok((path, _)) => Touched::Account(path.to_string()),
            Err(_) => match message
                .body()
                .deserialize::<(OwnedObjectPath, Interfaces)>()
            {
                Ok((path, _)) => Touched::Account(path.to_string()),
                Err(_) => Touched::Other,
            },
        };
    }
    match header.path() {
        Some(path) if path.as_str() != GOA_PATH => Touched::Account(path.to_string()),
        _ => Touched::Other,
    }
}

/// `InterfacesAdded`'s second argument: interfaces and their properties.
type Interfaces = HashMap<String, HashMap<String, OwnedVariant>>;

impl SignIn for GoaSignIn {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        let account = who.account;
        let (connection, found) = match self.lookup(who).await {
            Ok(found) => found,
            Err(Some(outcome)) => return outcome,
            Err(None) => {
                tracing::info!(%account, "no account of GNOME's for the address");
                return SignInOutcome::NeedsSignIn {
                    words: words::goa_missing(who.address),
                };
            }
        };
        if found.mail_disabled {
            tracing::info!(%account, goa = found.id, "mail is off in GNOME's accounts");
            return SignInOutcome::NeedsSignIn {
                words: words::goa_mail_off(who.address),
            };
        }
        if found.attention_needed {
            tracing::info!(%account, goa = found.id, "GNOME's accounts need the user");
            return SignInOutcome::NeedsSignIn {
                words: words::google_asks_again(who.address),
            };
        }
        let asked = Instant::now();
        let token = async {
            call(
                &connection,
                found.path.as_str(),
                ACCOUNT,
                "EnsureCredentials",
            )
            .await?;
            let reply = call(
                &connection,
                found.path.as_str(),
                OAUTH2_BASED,
                "GetAccessToken",
            )
            .await?;
            reply.body().deserialize::<(String, i32)>()
        }
        .await;
        let (token, expires_in) = match token {
            Ok(token) => token,
            Err(error) => return refused(who, &error),
        };
        let lifetime = match u64::try_from(expires_in) {
            Ok(seconds) if seconds > 0 => Duration::from_secs(seconds),
            _ => {
                if !self.told_no_lifetime.swap(true, Ordering::Relaxed) {
                    tracing::info!(
                        %account,
                        goa = found.id,
                        expires_in,
                        minutes = UNKNOWN_LIFETIME.as_secs() / 60,
                        "GNOME's accounts gave a token with no lifetime: the default taken"
                    );
                }
                UNKNOWN_LIFETIME
            }
        };
        tracing::debug!(
            %account,
            goa = found.id,
            token = fingerprint(&token),
            expires_in,
            "token from GNOME's accounts"
        );
        SignInOutcome::Credentials(Credentials::oauth2(
            who.address,
            Secret::new(token),
            asked,
            lifetime,
            &found.id,
        ))
    }
}

const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";

async fn call(
    connection: &zbus::Connection,
    path: &str,
    interface: &str,
    method: &str,
) -> zbus::Result<zbus::Message> {
    connection
        .call_method(Some(GOA), path, Some(interface), method, &())
        .await
}

/// GOA's error, as an outcome: absent, the user needed, or a passing
/// failure. Its text is not logged: GOA's can name the account.
fn refused(who: &Who<'_>, error: &zbus::Error) -> SignInOutcome {
    let account = who.account;
    let name = match error {
        zbus::Error::MethodError(name, _, _) => Some(name.as_str()),
        _ => None,
    };
    if is_absent(error) {
        tracing::info!(%account, "GNOME's accounts are not running");
        SignInOutcome::Unavailable {
            words: words::goa_unavailable(who.name),
        }
    } else if name == Some(NOT_AUTHORIZED) {
        tracing::info!(%account, "GNOME's accounts refused a token: the user must sign in");
        SignInOutcome::NeedsSignIn {
            words: words::google_asks_again(who.address),
        }
    } else {
        tracing::warn!(%account, error = name.unwrap_or("not a D-Bus error"), "GNOME's accounts");
        SignInOutcome::TryLater {
            words: words::goa_silent(who.name),
        }
    }
}

fn google_accounts(objects: &Objects) -> Vec<Found> {
    let mut found: Vec<Found> = objects
        .iter()
        .filter_map(|(path, interfaces)| {
            let account = interfaces.get(ACCOUNT)?;
            let text = |name: &str| match account.get(name).map(|v| &**v) {
                Some(Variant::Str(s)) => Some(s.as_str().to_owned()),
                _ => None,
            };
            let flag =
                |name: &str| matches!(account.get(name).map(|v| &**v), Some(Variant::Bool(true)));
            (text("ProviderType")? == "google").then(|| Found {
                path: path.clone(),
                id: text("Id").unwrap_or_default(),
                identity: text("Identity").unwrap_or_default(),
                mail_disabled: flag("MailDisabled"),
                attention_needed: flag("AttentionNeeded"),
            })
        })
        .collect();
    // The same answer whatever order the bus gave them in.
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// What logs show of a token: the first 8 hex digits of its SHA-256.
fn fingerprint(token: &str) -> String {
    Sha256::digest(token.as_bytes())[..4]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
