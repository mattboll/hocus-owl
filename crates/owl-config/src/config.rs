use std::fmt;

use owl_types::{AccountId, AgentsDo, AgentsRead};
use serde::{Deserialize, Serialize};

/// `config.toml`, version 1 (foundations.md, section 7). Its defaults are
/// those of `defaults.toml`, which a test holds them to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub agents: Agents,
    pub window: WindowSettings,
    pub spelling: Spelling,
    pub accounts: Vec<Account>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agents {
    /// "Les agents (MCP)": off stops every agent at once.
    #[serde(default = "yes")]
    pub on: bool,
}

impl Default for Agents {
    fn default() -> Self {
        Agents { on: true }
    }
}

fn yes() -> bool {
    true
}

/// `[window]`: what holds for the window whatever the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowSettings {
    /// "Apparence".
    #[serde(default)]
    pub appearance: Appearance,
}

/// `[spelling]`: the composer's spell-check, whatever the account
/// (gmail-misses.md section 5).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spelling {
    /// "Ajouter au dictionnaire": words right whatever the dictionaries
    /// say, one list for every account.
    #[serde(default)]
    pub words: Vec<String>,
}

impl Spelling {
    fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

/// Whether the window, and the mail it shows, is light or dark
/// (window-reading.md, section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    /// "Comme le bureau": what the desktop says, followed live; light
    /// when it says neither.
    #[default]
    Desktop,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Account {
    /// Permanent: the store's folder.
    pub id: AccountId,
    pub name: String,
    pub address: String,
    /// The name mail sent from it shows beside its address (`From`);
    /// empty, the address alone (writing.md, section 5).
    #[serde(default)]
    pub display_name: String,
    /// Plain text put under each new mail and reply, after `-- `, in the
    /// composer; empty, none (writing.md, section 2).
    #[serde(default)]
    pub signature: String,
    /// Its other addresses, Gmail's send-as aliases or a plain server's
    /// (richer-writing.md section 3.5); its own address is not among them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<SendAddress>,
    #[serde(default = "Colour::default_colour")]
    pub colour: Colour,
    #[serde(default = "Presence::default_presence")]
    pub presence: Presence,
    #[serde(default = "Provider::default_provider")]
    pub provider: Provider,
    #[serde(default = "SignInMethod::default_method")]
    pub sign_in: SignInMethod,
    /// GNOME's own id of the account, for `sign-in = "goa"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goa_account: Option<String>,
    /// Nothing until the user chooses (the window asks, Sprint 5).
    #[serde(default = "nothing")]
    pub agents_read: AgentsRead,
    #[serde(default = "read_only")]
    pub agents_do: AgentsDo,
    /// Mail with a password, a code or a key is set apart for agents.
    #[serde(default = "yes")]
    pub set_apart_secrets: bool,
    /// Mail marked "confidentiel", "NDA", "ne pas diffuser"… is set apart.
    #[serde(default = "yes")]
    pub set_apart_confidential: bool,
    /// Senders whose mail is set apart: addresses, or `@domain`.
    #[serde(default)]
    pub set_apart_senders: Vec<String>,
    /// Senders whose remote images are always shown ("toujours pour
    /// <adresse>", window-reading.md section 6): addresses.
    #[serde(default)]
    pub images_from: Vec<String>,
    /// Removed from hocus-owl, its copy kept: readable and searchable,
    /// never connected, its store never written.
    #[serde(default)]
    pub kept: bool,
    /// Megabytes the copy may fetch each rolling 24 hours (copy.md
    /// section 6; Gmail allows 2,500).
    #[serde(default = "daily_budget_mb")]
    pub daily_budget_mb: u64,
    /// `host:port` of the IMAP server, for `provider = "imap"`; Gmail's
    /// comes from its provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imap: Option<String>,
    /// `host:port` of the submission server, for `provider = "imap"`
    /// (opening.md section 3.2). Empty, the account sends nothing; Gmail's
    /// is `smtp.gmail.com:465`, whatever this says.
    #[serde(default)]
    pub smtp: String,
    /// How `smtp`'s TLS begins, as found or tried when it was kept.
    #[serde(default)]
    pub smtp_tls: SmtpTls,
    /// The name it signs in with at both its servers, with an app
    /// password; empty, its address (opening.md section 3.3).
    #[serde(default)]
    pub user: String,
    /// Where "Lire et ranger" puts mail on a plain server (triage.md,
    /// section 2); empty until found or chosen. Gmail archives by taking
    /// the inbox's label away.
    #[serde(default)]
    pub archive_folder: String,
    /// Plus tard's labels' root (`Plus tard`, `Later`), named in the
    /// account's language at first use (section 8); empty until then.
    #[serde(default)]
    pub later_label: String,
    /// The agents' mark's label (`Marqué important`), named the same way
    /// (section 9); empty until then.
    #[serde(default)]
    pub important_label: String,
}

fn daily_budget_mb() -> u64 {
    2_000
}

fn nothing() -> AgentsRead {
    AgentsRead::Nothing
}

fn read_only() -> AgentsDo {
    AgentsDo::Read
}

impl Account {
    /// A new account with every other setting at its default.
    pub fn new(id: AccountId, name: &str, address: &str) -> Account {
        Account {
            id,
            name: name.to_owned(),
            address: address.to_owned(),
            display_name: String::new(),
            signature: String::new(),
            addresses: Vec::new(),
            colour: Colour::default_colour(),
            presence: Presence::default_presence(),
            provider: Provider::default_provider(),
            sign_in: SignInMethod::default_method(),
            goa_account: None,
            agents_read: nothing(),
            agents_do: read_only(),
            set_apart_secrets: true,
            set_apart_confidential: true,
            set_apart_senders: Vec::new(),
            images_from: Vec::new(),
            kept: false,
            daily_budget_mb: daily_budget_mb(),
            imap: None,
            smtp: String::new(),
            smtp_tls: SmtpTls::ByPort,
            user: String::new(),
            archive_folder: String::new(),
            later_label: String::new(),
            important_label: String::new(),
        }
    }

