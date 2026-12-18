//! Adding an account (copy.md sections 6 and 11, window-reading.md section
//! 8): signed in, surveyed, then written, the configuration and the
//! keyring by this process alone; nothing copied before the user's go
//! (`start_copy`). The window signs in first (`try_sign_in`, an attempt in
//! memory, [`crate::attempts`]) and adds from the attempt; the request's
//! older form (Sprint 3's) does both at once. Reconnecting signs an
//! account in again the same way.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use owl_config::{Account, Colour, Config, Presence, Provider, SignInMethod, SmtpTls};
use owl_imap::{ReadSession, Server, Wire};
use owl_link::StartCopyAnswer;
use owl_link::{AddAccountAnswer, AppPassword, CopyFacts, DoneAnswer, Peer, Problem, QuotaFacts};
use owl_secrets::{Credentials, GoaLookup, GoaSignIn, Keyring, Secret, SignIn, SignInOutcome, Who};
use owl_sync::survey::{self, DAILY_BUDGET};
use owl_sync::{Opener, Stopped};
use owl_types::{AccountId, Reason, same_identity};
use serde_json::Value;
use tokio::time::timeout;

use crate::code;
use crate::daemon::{Daemon, answer, no_such_account, only_the_user, read, stopping};
use crate::finding::{self, GMAIL, GMAIL_SMTP, Resolver, TRY_WITHIN};
use crate::writer::Stopped as WriterStopped;

/// Where the network is, read once at start.
#[derive(Debug, Clone, Default)]
pub struct Network {
    /// `DBUS_SESSION_BUS_ADDRESS`: GNOME's accounts and the keyring.
    pub session_bus: Option<String>,
    /// `OWL_TEST_IMAP`: every account's server, in plaintext on this
    /// machine (the tests' proxy). Never a real server.
    pub test_imap: Option<SocketAddr>,
    /// `OWL_TEST_SMTP` and `OWL_TEST_SMTP_CERT`: every account's
    /// submission server, on this machine, trusted by that certificate
    /// alone (the tests' responder). Never a real server.
    pub test_smtp: Option<TestSmtp>,
    /// DNS, to find a server from an address: the system's, or a test's
    /// answers (`OWL_TEST_DNS`).
    pub resolver: Resolver,
}

/// The tests' SMTP responder: where it listens, the certificate it is
/// trusted by.
#[derive(Debug, Clone)]
pub struct TestSmtp {
    pub addr: SocketAddr,
    pub certificate: Vec<u8>,
}

/// What trying a submission server found.
#[derive(Debug)]
pub(crate) enum Probed {
    /// It answered, TLS up: what it offers.
    Offered(owl_smtp::Offered),
    Failed(owl_smtp::Error),
    /// Nothing within its time.
    Silent,
    /// Not tried: a test without its responder never reaches a server.
    NotTried,
}

impl Network {
    /// Where `account` submits its outbox (writing.md section 6, opening.md
    /// section 3.2): Gmail's server; a plain account's `smtp`, its TLS as
    /// kept (the port's habit when not said); or the tests' responder
    /// standing in for either. None for a plain account without `smtp`,
    /// and none under `OWL_TEST_IMAP` without the tests' responder.
    pub fn submission(&self, account: &Account) -> Option<owl_smtp::Server> {
        match account.provider {
            Provider::Gmail => self.smtp_at(GMAIL_SMTP.0, GMAIL_SMTP.1, SmtpTls::Implicit),
            Provider::Imap => {
                let (host, port) = account.smtp_server()?;
                self.smtp_at(host, port, account.smtp_tls)
            }
        }
    }

    /// The submission server at `host:port`, its TLS beginning as `tls`
    /// says there; the tests' responder standing in for it. None under
    /// `OWL_TEST_IMAP` without the tests' responder: a test never reaches a
    /// real server.
    pub fn smtp_at(&self, host: &str, port: u16, tls: SmtpTls) -> Option<owl_smtp::Server> {
        let server = match tls.on(port) {
            SmtpTls::Starttls => owl_smtp::Server::starttls(host, port),
            _ => owl_smtp::Server::tls(host, port),
        };
        match (&self.test_smtp, self.test_imap) {
            (Some(test), _) => Some(server.standing_in(test.addr, test.certificate.clone())),
            (None, Some(_)) => None,
            (None, None) => Some(server),
        }
    }

