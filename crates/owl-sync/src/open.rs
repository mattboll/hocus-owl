//! Opening a session for an account: its credentials from the sign-in
//! interface, then the server (copy.md section 5). A refused token gets
//! one new token, tried once; a second refusal, or a refused app password,
//! is *needs sign-in*, and nothing is tried again until the user signed in
//! again (SYNC-70).

use std::fmt;
use std::time::{Duration, Instant};

use owl_config::{Account, Provider};
use owl_imap::{Action, Class, Error, GestureSession, Kind, Owned, ReadSession, Server, Wire};
use owl_secrets::{Credentials, SignIn, SignInOutcome, Who, words};
use owl_types::Words;

/// Why an account has no session now, and what it does about it, with the
/// words people read (section 5's table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    /// What signs in is not there: GNOME's accounts, the keyring.
    Unavailable { words: Words },
    /// Refused, revoked or forgotten: no network work until the user signs
    /// in again; the copy stays readable.
    NeedsSignIn { words: Words },
    /// Only the user can mend it, in the account's settings.
    UserAction { words: Words },
    /// Try again, not before `after`, with the account's backoff;
    /// `crowded` when the server has too many connections of the account
    /// (the phone's included): one connection only, for a while.
    Retry {
        after: Duration,
        crowded: bool,
        words: Words,
    },
    /// Throttled: nothing for this account before `until` (monotonic).
    Limited { until: Instant, words: Words },
    /// No network: the copy is readable and searchable.
    Offline { words: Words },
    /// A bug of ours: the account stops, in error.
    Bug { words: Words },
}

impl Stopped {
    pub fn words(&self) -> &Words {
        match self {
            Stopped::Unavailable { words }
            | Stopped::NeedsSignIn { words }
            | Stopped::UserAction { words }
            | Stopped::Retry { words, .. }
            | Stopped::Limited { words, .. }
            | Stopped::Offline { words }
            | Stopped::Bug { words } => words,
        }
    }
}

/// A signed-in session, and when its token must be renewed: a new session
/// opened before then, so that none dies with its token. A reading session,
/// or the sender's [`GestureSession`].
pub struct Opened<T = ReadSession> {
    pub session: T,
    pub renew_at: Option<Instant>,
    /// When the token ends: Gmail closes the session then, as planned.
    pub expires_at: Option<Instant>,
}

/// Which session a sign-in opens.
enum Mode<'o> {
    Read,
    /// The gesture session, its guard's rules from what hocus-owl owns.
    Gestures(&'o Owned),
}

/// A session either way, until its caller takes the one it asked for.
enum Either {
    Read(Box<ReadSession>),
    Gestures(Box<GestureSession>),
}

impl<T> fmt::Debug for Opened<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opened")
            .field("renew_at", &self.renew_at)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// Whether the account may try to sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SignInState {
    Ready,
    /// Told once; nothing reaches the server until [`Opener::signed_in_again`].
    NeedsSignIn(Words),
}

/// How one try ended.
enum Failure {
    /// The token was refused: worth one new token.
    TokenRefused,
    Stopped(Stopped),
}

/// Opens an account's sessions.
#[derive(Debug)]
pub struct Opener<S> {
    account: Account,
    server: Server,
    sign_in: S,
    wire: Wire,
    state: SignInState,
}

impl<S: SignIn> Opener<S> {
    /// For `account`, at `server`, signing in through `sign_in`; `wire`
    /// counts what the account's sessions send.
    pub fn new(account: Account, server: Server, sign_in: S, wire: Wire) -> Opener<S> {
        Opener {
            account,
            server,
            sign_in,
            wire,
            state: SignInState::Ready,
        }
    }

    /// The account, with GNOME's id as last found: the background process
    /// writes it to the configuration when it changed (copy.md section 5).
    pub fn account(&self) -> &Account {
        &self.account
    }

    /// The user signed in again: the next [`Opener::open`] tries.
    pub fn signed_in_again(&mut self) {
        self.state = SignInState::Ready;
    }

    /// What counts the verbs the account's sessions send, its SMTP
    /// session's too (`hocus-owl status --wire`).
    pub fn wire(&self) -> &Wire {
        &self.wire
    }

    /// The account's credentials now, for its submission server (writing.md
    /// section 6), or why there are none: nothing is asked while the
    /// account waits for the user to sign in again (SYNC-70).
    pub async fn credentials(&self) -> Result<Credentials, Stopped> {
        if let SignInState::NeedsSignIn(words) = &self.state {
            return Err(Stopped::NeedsSignIn {
                words: words.clone(),
            });
        }
        self.ask().await
    }