    /// The copy's budget, in bytes per rolling 24 hours.
    pub fn daily_budget(&self) -> u64 {
        self.daily_budget_mb.saturating_mul(1_000_000)
    }

    /// The name it signs in with, with an app password: its `user`, else
    /// its address.
    pub fn sign_in_user(&self) -> &str {
        match self.user.trim() {
            "" => &self.address,
            user => user,
        }
    }

    /// The address mail is written from when nothing else decides: the
    /// alias marked `default`, offered, else its own.
    pub fn default_from(&self) -> SendingAs {
        self.addresses
            .iter()
            .find(|a| a.default && a.state == AddressState::Offered)
            .map(|a| self.as_alias(a))
            .unwrap_or_else(|| self.as_own())
    }

    /// What the De picker offers, its own address first (richer-writing.md
    /// section 3.2).
    pub fn offered(&self) -> Vec<SendingAs> {
        let mut list = vec![self.as_own()];
        list.extend(
            self.addresses
                .iter()
                .filter(|a| a.state == AddressState::Offered)
                .map(|a| self.as_alias(a)),
        );
        list
    }

    /// The address a draft may go from, case aside: its own, an offered
    /// alias, or one being checked by the mail he sends from it.
    pub fn sends_from(&self, address: &str) -> Option<SendingAs> {
        let address = address.trim();
        if address.eq_ignore_ascii_case(self.address.trim()) {
            return Some(self.as_own());
        }
        self.addresses
            .iter()
            .find(|a| {
                a.address.eq_ignore_ascii_case(address)
                    && matches!(a.state, AddressState::Offered | AddressState::Checking)
            })
            .map(|a| self.as_alias(a))
    }

    /// The plain-text signature of `address`: the alias's own, else the
    /// account's (richer-writing.md, choice 1).
    pub fn signature_of(&self, address: &str) -> &str {
        self.addresses
            .iter()
            .find(|a| a.address.eq_ignore_ascii_case(address.trim()))
            .map(|a| a.signature.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.signature)
    }

    fn as_own(&self) -> SendingAs {
        SendingAs {
            address: self.address.trim().to_owned(),
            name: self.display_name.trim().to_owned(),
        }
    }

    fn as_alias(&self, alias: &SendAddress) -> SendingAs {
        let name = match alias.name.trim() {
            "" => self.display_name.trim(),
            name => name,
        };
        SendingAs {
            address: alias.address.trim().to_owned(),
            name: name.to_owned(),
        }
    }

    /// Its submission server, `smtp`'s host and port: `None` when empty or
    /// not `host:port`.
    pub fn smtp_server(&self) -> Option<(&str, u16)> {
        let (host, port) = self.smtp.trim().rsplit_once(':')?;
        let port = port.parse().ok().filter(|port| *port != 0)?;
        let host_like = !host.is_empty() && !host.contains(|c: char| c.is_whitespace() || c == '/');
        host_like.then_some((host, port))
    }
}

/// One of an account's other addresses (richer-writing.md section 3.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SendAddress {
    pub address: String,
    /// Beside it in `From`; empty, the account's `display-name`.
    #[serde(default)]
    pub name: String,
    /// Its plain-text signature; empty, the account's.
    #[serde(default)]
    pub signature: String,
    /// A new message is written from it.
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub state: AddressState,
}

/// Where an address stands with the server that sends from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AddressState {
    /// In the De picker: found in Envoyés and ticked, checked, or typed
    /// for a plain server.
    #[default]
    Offered,
    /// Typed for Gmail: offered once a mail he sends from it keeps its
    /// From in Envoyés.
    Checking,
    /// Gmail replaced it with the account's address: not offered until
    /// he checks it again.
    Rewritten,
}