    /// The submission server at `host:port` tried, its TLS as `tls` says:
    /// the greeting, TLS, `EHLO`, `QUIT` (owl-smtp's probe: nothing signed
    /// in, nothing given), within [`TRY_WITHIN`] a step.
    pub(crate) async fn probe_smtp(&self, host: &str, port: u16, tls: SmtpTls) -> Probed {
        let Some(mut server) = self.smtp_at(host, port, tls) else {
            return Probed::NotTried;
        };
        server.timeouts = owl_smtp::Timeouts {
            connect: TRY_WITHIN,
            answer: TRY_WITHIN,
            dot: TRY_WITHIN,
        };
        // Its own counts: a server tried is no account's yet.
        let wire = owl_types::Wire::default();
        match timeout(TRY_WITHIN * 3, owl_smtp::probe(&server, &wire)).await {
            Ok(Ok(offered)) => Probed::Offered(offered),
            Ok(Err(e)) => {
                tracing::info!(error = %e, "a submission server tried");
                Probed::Failed(e)
            }
            Err(_) => Probed::Silent,
        }
    }

    /// The server at `host:port`, over TLS; the tests' one, when set.
    pub fn server_at(&self, host: &str, port: u16) -> Result<Server, Problem> {
        match self.test_imap {
            Some(addr) => Server::loopback(addr).map_err(|e| {
                Problem::new(
                    code::BAD_ACCOUNT,
                    format!("the tests' IMAP server is refused: {e}."),
                )
            }),
            None => Ok(Server::tls(host, port)),
        }
    }
}

/// How an account signs in, before it is one: what `try_sign_in`, the
/// direct form of `add_account` and `reconnect` share.
pub(crate) struct Signing {
    pub address: String,
    pub sign_in: SignInMethod,
    pub goa_account: Option<String>,
    /// `host:port`; Gmail's when `None`.
    pub server: Option<String>,
    pub app_password: Option<AppPassword>,
    /// A plain server's submission server, `host:port`; found from the
    /// address when `None` or empty.
    pub smtp: Option<String>,
    /// How `smtp`'s TLS begins, as found: tried first.
    pub smtp_tls: Option<SmtpTls>,
    /// The name it signs in with; its address when `None`.
    pub user: Option<String>,
}

