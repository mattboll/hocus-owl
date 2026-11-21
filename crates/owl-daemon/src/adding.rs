//! Adding an account (copy.md sections 6 and 11): signed in, surveyed,
//! then written, the configuration and the keyring by this process alone;
//! nothing copied before the user's go (`start_copy`). Until the window's
//! "Ajouter un compte" (Sprint 5), `hocus-owl dev add-account` asks.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use owl_config::{Account, Config, SignInMethod};
use owl_imap::{Server, Wire};
use owl_link::{AddAccountAnswer, AppPassword, CopyFacts, Problem, QuotaFacts, StartCopyAnswer};
use owl_secrets::{Credentials, GoaLookup, GoaSignIn, Keyring, Secret, SignIn, SignInOutcome, Who};
use owl_sync::survey::{self, DAILY_BUDGET};
use owl_sync::{Opener, Stopped};
use owl_types::{AccountId, same_identity};

use crate::daemon::{Daemon, read, stopping};
use crate::writer::Stopped as WriterStopped;

/// Gmail's IMAP server, when GOA says nothing of it.
const GMAIL: (&str, u16) = ("imap.gmail.com", 993);

mod code {
    pub const BAD_ACCOUNT: &str = "bad_account";
    pub const GOA_ACCOUNT_MISSING: &str = "goa_account_missing";
    pub const NOT_SIGNED_IN: &str = "not_signed_in";
    pub const SURVEY_FAILED: &str = "survey_failed";
    pub const KEYRING: &str = "keyring";
    pub const CONFIG: &str = "config";
    pub const STORE: &str = "store_error";
}

/// Where the network is, read once at start.
#[derive(Debug, Clone, Default)]
pub struct Network {
    /// `DBUS_SESSION_BUS_ADDRESS`: GNOME's accounts and the keyring.
    pub session_bus: Option<String>,
    /// `OWL_TEST_IMAP`: every account's server, in plaintext on this
    /// machine (the tests' proxy). Never a real server.
    pub test_imap: Option<SocketAddr>,
}

impl Network {
    fn server(&self) -> Result<Server, Problem> {
        match self.test_imap {
            Some(addr) => Server::loopback(addr).map_err(|e| {
                Problem::new(code::BAD_ACCOUNT, format!("OWL_TEST_IMAP is refused: {e}."))
            }),
            None => Ok(Server::tls(GMAIL.0, GMAIL.1)),
        }
    }
}

/// The account being added.
pub struct NewAccount {
    pub name: String,
    pub address: String,
    pub sign_in: SignInMethod,
    pub presence: owl_config::Presence,
    pub app_password: Option<AppPassword>,
}

/// An app password the user just gave, not yet in the keyring: the survey
/// signs in with it, and it is kept only once the account is added.
struct Given(Secret);

impl SignIn for Given {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        SignInOutcome::Credentials(Credentials::AppPassword {
            user: who.address.to_owned(),
            password: self.0.clone(),
        })
    }
}