/// An address mail goes from, with the name beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendingAs {
    pub address: String,
    /// Empty for none.
    pub name: String,
}

/// How a submission server's TLS begins (opening.md sections 3.2 and 3.3):
/// never without it. Kept with `smtp` when it is found or tried, since a
/// port says it only by habit (an SRV record may name STARTTLS on any).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SmtpTls {
    /// Not said: an `smtp` kept before it was. STARTTLS on 587, TLS from
    /// the first byte on any other port.
    #[default]
    #[serde(rename = "")]
    ByPort,
    /// From the first byte (RFC 8314, 465).
    Implicit,
    /// After `STARTTLS` (RFC 3207, 587).
    Starttls,
}

impl SmtpTls {
    /// The submission port's habit (RFC 6409): STARTTLS on 587.
    pub const SUBMISSION_PORT: u16 = 587;

    /// What it is on `port`: itself, or the port's habit when not said.
    pub fn on(self, port: u16) -> SmtpTls {
        match self {
            SmtpTls::ByPort if port == Self::SUBMISSION_PORT => SmtpTls::Starttls,
            SmtpTls::ByPort => SmtpTls::Implicit,
            said => said,
        }
    }
}

/// How present an account is on the desktop (S3, S32).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Presence {
    Notify,
    Window,
    OnDemand,
}

impl Presence {
    fn default_presence() -> Presence {
        Presence::Notify
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    Gmail,
    Imap,
}

impl Provider {
    fn default_provider() -> Provider {
        Provider::Gmail
    }
}

/// How the account signs in (decision 0006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignInMethod {
    /// GNOME's accounts: a token asked for each connection, never stored.
    Goa,
    /// An app password, kept in the keyring.
    AppPassword,
}

impl SignInMethod {
    fn default_method() -> SignInMethod {
        SignInMethod::Goa
    }
}

/// An account's colour, `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Colour(String);

impl Colour {
    fn default_colour() -> Colour {
        Colour("#3b6ea8".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidColour(pub String);

impl fmt::Display for InvalidColour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a colour: `#` and six hex digits, as `#3b6ea8`",
            self.0
        )
    }
}

impl std::error::Error for InvalidColour {}

impl TryFrom<String> for Colour {
    type Error = InvalidColour;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        let ok =
            s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit());
        if ok {
            Ok(Colour(s.to_ascii_lowercase()))
        } else {
            Err(InvalidColour(s))
        }
    }
}

impl From<Colour> for String {
    fn from(c: Colour) -> String {
        c.0
    }
}

/// The file as read: the version checked, each account with its place in
/// the file, to name the line of a duplicate.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileIn {
    version: toml::Spanned<u32>,
    #[serde(default)]
    agents: Agents,
    #[serde(default)]
    window: WindowSettings,
    #[serde(default)]
    spelling: Spelling,
    #[serde(default)]
    account: Vec<toml::Spanned<Account>>,
}

/// The file as written, in the order people read it.
#[derive(Serialize)]
struct FileOut<'a> {
    version: u32,
    agents: &'a Agents,
    window: &'a WindowSettings,
    #[serde(skip_serializing_if = "Spelling::is_empty")]
    spelling: &'a Spelling,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    account: &'a [Account],
}

const VERSION: u32 = 1;

/// Why a text is not a configuration: what is wrong, and where.
pub(crate) struct Invalid {
    /// A byte offset in the text.
    pub at: Option<usize>,
    pub words: String,
}

impl Config {
    pub(crate) fn parse(text: &str) -> Result<Config, Invalid> {
        let file: FileIn = toml::from_str(text).map_err(|e| Invalid {
            at: e.span().map(|s| s.start),
            words: e.message().trim().to_owned(),
        })?;
        if *file.version.get_ref() != VERSION {
            return Err(Invalid {
                at: Some(file.version.span().start),
                words: format!(
                    "version {} is not one this Hocus Owl reads (it reads version {VERSION})",
                    file.version.get_ref()
                ),
            });
        }
        let mut accounts: Vec<Account> = Vec::with_capacity(file.account.len());
        for spanned in file.account {
            let span = spanned.span();
            let account = spanned.into_inner();
            if accounts.iter().any(|a| a.id == account.id) {
                return Err(Invalid {
                    at: Some(span.start),
                    words: format!("two accounts have the id `{}`", account.id),
                });
            }
            accounts.push(account);
        }
        Ok(Config {
            agents: file.agents,
            window: file.window,
            spelling: file.spelling,
            accounts,
        })
    }

    pub(crate) fn to_text(&self) -> Result<String, toml::ser::Error> {
        let out = FileOut {
            version: VERSION,
            agents: &self.agents,
            window: &self.window,
            spelling: &self.spelling,
            account: &self.accounts,
        };
        toml::to_string_pretty(&out)
    }
}