/// Signed in: the account as signing in found it (its provider, its
/// server, GNOME's id), its password if it has one, and the session.
pub(crate) struct SignedIn {
    pub account: Account,
    pub password: Option<Secret>,
    pub session: ReadSession,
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

/// Signs `account` in once, with the password given or as it signs in
/// (GNOME's accounts, the keyring). Never a retry: the user is there to
/// read why. A refusal's code is its reason when it has one.
pub(crate) async fn open_once(
    network: &Network,
    account: Account,
    password: Option<Secret>,
    wire: Wire,
) -> Result<SignedIn, Problem> {
    let (host, port) = server_of(&account)?;
    let server = network.server_at(&host, port)?;
    let opened = match &password {
        Some(password) => {
            let mut opener = Opener::new(account, server, Given(password.clone()), wire);
            opener
                .open()
                .await
                .map(|opened| (opened, opener.account().clone()))
        }
        None if account.sign_in == SignInMethod::AppPassword => {
            let keyring = owl_secrets::AppPasswordSignIn::new(Keyring::session());
            let mut opener = Opener::new(account, server, keyring, wire);
            opener
                .open()
                .await
                .map(|opened| (opened, opener.account().clone()))
        }
        None => {
            let goa = GoaSignIn::session(network.session_bus.clone());
            let mut opener = Opener::new(account, server, goa, wire);
            opener
                .open()
                .await
                .map(|opened| (opened, opener.account().clone()))
        }
    };
    match opened {
        Ok((opened, account)) => Ok(SignedIn {
            account,
            password,
            session: opened.session,
        }),
        Err(stopped) => Err(refused(&stopped)),
    }
}

/// A sign-in's refusal, as the link says it.
fn refused(stopped: &Stopped) -> Problem {
    let words = stopped.words();
    let code = words.reason().map_or(code::NOT_SIGNED_IN, Reason::as_str);
    Problem::new(code, words.to_string())
}

/// The account's server, by its settings.
pub(crate) fn server_of(account: &Account) -> Result<(String, u16), Problem> {
    match (account.provider, account.imap.as_deref()) {
        (Provider::Gmail, _) => Ok((GMAIL.0.to_owned(), GMAIL.1)),
        (Provider::Imap, Some(at)) => finding::parse_server(at),
        (Provider::Imap, None) => Err(bad(format!(
            "{} has no IMAP server in its settings.",
            account.name
        ))),
    }
}

impl Signing {
    /// The account it would be, before its name: checked, the servers
    /// read, a plain server's submission server tried (opening.md section
    /// 3.3), GNOME's account found. `id` is provisional until added.
    pub(crate) async fn account(
        self,
        network: &Network,
        id: AccountId,
    ) -> Result<(Account, Option<Secret>), Problem> {
        let address = self.address.trim().to_owned();
        let domain = finding::domain_of(&address)?;
        if self.sign_in == SignInMethod::AppPassword {
            // Refused in words, before a password goes anywhere.
            finding::at_microsoft_address(&network.resolver, &address).await?;
        }
        let password = match (self.sign_in, self.app_password) {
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
        let (host, port) = match self.server.as_deref() {
            Some(at) => finding::parse_server(at)?,
            None if self.sign_in == SignInMethod::Goa || finding::is_gmail_domain(&domain) => {
                (GMAIL.0.to_owned(), GMAIL.1)
            }
            None => {
                return Err(bad(format!(
                    "Which server does {address} sign in to? Hocus Owl can find it from the \
                     address."
                )));
            }
        };
        let gmail = host == GMAIL.0;
        if self.sign_in == SignInMethod::Goa && !gmail {
            return Err(bad(
                "GNOME's online accounts sign in to Google's servers only: another server takes \
                 a password.",
            ));
        }
        // Named by its address until it has a name.
        let mut account = Account::new(id, &address, &address);
        account.sign_in = self.sign_in;
        account.user = sign_in_user(self.user.as_deref(), &address);
        if gmail {
            account.provider = Provider::Gmail;
        } else {
            account.provider = Provider::Imap;
            account.imap = Some(format!("{host}:{port}"));
            let (smtp, tls) = crate::servers::submission_for(
                network,
                &account,
                self.smtp.as_deref(),
                self.smtp_tls,
            )
            .await?;
            account.smtp = smtp;
            account.smtp_tls = tls;
        }
        if self.sign_in == SignInMethod::Goa {
            account.goa_account = Some(find_goa(network, &account, self.goa_account).await?);
        }
        Ok((account, password))
    }
}

/// GNOME's id of the account for the address: the one named, if it is
/// that address's, else found by the dots rule.
async fn find_goa(
    network: &Network,
    account: &Account,
    named: Option<String>,
) -> Result<String, Problem> {
    let goa = GoaSignIn::session(network.session_bus.clone());
    let who = Who {
        account: &account.id,
        name: &account.name,
        address: &account.address,
        goa_account: named.as_deref(),
    };
    match goa.find(&who).await {
        GoaLookup::Found(goa_id) => Ok(goa_id),
        GoaLookup::Missing => {
            tracing::info!(account = %account.id, "no account of GNOME's for the address");
            Err(Problem::new(
                Reason::GoaMissing.as_str(),
                goa_missing(&account.address),
            ))
        }
        GoaLookup::Unanswered(outcome) => {
            let words = outcome.words().map(|w| w.to_string()).unwrap_or_default();
            Err(Problem::new(code::NOT_SIGNED_IN, words))
        }
    }
}

/// The survey's facts (S1), over a session just signed in, which is then
/// logged out. `dir` is where the copy would be.
pub(crate) async fn survey_facts(
    mut session: ReadSession,
    name: &str,
    dir: &Path,
) -> Result<CopyFacts, Problem> {
    let now = chrono::Utc::now().timestamp();
    let survey = match survey::survey(&mut session, now).await {
        Ok(survey) => survey,
        Err(error) => {
            tracing::warn!(%error, "survey");
            return Err(Problem::new(
                code::SURVEY_FAILED,
                format!("Looking at {name} before copying failed: {error}. Nothing was added."),
            ));
        }
    };
    if let Err(error) = session.logout().await {
        tracing::debug!(%error, "logging out after the survey");
    }
    let dir = dir.to_owned();
    let free_disk = tokio::task::spawn_blocking(move || free_space(&dir))
        .await
        .ok()
        .flatten();
    Ok(CopyFacts {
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
    })
}

/// What the user chose for a new account (window-reading.md, section 8,
/// step 2).
pub(crate) struct Chosen {
    pub name: String,
    pub colour: Option<Colour>,
    pub presence: Presence,
}

impl Daemon {
    /// `add_account`'s direct form: signs in, surveys, then writes the
    /// account; nothing is written when signing in or the survey fails.
    pub async fn add_directly(
        self: &Arc<Self>,
        signing: Signing,
        chosen: Chosen,
    ) -> Result<AddAccountAnswer, Problem> {
        let name = crate::settings::account_name(&chosen.name)?;
        let config = read(&self.config).clone();
        let id = self.id_for(&config, &name, signing.address.trim()).await?;
        let (account, password) = signing.account(&self.network, id.clone()).await?;
        let signed = open_once(&self.network, account, password, self.wire(&id)).await?;
        let dir = self.paths.store_dir(&id);
        let facts = survey_facts(signed.session, &name, &dir).await?;
        self.write_account(signed.account, signed.password, chosen, facts)
            .await
    }