impl Daemon {
    /// Signs in, surveys, then writes the account: nothing is written when
    /// signing in or the survey fails. Its copy waits for `start_copy`.
    pub async fn add_account(
        self: &Arc<Self>,
        new: NewAccount,
    ) -> Result<AddAccountAnswer, Problem> {
        let _one_at_a_time = self.adding.lock().await;
        let name = new.name.trim().to_owned();
        let address = new.address.trim().to_owned();
        if name.is_empty() || name.contains(['\n', '\r']) {
            return Err(bad("An account needs a name, on one line."));
        }
        if !address.contains('@') || address.contains(char::is_whitespace) {
            return Err(bad(format!("\"{address}\" is not an address.")));
        }
        let password = match (new.sign_in, new.app_password) {
            (SignInMethod::AppPassword, Some(password)) if !password.expose().is_empty() => {
                Some(Secret::new(password.expose()))
            }
            (SignInMethod::AppPassword, _) => {
                return Err(bad(
                    "Signing in with an app password needs the app password.",
                ));
            }
            (SignInMethod::Goa, None) => None,
            (SignInMethod::Goa, Some(_)) => {
                return Err(bad(
                    "GNOME's online accounts sign in by themselves: no app password is taken.",
                ));
            }
        };
        let config = read(&self.config).clone();
        let id = self.id_for(&config, &name, &address).await?;
        let mut account = Account::new(id.clone(), &name, &address);
        account.sign_in = new.sign_in;
        account.presence = new.presence;

        let server = self.network.server()?;
        let survey = match password {
            Some(password) => {
                let opener = Opener::new(
                    account.clone(),
                    server,
                    Given(password.clone()),
                    Wire::default(),
                );
                let (survey, _) = surveyed(opener).await?;
                self.keep_password(&account, &password).await?;
                survey
            }
            None => {
                let goa = GoaSignIn::session(self.network.session_bus.clone());
                let who = Who {
                    account: &account.id,
                    name: &account.name,
                    address: &account.address,
                    goa_account: None,
                };
                match goa.find(&who).await {
                    GoaLookup::Found(goa_id) => account.goa_account = Some(goa_id),
                    GoaLookup::Missing => {
                        tracing::info!(account = %id, "no account of GNOME's for the address");
                        return Err(Problem::new(
                            code::GOA_ACCOUNT_MISSING,
                            goa_missing(&address),
                        ));
                    }
                    GoaLookup::Unanswered(outcome) => {
                        let words = outcome.words().map(|w| w.to_string()).unwrap_or_default();
                        return Err(Problem::new(code::NOT_SIGNED_IN, words));
                    }
                }
                let opener = Opener::new(account.clone(), server, goa, Wire::default());
                let (survey, found) = surveyed(opener).await?;
                account = found;
                survey
            }
        };

        let mut config = config;
        match config.accounts.iter_mut().find(|a| a.id == id) {
            // Again: its other settings, the agents' rights among them, kept.
            Some(old) => {
                old.name = account.name.clone();
                old.address = account.address.clone();
                old.sign_in = account.sign_in;
                old.presence = account.presence;
                old.goa_account = account.goa_account.clone();
            }
            None => config.accounts.push(account.clone()),
        }
        self.save(config.clone()).await?;
        self.take(config).await;

        let store = self.paths.store_dir(&id);
        let dir = store.clone();
        let free_disk = tokio::task::spawn_blocking(move || free_space(&dir))
            .await
            .ok()
            .flatten();
        let facts = CopyFacts {
            gmail: survey.gmail,
            messages: survey.messages,
            bytes: survey.bytes,
            recent_messages: survey.recent_messages,
            recent_bytes: survey.recent_bytes,
            junk_messages: survey.junk_messages,
            free_disk,
            budget: DAILY_BUDGET,
            recent_seconds: survey::estimate(survey.recent_bytes, DAILY_BUDGET).as_secs(),
            all_seconds: survey::estimate(survey.bytes, DAILY_BUDGET).as_secs(),
            quota: survey.quota.map(|q| QuotaFacts {
                used: q.used,
                limit: q.limit,
            }),
            warnings: survey
                .warnings
                .iter()
                .map(|w| w.name().to_owned())
                .collect(),
        };
        let (writer, _) = self.writer(&id)?;
        let json = serde_json::to_string(&facts).unwrap_or_default();
        let started = match writer.survey(json).await {
            Ok(Ok(started)) => started,
            Ok(Err(e)) => {
                return Err(Problem::new(
                    code::STORE,
                    format!("{name}'s store did not take the survey: {e}."),
                ));
            }
            Err(WriterStopped) => return Err(stopping(&name)),
        };
        tracing::info!(account = %id, started, "account added");
        Ok(AddAccountAnswer {
            account: id,
            store,
            facts,
            started,
        })
    }

    /// The user's go: the copy leaves "not started" for its first phase,
    /// kept in the store across restarts (copy.md section 6). The copy
    /// itself comes later in Sprint 3, and starts from there.
    pub async fn start_copy(&self, id: &AccountId) -> Result<StartCopyAnswer, Problem> {
        let (writer, allowed) = self.writer(id)?;
        let name = allowed.name;
        let words = match writer.start_copy().await {
            Ok(Ok(true)) => {
                tracing::info!(account = %id, "copy started");
                format!(
                    "{name}'s copy is started. This build of the background process copies \
                     nothing yet: the copy itself comes later in Sprint 3."
                )
            }
            Ok(Ok(false)) => format!("{name}'s copy had started already."),
            Ok(Err(e)) => {
                return Err(Problem::new(
                    code::STORE,
                    format!("{name}'s copy could not be started: {e}."),
                ));
            }
            Err(WriterStopped) => return Err(stopping(&name)),
        };
        Ok(StartCopyAnswer { words })
    }