    /// The submission server refused the account's sign-in twice, a new
    /// token the second time: the account needs the user to sign in again,
    /// as when its IMAP server refuses (S4). The account's state.
    pub fn submission_refused(&mut self, credentials: &Credentials) -> Stopped {
        let words = match credentials {
            Credentials::OAuth2 { .. } => words::google_asks_again(&self.account.address),
            Credentials::AppPassword { .. } => {
                let service = match self.account.provider {
                    Provider::Gmail => words::service(true),
                    Provider::Imap => self.server.host(),
                };
                words::app_password_refused(service, &self.account.address)
            }
        };
        tracing::info!(account = %self.account.id, "the submission server refused the sign-in");
        self.state = SignInState::NeedsSignIn(words.clone());
        Stopped::NeedsSignIn { words }
    }

    /// A new signed-in session, or why there is none. At most two sign-ins:
    /// the second only with a new token after the first was refused.
    pub async fn open(&mut self) -> Result<Opened, Stopped> {
        let opened = self.open_as(&Mode::Read).await?;
        match opened.session {
            Either::Read(session) => Ok(Opened {
                session: *session,
                renew_at: opened.renew_at,
                expires_at: opened.expires_at,
            }),
            Either::Gestures(_) => Err(Stopped::Bug {
                words: words::bug(&self.account.name, "a gesture session where none was asked"),
            }),
        }
    }

    /// A new signed-in gesture session (triage.md section 12), the guard's
    /// rules set from the server and `owned`, as [`Opener::open`] does
    /// otherwise.
    pub async fn open_gestures(
        &mut self,
        owned: &Owned,
    ) -> Result<Opened<GestureSession>, Stopped> {
        let opened = self.open_as(&Mode::Gestures(owned)).await?;
        match opened.session {
            Either::Gestures(session) => Ok(Opened {
                session: *session,
                renew_at: opened.renew_at,
                expires_at: opened.expires_at,
            }),
            Either::Read(_) => Err(Stopped::Bug {
                words: words::bug(&self.account.name, "a reading session where gestures go"),
            }),
        }
    }

    async fn open_as(&mut self, mode: &Mode<'_>) -> Result<Opened<Either>, Stopped> {
        if let SignInState::NeedsSignIn(words) = &self.state {
            return Err(Stopped::NeedsSignIn {
                words: words.clone(),
            });
        }
        let result = match self.attempt(mode).await {
            Err(Failure::TokenRefused) => {
                tracing::info!(account = %self.account.id, "token refused: one new token");
                match self.attempt(mode).await {
                    Err(Failure::TokenRefused) => Err(Stopped::NeedsSignIn {
                        words: words::google_asks_again(&self.account.address),
                    }),
                    Err(Failure::Stopped(stopped)) => Err(stopped),
                    Ok(opened) => Ok(opened),
                }
            }
            Err(Failure::Stopped(stopped)) => Err(stopped),
            Ok(opened) => Ok(opened),
        };
        match &result {
            Ok(_) => tracing::info!(account = %self.account.id, "signed in"),
            Err(stopped) => {
                tracing::info!(account = %self.account.id, stopped = kind(stopped), "not signed in");
                if let Stopped::NeedsSignIn { words } = stopped {
                    self.state = SignInState::NeedsSignIn(words.clone());
                }
            }
        }
        result
    }

    /// The sign-in interface's credentials for the account, or why none.
    async fn ask(&self) -> Result<Credentials, Stopped> {
        let who = Who {
            account: &self.account.id,
            name: &self.account.name,
            address: &self.account.address,
            goa_account: self.account.goa_account.as_deref(),
        };
        match self.sign_in.credentials(&who).await {
            // The keyring keeps the password, its item named by the
            // address; the account's `user`, when set, is the name it goes
            // with (opening.md section 3.3).
            SignInOutcome::Credentials(Credentials::AppPassword { password, .. })
                if !self.account.user.trim().is_empty() =>
            {
                Ok(Credentials::AppPassword {
                    user: self.account.sign_in_user().to_owned(),
                    password,
                })
            }
            SignInOutcome::Credentials(credentials) => Ok(credentials),
            SignInOutcome::NeedsSignIn { words } => Err(Stopped::NeedsSignIn { words }),
            SignInOutcome::Unavailable { words } => Err(Stopped::Unavailable { words }),
            SignInOutcome::TryLater { words } => Err(Stopped::Retry {
                after: Duration::ZERO,
                crowded: false,
                words,
            }),
        }
    }