    /// The account written: its app password to the keyring, its settings
    /// to the configuration, its store opened with the survey's facts.
    /// `account` is as signing in found it; its id and settings are chosen
    /// here: the old id, and every other setting, of an address already
    /// there.
    pub(crate) async fn write_account(
        self: &Arc<Self>,
        found: Account,
        password: Option<Secret>,
        chosen: Chosen,
        facts: CopyFacts,
    ) -> Result<AddAccountAnswer, Problem> {
        let name = crate::settings::account_name(&chosen.name)?;
        let not_added = |e: String| {
            Problem::new(
                code::CONFIG,
                format!("The account could not be added: {e}."),
            )
        };
        let _one_change = self.configuring.lock().await;
        let base = self.config_now().await.map_err(not_added)?;
        let mut config = base.clone();
        let id = self.id_for(&config, &name, &found.address).await?;
        let mut account = found;
        account.id = id.clone();
        account.name = name.clone();
        account.presence = chosen.presence;
        let coloured = chosen.colour.is_some();
        if let Some(colour) = chosen.colour {
            account.colour = colour;
        }
        if let Some(password) = &password {
            self.keep_password(&id, password).await?;
        }
        match config.accounts.iter_mut().find(|a| a.id == id) {
            // Again: its other settings, the agents' rights among them, kept.
            Some(old) => {
                old.name = account.name.clone();
                old.address = account.address.clone();
                old.sign_in = account.sign_in;
                old.presence = account.presence;
                old.goa_account = account.goa_account.clone();
                old.provider = account.provider;
                old.imap = account.imap.clone();
                old.smtp = account.smtp.clone();
                old.smtp_tls = account.smtp_tls;
                old.user = account.user.clone();
                old.kept = false;
                if coloured {
                    old.colour = account.colour.clone();
                }
            }
            None => config.accounts.push(account.clone()),
        }
        let config = self.write_config(base, config).await.map_err(not_added)?;
        self.take(config).await;

        let store = self.paths.store_dir(&id);
        let (writer, _) = self.writer(&id)?;
        let json = serde_json::to_string(&facts).unwrap_or_default();
        let started = match writer.survey(json).await {
            Ok(Ok(started)) => started,
            Ok(Err(e)) => {
                return Err(Problem::new(
                    code::STORE_ERROR,
                    format!("{name}'s store did not take the survey: {e}."),
                ));
            }
            Err(WriterStopped) => return Err(stopping(&name)),
        };
        // Signed in again, if its sync waited for it; the facts reported.
        self.nudge(&id);
        tracing::info!(account = %id, started, "account added");
        Ok(AddAccountAnswer {
            account: id,
            store,
            facts,
            started,
        })
    }