    /// The id of the account with `address`, kept; else a new one from the
    /// name, free in the configuration and on disk.
    async fn id_for(
        &self,
        config: &Config,
        name: &str,
        address: &str,
    ) -> Result<AccountId, Problem> {
        if let Some(old) = config
            .accounts
            .iter()
            .find(|a| same_identity(&a.address, address))
        {
            return Ok(old.id.clone());
        }
        let ids: Vec<AccountId> = config.accounts.iter().map(|a| a.id.clone()).collect();
        let paths = self.paths.clone();
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || {
            AccountId::from_name(&name, |id| {
                ids.contains(id) || paths.store_dir(id).symlink_metadata().is_ok()
            })
        })
        .await
        .map_err(|e| {
            Problem::new(
                code::CONFIG,
                format!("Choosing the account's id failed: {e}."),
            )
        })
    }

    async fn keep_password(&self, account: &Account, password: &Secret) -> Result<(), Problem> {
        let keyring = match &self.network.session_bus {
            Some(_) => Keyring::session(),
            None => {
                return Err(Problem::new(
                    code::KEYRING,
                    "No keyring is reachable here (no session bus): the app password cannot be \
                     kept.",
                ));
            }
        };
        keyring
            .store_app_password(&account.id, password)
            .await
            .map_err(|e| Problem::new(code::KEYRING, format!("{e}.")))
    }

    /// Writes the configuration, off the event loop.
    async fn save(self: &Arc<Self>, config: Config) -> Result<(), Problem> {
        let daemon = Arc::clone(self);
        let saved = tokio::task::spawn_blocking(move || {
            let mut file = daemon.file.lock().unwrap_or_else(|e| e.into_inner());
            file.save(config)
        })
        .await;
        match saved {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                tracing::error!(error = %e, "writing the configuration");
                Err(Problem::new(
                    code::CONFIG,
                    format!("The account could not be added: {e}."),
                ))
            }
            Err(e) => Err(Problem::new(
                code::CONFIG,
                format!("The account could not be added: {e}."),
            )),
        }
    }
}

/// Signs in once and surveys; the account as signing in found it (GNOME's
/// id). Never a retry: the user is there to read why.
async fn surveyed<S: SignIn>(mut opener: Opener<S>) -> Result<(survey::Survey, Account), Problem> {
    let opened = opener.open().await.map_err(|stopped: Stopped| {
        Problem::new(code::NOT_SIGNED_IN, stopped.words().to_string())
    })?;
    let mut session = opened.session;
    let now = chrono::Utc::now().timestamp();
    let survey = match survey::survey(&mut session, now).await {
        Ok(survey) => survey,
        Err(error) => {
            tracing::warn!(account = %opener.account().id, %error, "survey");
            return Err(Problem::new(
                code::SURVEY_FAILED,
                format!(
                    "Looking at {} before copying failed: {error}. Nothing was added.",
                    opener.account().name
                ),
            ));
        }
    };
    if let Err(error) = session.logout().await {
        tracing::debug!(%error, "logging out after the survey");
    }
    Ok((survey, opener.account().clone()))
}

/// What to do when GNOME's accounts have no account for the address.
fn goa_missing(address: &str) -> String {
    format!(
        "{address} is not in GNOME's online accounts. Add it there first: GNOME's Settings, \
         Online Accounts, Google. Outside GNOME, open them with \
         `XDG_CURRENT_DESKTOP=GNOME gnome-control-center online-accounts`. Then add the account \
         here again, or sign in with an app password instead."
    )
}

fn bad(words: impl Into<String>) -> Problem {
    Problem::new(code::BAD_ACCOUNT, words)
}

/// Bytes free for this user on the disk holding `dir`.
fn free_space(dir: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(dir).ok()?;
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}