    async fn attempt(&mut self, mode: &Mode<'_>) -> Result<Opened<Either>, Failure> {
        let credentials = self.ask().await.map_err(Failure::Stopped)?;
        let imap = match &credentials {
            Credentials::OAuth2 { user, token, .. } => owl_imap::Credentials::XOAuth2 {
                user,
                token: token.expose(),
            },
            Credentials::AppPassword { user, password } => owl_imap::Credentials::Password {
                user,
                password: password.expose(),
            },
        };
        let connected = match mode {
            Mode::Read => owl_imap::connect(&self.server, &imap, &self.wire)
                .await
                .map(|session| Either::Read(Box::new(session))),
            Mode::Gestures(owned) => {
                owl_imap::connect_gestures(&self.server, &imap, &self.wire, owned)
                    .await
                    .map(|session| Either::Gestures(Box::new(session)))
            }
        };
        match connected {
            Ok(session) => {
                if let Credentials::OAuth2 { goa_account, .. } = &credentials
                    && self.account.goa_account.as_deref() != Some(goa_account)
                {
                    tracing::info!(account = %self.account.id, goa = goa_account, "GNOME's account found");
                    self.account.goa_account = Some(goa_account.clone());
                }
                let expires_at = match &credentials {
                    Credentials::OAuth2 { expires, .. } => Some(*expires),
                    Credentials::AppPassword { .. } => None,
                };
                Ok(Opened {
                    session,
                    renew_at: credentials.renew_at(),
                    expires_at,
                })
            }
            Err(error) => {
                tracing::warn!(account = %self.account.id, %error, "sign-in");
                Err(self.failure(&error, &credentials))
            }
        }
    }

    fn failure(&self, error: &Error, credentials: &Credentials) -> Failure {
        let address = &self.account.address;
        let name = &self.account.name;
        let host = self.server.host();
        let service = match self.account.provider {
            Provider::Gmail => words::service(true),
            Provider::Imap => host,
        };
        let stopped = match (error.class(), credentials) {
            (Class::Reauth, Credentials::OAuth2 { .. }) => return Failure::TokenRefused,
            (Class::Reauth, Credentials::AppPassword { .. }) => Stopped::NeedsSignIn {
                words: if *error.kind() == Kind::AppPasswordRequired {
                    words::app_password_required(service, address)
                } else {
                    words::app_password_refused(service, address)
                },
            },
            _ if offline(error) => Stopped::Offline {
                words: words::offline(name),
            },
            (Class::Retry { after }, _) => Stopped::Retry {
                after,
                crowded: *error.kind() == Kind::TooManyConnections,
                words: match error.kind() {
                    Kind::Certificate => words::certificate_refused(host),
                    Kind::TooManyConnections => words::too_many_connections(service, address),
                    _ => words::trying_again(host, name),
                },
            },
            (Class::UserAction(Action::TurnImapOn), _) => Stopped::UserAction {
                words: words::imap_off(address),
            },
            (Class::Limited { at_least }, _) => {
                let until = chrono::Local::now()
                    + chrono::Duration::from_std(at_least).unwrap_or(chrono::Duration::MAX);
                Stopped::Limited {
                    until: Instant::now() + at_least,
                    words: words::limited(service, address, &until.format("%H:%M").to_string()),
                }
            }
            // Nothing a sign-in names can be gone; the backoff spaces it.
            (Class::Moot, _) => Stopped::Retry {
                after: Duration::ZERO,
                crowded: false,
                words: words::trying_again(host, name),
            },
            (Class::Bug, _) => Stopped::Bug {
                words: words::bug(name, &error.to_string()),
            },
        };
        Failure::Stopped(stopped)
    }
}

/// No network: the server cannot be reached, or the link died before it
/// greeted us.
fn offline(error: &Error) -> bool {
    match error.kind() {
        Kind::Offline(_) => true,
        Kind::DeadLink | Kind::Closed => matches!(error.during(), "connect" | "greeting"),
        _ => false,
    }
}

/// The outcome's name, for logs, which never hold its words.
fn kind(stopped: &Stopped) -> &'static str {
    match stopped {
        Stopped::Unavailable { .. } => "unavailable",
        Stopped::NeedsSignIn { .. } => "needs sign-in",
        Stopped::UserAction { .. } => "user action",
        Stopped::Retry { .. } => "retry",
        Stopped::Limited { .. } => "limited",
        Stopped::Offline { .. } => "offline",
        Stopped::Bug { .. } => "bug",
    }
}