    /// The user's go: the copy leaves "not started" for its first phase,
    /// kept in the store across restarts (copy.md section 6), and the
    /// account's sync starts it.
    pub async fn start_copy(&self, id: &AccountId) -> Result<StartCopyAnswer, Problem> {
        let (writer, allowed) = self.writer(id)?;
        let name = allowed.name;
        let words = match writer.start_copy().await {
            Ok(Ok(true)) => {
                tracing::info!(account = %id, "copy started");
                self.nudge(id);
                format!("{name}'s copy is started. `hocus-owl status` follows it.")
            }
            Ok(Ok(false)) => format!("{name}'s copy had started already."),
            Ok(Err(e)) => {
                return Err(Problem::new(
                    code::STORE_ERROR,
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

    async fn keep_password(&self, id: &AccountId, password: &Secret) -> Result<(), Problem> {
        if self.network.session_bus.is_none() {
            return Err(Problem::new(
                code::KEYRING,
                "No keyring is reachable here (no session bus): the app password cannot be kept.",
            ));
        }
        Keyring::session()
            .store_app_password(id, password)
            .await
            .map_err(|e| Problem::new(code::KEYRING, format!("{e}.")))
    }
}

/// `reconnect`: the account signed in again now, with a new app password
/// when it has one (kept only once it worked); its sync told; a kept copy
/// connected again. GNOME's accounts are only asked, never changed.
pub(crate) async fn reconnect(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    app_password: Option<AppPassword>,
) -> Result<Value, Problem> {
    only_the_user(
        peer,
        "Agents cannot sign an account in: the user does, in Hocus Owl's window.",
    )?;
    let settings = read(&daemon.config)
        .accounts
        .iter()
        .find(|a| &a.id == id)
        .cloned()
        .ok_or_else(|| no_such_account(id.as_str()))?;
    let password = match (settings.sign_in, app_password) {
        (SignInMethod::AppPassword, Some(p)) if !p.expose().is_empty() => {
            Some(Secret::new(p.expose()))
        }
        (SignInMethod::Goa, Some(_)) => {
            return Err(bad(
                "GNOME's online accounts sign in by themselves: no app password is taken.",
            ));
        }
        _ => None,
    };
    let signed = open_once(
        &daemon.network,
        settings.clone(),
        password.clone(),
        daemon.wire(id),
    )
    .await?;
    let session = signed.session;
    if let Err(error) = session.logout().await {
        tracing::debug!(%error, "logging out after signing in again");
    }
    if let Some(password) = &password {
        daemon.keep_password(id, password).await?;
    }
    let goa_account = signed.account.goa_account.clone();
    if settings.kept || goa_account != settings.goa_account {
        daemon
            .configure_account(id, |entry| {
                entry.kept = false;
                entry.goa_account = goa_account;
                Ok(())
            })
            .await?;
    }
    daemon.nudge(id);
    tracing::info!(account = %id, "signed in again");
    answer(DoneAnswer {
        words: format!(
            "{} is reconnected: its copy goes on where it was.",
            settings.name
        ),
    })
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

/// The `user` the configuration keeps: empty for the address itself
/// ("Identifiant", the address unless he changes it).
pub(crate) fn sign_in_user(user: Option<&str>, address: &str) -> String {
    match user.map(str::trim) {
        Some(user) if !user.is_empty() && !same_identity(user, address) => user.to_owned(),
        _ => String::new(),
    }
}

/// Bytes free for this user on the disk that holds, or would hold, `dir`:
/// its nearest folder that exists, nothing created.
pub(crate) fn free_space(dir: &Path) -> Option<u64> {
    let existing = dir.ancestors().find(|d| d.exists())?;
    let stat = rustix::fs::statvfs(existing).ok()?;
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}
