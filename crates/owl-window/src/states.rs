//! An account's state as the window says it (window-reading.md, section
//! 10): one of the section's rows, read from the background process's
//! state and `reason`, and everything the window shows of it in the
//! catalogue's words: the header's pill, the room's line and right side,
//! the banner with its actions, the copy panel's note.

use owl_link::{Phase, SyncState, SyncStatus};
use owl_types::{Reason, SendTrouble};
use owl_words::when::{self, Moment};
use owl_words::{Lang, sign_in, state, status};

use crate::clock::Clock;
use crate::ui::banner::Tone;
use crate::ui::pill::Dot;

/// How long a refused certificate waits before the next try (copy.md,
/// section 5).
const CERTIFICATE_RETRY: i64 = 30 * 60;

/// An account's state: one row of section 10's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountState {
    UpToDate,
    /// Up to date, but Gmail hides All Mail from IMAP.
    Incomplete,
    /// Up to date, the server's storage over 90 %.
    QuotaHigh,
    /// Up to date, but its submission server takes nothing: no TLS, no
    /// sign-in by password, or its certificate refused (opening.md section
    /// 3.2). What waits in the outbox waits.
    CannotSend(SendTrouble),
    WaitingToStart,
    Connecting,
    Copying {
        percent: u64,
    },
    Paused,
    /// Our 24 hours' budget is spent.
    Budget {
        resumes: Option<Moment>,
    },
    /// The server paused the account's downloads.
    ServerLimit {
        until: Option<Moment>,
    },
    Offline {
        since: Option<Moment>,
    },
    SignIn(SignIn),
    /// GNOME's accounts are not there to sign in with.
    Unavailable,
    ImapOff,
    /// Too many connections: one only, for a while.
    Connections,
    /// The server's certificate refused: tried again in 30 minutes.
    Certificate {
        retry: Option<Moment>,
    },
    DiskFull,
    /// Stopped on a bug of ours.
    Stopped,
}

/// Why an account must sign in again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    GoaAttention,
    GoaMissing,
    GoaMailOff,
    PasswordRefused,
    AppPasswordRequired,
    /// No reason given: the app password is missing.
    Other,
}

/// What a banner offers (section 10's actions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// "Avant de copier": the add sheet's last step.
    SeeBeforeCopying,
    /// The reconnecting sheet.
    SignInAgain,
    /// GNOME's Settings, on the online accounts.
    OpenOnlineAccounts,
    /// The add sheet: signing in through a mail server instead.
    MailServer,
    /// Google's app-password page.
    CreateAppPassword,
    /// The reconnecting sheet, for the new app password.
    PasteNew,
    OpenGmailSettings(GmailPage),
    /// Google's storage page: what fills the account's.
    SeeStorage,
    /// The copy's folder, in the file manager.
    ShowCopy,
    /// The background process's report, on the clipboard.
    CopyReport,
    /// "Modifier les serveurs": the account's settings, at its servers.
    EditServers,
}

/// Which of Gmail's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GmailPage {
    /// "Transfert et POP/IMAP".
    Imap,
    /// "Libellés": All Mail shown in IMAP.
    Labels,
}

impl Action {
    pub fn words(self, lang: Lang) -> &'static str {
        let text = match self {
            Action::SeeBeforeCopying => state::action::SEE_BEFORE_COPYING,
            Action::SignInAgain => state::action::SIGN_IN_AGAIN,
            Action::OpenOnlineAccounts => state::action::OPEN_ONLINE_ACCOUNTS,
            Action::MailServer => state::action::MAIL_SERVER,
            Action::CreateAppPassword => state::action::CREATE_APP_PASSWORD,
            Action::PasteNew => state::action::PASTE_NEW,
            Action::OpenGmailSettings(_) => state::action::OPEN_GMAIL_SETTINGS,
            Action::SeeStorage => state::action::SEE_STORAGE,
            Action::ShowCopy => state::action::SHOW_COPY,
            Action::CopyReport => state::action::COPY_REPORT,
            Action::EditServers => state::action::EDIT_SERVERS,
        };
        text.get(lang)
    }
}

/// The account a state is said of.
#[derive(Debug, Clone, Copy)]
pub struct Said<'a> {
    pub lang: Lang,
    pub name: &'a str,
    pub address: &'a str,
    /// A Gmail account: "Gmail", else "le serveur".
    pub gmail: bool,
    /// Its IMAP server's host, for an IMAP account.
    pub host: Option<&'a str>,
    /// Its submission server, `host:port`, for a plain account.
    pub smtp: Option<&'a str>,
    /// It signs in through GNOME's accounts, not with a password.
    pub goa: bool,
}

impl Said<'_> {
    fn service(&self) -> &'static str {
        if self.gmail {
            sign_in::service::GMAIL.get(self.lang)
        } else {
            sign_in::service::SERVER.get(self.lang)
        }
    }

    fn host(&self) -> &str {
        match self.host {
            Some(host) => host.split(':').next().unwrap_or(host),
            None => "imap.gmail.com",
        }
    }

    /// The submission server's host, or "le serveur".
    fn smtp_host(&self) -> &str {
        match self.smtp.filter(|s| !s.is_empty()) {
            Some(smtp) => smtp.rsplit_once(':').map_or(smtp, |(h, _)| h),
            None => sign_in::service::SERVER.get(self.lang),
        }
    }

    fn at(&self, moment: Option<Moment>) -> String {
        moment.map_or_else(|| "…".to_owned(), |m| when::time(self.lang, m))
    }
}

/// A banner: its tone, the case, its actions (the first primary).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub tone: Tone,
    pub title: String,
    pub actions: Vec<(Action, bool)>,
}

/// A room's right side, before what it counts (section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The state needs the user.
    Warning,
    /// The copy's ring, at this percent.
    Ring(u64),
    /// Paused, waiting, our budget.
    Pause,
    Offline,
    /// Connecting.
    Spinner,
    /// Nothing of the state: the room counts.
    Counts,
}

/// How the room's line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineTone {
    Plain,
    /// The copy runs: the account's colour.
    Going,
    /// The state needs the user.
    Warning,
}

impl AccountState {
    /// The state the background process says, the times read on `clock`.
    pub fn of(sync: &SyncStatus, clock: &Clock) -> AccountState {
        let at = |rfc: Option<&String>| rfc.and_then(|r| clock.parse(r));
        match (sync.state, sync.reason) {
            (_, Some(Reason::ImapOff)) => AccountState::ImapOff,
            (_, Some(Reason::Connections)) => AccountState::Connections,
            (_, Some(Reason::Certificate)) => AccountState::Certificate {
                retry: sync.since.as_deref().and_then(|since| {
                    let at = chrono::DateTime::parse_from_rfc3339(since).ok()?;
                    Some(clock.local(at.timestamp() + CERTIFICATE_RETRY))
                }),
            },
            (SyncState::Limited, Some(Reason::ServerLimit)) => AccountState::ServerLimit {
                until: at(sync.budget.resumes_at.as_ref()),
            },
            (SyncState::Limited, _) => AccountState::Budget {
                resumes: at(sync.budget.resumes_at.as_ref()),
            },
            (SyncState::UpToDate, _) => {
                if let Some(trouble) = sync.warnings.iter().find_map(|w| SendTrouble::parse(w)) {
                    AccountState::CannotSend(trouble)
                } else if sync.warnings.iter().any(|w| w == "all_mail_hidden") {
                    AccountState::Incomplete
                } else if sync.warnings.iter().any(|w| w == "quota") {
                    AccountState::QuotaHigh
                } else {
                    AccountState::UpToDate
                }
            }
            (SyncState::WaitingToStart, _) => AccountState::WaitingToStart,
            (SyncState::Connecting, _) => AccountState::Connecting,
            (SyncState::Copying, _) => AccountState::Copying {
                percent: copied_percent(sync),
            },
            (SyncState::Paused, _) => AccountState::Paused,
            (SyncState::Offline, _) => AccountState::Offline {
                since: at(sync.since.as_ref()),
            },
            (SyncState::NeedsSignIn, reason) => AccountState::SignIn(match reason {
                Some(Reason::GoaAttention) => SignIn::GoaAttention,
                Some(Reason::GoaMissing) => SignIn::GoaMissing,
                Some(Reason::GoaMailOff) => SignIn::GoaMailOff,
                Some(Reason::PasswordRefused) => SignIn::PasswordRefused,
                Some(Reason::AppPasswordRequired) => SignIn::AppPasswordRequired,
                _ => SignIn::Other,
            }),
            (SyncState::Unavailable, _) => AccountState::Unavailable,
            (SyncState::DiskFull, _) => AccountState::DiskFull,
            (SyncState::Error, _) => AccountState::Stopped,
        }
    }

    /// The header's pill: its dot and its short words.
    pub fn pill(self, s: &Said<'_>) -> (Dot, String) {
        let lang = s.lang;
        let words = |text: owl_words::Text| text.get(lang).to_owned();
        match self {
            AccountState::UpToDate | AccountState::QuotaHigh => {
                (Dot::Good, words(state::UP_TO_DATE))
            }
            AccountState::Incomplete => (Dot::Bad, words(state::INCOMPLETE)),
            AccountState::CannotSend(_) => (Dot::Bad, words(state::CANNOT_SEND)),
            AccountState::WaitingToStart => (Dot::Waiting, words(state::WAITING_TO_START)),
            AccountState::Connecting => (Dot::Busy, words(state::CONNECTING)),
            AccountState::Copying { percent } => (Dot::Busy, state::copying(lang, percent)),
            AccountState::Paused => (Dot::Waiting, words(state::PAUSED)),
            AccountState::Budget { resumes } => (Dot::Waiting, state::limited(lang, s.at(resumes))),
            AccountState::ServerLimit { until } => {
                let at = s.at(until);
                let words = if s.gmail {
                    state::gmail_limit(lang, at)
                } else {
                    state::server_limit(lang, at)
                };
                (Dot::Bad, words)
            }
            AccountState::Offline { .. } => (Dot::Off, words(state::OFFLINE)),
            AccountState::SignIn(_) => (Dot::Bad, words(state::NEEDS_SIGN_IN)),
            AccountState::Unavailable => (Dot::Bad, words(state::UNAVAILABLE)),
            AccountState::ImapOff => (Dot::Bad, words(state::IMAP_OFF)),
            AccountState::Connections => (Dot::Busy, words(state::CONNECTIONS)),
            AccountState::Certificate { retry } => (Dot::Busy, state::retry_at(lang, s.at(retry))),
            AccountState::DiskFull => (Dot::Bad, words(state::DISK_FULL)),
            AccountState::Stopped => (Dot::Bad, words(state::ERROR)),
        }
    }

    /// Whether the state needs the user: a warning's banner and mark.
    pub fn needs_user(self) -> bool {
        matches!(
            self,
            AccountState::Incomplete
                | AccountState::CannotSend(_)
                | AccountState::ServerLimit { .. }
                | AccountState::SignIn(_)
                | AccountState::Unavailable
                | AccountState::ImapOff
                | AccountState::DiskFull
                | AccountState::Stopped
        )
    }

    /// The room's line: the pill's words, as a line says them; none when
    /// the account is up to date (the room says its address, or when it
    /// was caught up).
    pub fn line(self, s: &Said<'_>) -> Option<(String, LineTone)> {
        let tone = match self {
            AccountState::UpToDate | AccountState::QuotaHigh => return None,
            _ if self.needs_user() => LineTone::Warning,
            AccountState::Connecting | AccountState::Copying { .. } => LineTone::Going,
            _ => LineTone::Plain,
        };
        Some((lowercase_first(&self.pill(s).1), tone))
    }

    /// The room's right side, the first that applies (section 4).
    pub fn side(self) -> Side {
        match self {
            _ if self.needs_user() => Side::Warning,
            AccountState::Copying { percent } => Side::Ring(percent),
            AccountState::Paused | AccountState::WaitingToStart | AccountState::Budget { .. } => {
                Side::Pause
            }
            AccountState::Offline { .. } => Side::Offline,
            AccountState::Connecting => Side::Spinner,
            _ => Side::Counts,
        }
    }

    /// The banner of the account shown, when there is something to do or
    /// know: the case, and what to do about it.
    pub fn banner(self, s: &Said<'_>) -> Option<Banner> {
        let lang = s.lang;
        let (address, name) = (s.address, s.name);
        let tone = if self.needs_user() {
            Tone::Warning
        } else if matches!(self, AccountState::Offline { .. }) {
            Tone::Offline
        } else {
            Tone::Info
        };
        // An action, and whether it is the one asked (primary); Gmail's
        // pages only for a Gmail account.
        let one = |action: Action| Some((action, true));
        let other = |action: Action| Some((action, false));
        let gmail_only = |action: Action| s.gmail.then_some((action, true));
        let (title, actions): (String, Vec<Option<(Action, bool)>>) = match self {
            AccountState::UpToDate
            | AccountState::Connecting
            | AccountState::Copying { .. }
            | AccountState::Paused
            | AccountState::Budget { .. } => return None,
            AccountState::Incomplete => (
                sentence(status::maybe_hidden(lang, name)),
                vec![gmail_only(Action::OpenGmailSettings(GmailPage::Labels))],
            ),
            AccountState::QuotaHigh => {
                let title = if s.gmail {
                    state::banner::quota_gmail(lang, name)
                } else {
                    state::banner::quota_server(lang, name)
                };
                (title, vec![gmail_only(Action::SeeStorage)])
            }
            AccountState::CannotSend(trouble) => {
                let host = s.smtp_host();
                let title = match trouble {
                    SendTrouble::NoTls => {
                        state::banner::smtp_no_tls(lang, state::banner::SmtpNoTls { name, host })
                    }
                    SendTrouble::NoPlain => state::banner::smtp_no_plain(
                        lang,
                        state::banner::SmtpNoPlain { name, host },
                    ),
                    SendTrouble::Certificate => state::banner::smtp_certificate(
                        lang,
                        state::banner::SmtpCertificate { name, host },
                    ),
                };
                (title, vec![one(Action::EditServers)])
            }
            AccountState::WaitingToStart => (
                state::banner::waiting_to_start(lang, name),
                vec![one(Action::SeeBeforeCopying)],
            ),
            AccountState::ServerLimit { until } => {
                let args = state::banner::GmailLimit {
                    address,
                    at: s.at(until),
                };
                let title = if s.gmail {
                    state::banner::gmail_limit(lang, args)
                } else {
                    state::banner::server_limit(
                        lang,
                        state::banner::ServerLimit {
                            address: args.address,
                            at: args.at,
                        },
                    )
                };
                (title, Vec::new())
            }
            AccountState::Offline { since } => {
                (state::banner::offline(lang, s.at(since)), Vec::new())
            }
            AccountState::SignIn(why) => {
                let service = s.service();
                // Google's page first, then where the new one goes.
                let app_password = vec![
                    s.gmail.then_some((Action::CreateAppPassword, false)),
                    one(Action::PasteNew),
                ];
                match why {
                    SignIn::GoaAttention => (
                        sign_in::goa_attention(lang, address),
                        vec![one(Action::SignInAgain)],
                    ),
                    SignIn::GoaMissing => (
                        sign_in::goa_missing(lang, address),
                        vec![one(Action::OpenOnlineAccounts), other(Action::MailServer)],
                    ),
                    SignIn::GoaMailOff => (
                        sign_in::goa_mail_off(lang, address),
                        vec![one(Action::OpenOnlineAccounts)],
                    ),
                    SignIn::PasswordRefused => (
                        sign_in::password_refused(
                            lang,
                            sign_in::PasswordRefused { address, service },
                        ),
                        app_password.clone(),
                    ),
                    SignIn::AppPasswordRequired => (
                        sign_in::app_password_required(
                            lang,
                            sign_in::AppPasswordRequired { address, service },
                        ),
                        app_password.clone(),
                    ),
                    // As the account signs in: never a password for a
                    // GNOME account.
                    SignIn::Other => (
                        state::banner::sign_in(lang, name),
                        vec![one(if s.goa {
                            Action::SignInAgain
                        } else {
                            Action::PasteNew
                        })],
                    ),
                }
            }
            AccountState::Unavailable => (
                sign_in::goa_unavailable(lang, name),
                vec![one(Action::MailServer)],
            ),
            AccountState::ImapOff => (
                sign_in::imap_off(lang, address),
                vec![gmail_only(Action::OpenGmailSettings(GmailPage::Imap))],
            ),
            AccountState::Connections => (
                sign_in::connections(
                    lang,
                    sign_in::Connections {
                        address,
                        service: s.service(),
                    },
                ),
                Vec::new(),
            ),
            AccountState::Certificate { .. } => (sign_in::certificate(lang, s.host()), Vec::new()),
            AccountState::DiskFull => (
                status::DISK_FULL.get(lang).to_owned(),
                vec![other(Action::ShowCopy)],
            ),
            AccountState::Stopped => (
                state::banner::bug(lang, name),
                vec![one(Action::CopyReport)],
            ),
        };
        let actions = actions.into_iter().flatten().collect();
        Some(Banner {
            tone,
            title: sentence(title),
            actions,
        })
    }

    /// Whether the copy stands still, the state saying why ("Arrêtée :
    /// …" in the copy panel).
    pub fn stops_copy(self) -> bool {
        matches!(
            self,
            AccountState::ServerLimit { .. }
                | AccountState::Offline { .. }
                | AccountState::SignIn(_)
                | AccountState::Unavailable
                | AccountState::ImapOff
                | AccountState::Connections
                | AccountState::Certificate { .. }
                | AccountState::DiskFull
                | AccountState::Stopped
        )
    }

    /// Whether the copy panel offers Pause or Reprendre: not while the
    /// server or our budget holds the copy, nor offline.
    pub fn pausable(self) -> bool {
        !matches!(
            self,
            AccountState::Budget { .. }
                | AccountState::ServerLimit { .. }
                | AccountState::Offline { .. }
        )
    }
}

/// How far the copy is, in percent: by bytes once the bodies are being
/// copied, by headers before.
pub fn copied_percent(sync: &SyncStatus) -> u64 {
    let copy = &sync.copy;
    let [done, of] = match copy.phase {
        Phase::NotStarted | Phase::Headers => copy.headers,
        Phase::Recent | Phase::Rest | Phase::Done => copy.bytes,
    };
    (done * 100).checked_div(of).unwrap_or(0).min(100)
}

/// A title as a banner says it: the catalogue's sentence without its
/// final stop.
fn sentence(text: String) -> String {
    match text.strip_suffix('.') {
        Some(cut) => cut.to_owned(),
        None => text,
    }
}

/// A pill's words in a line ("copie 34 %"), a name kept as it is
/// ("Gmail limite…", "IMAP coupé…").
pub fn lowercase_first(words: &str) -> String {
    let first = words.split_whitespace().next().unwrap_or("");
    if ["Gmail", "IMAP"].contains(&first) {
        return words.to_owned();
    }
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => c.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use owl_link::{BudgetStatus, CopyStatus};

    use super::*;

    fn sync(state: SyncState, reason: Option<Reason>) -> SyncStatus {
        SyncStatus {
            state,
            reason,
            since: None,
            checked_at: None,
            words: String::new(),
            copy: CopyStatus {
                phase: Phase::Recent,
                headers: [100, 100],
                recent: [10, 40],
                rest: [0, 60],
                bytes: [34, 100],
                days_left: None,
                seconds_left: None,
            },
            budget: BudgetStatus {
                used: 0,
                of: 2_000_000_000,
                resumes_at: None,
            },
            warnings: Vec::new(),
        }
    }

    #[test]
    fn a_line_keeps_a_name_and_lowers_the_rest() {
        assert_eq!(lowercase_first("Copie 34\u{202F}%"), "copie 34\u{202F}%");
        assert_eq!(lowercase_first("À reconnecter"), "à reconnecter");
        assert_eq!(lowercase_first("Gmail limite"), "Gmail limite");
        assert_eq!(lowercase_first("IMAP off in Gmail"), "IMAP off in Gmail");
    }

    #[test]
    fn the_state_comes_from_the_reason_first() {
        let clock = Clock::System;
        let of = |state, reason| AccountState::of(&sync(state, reason), &clock);
        assert_eq!(
            of(SyncState::Error, Some(Reason::ImapOff)),
            AccountState::ImapOff
        );
        assert_eq!(
            of(SyncState::Connecting, Some(Reason::Connections)),
            AccountState::Connections
        );
        assert_eq!(
            of(SyncState::Limited, Some(Reason::Budget)),
            AccountState::Budget { resumes: None }
        );
        assert_eq!(
            of(SyncState::Copying, None),
            AccountState::Copying { percent: 34 }
        );
        assert_eq!(
            of(SyncState::NeedsSignIn, None),
            AccountState::SignIn(SignIn::Other)
        );
    }

    #[test]
    fn a_server_that_takes_nothing_is_said_with_what_mends_it() {
        let mut up = sync(SyncState::UpToDate, None);
        up.warnings = vec!["quota".to_owned(), "smtp_no_tls".to_owned()];
        let state = AccountState::of(&up, &Clock::System);
        assert_eq!(state, AccountState::CannotSend(SendTrouble::NoTls));
        assert!(state.needs_user());
        let said = Said {
            lang: Lang::French,
            name: "Club",
            address: "tresorier@club.example",
            gmail: false,
            host: Some("imap.club.example:993"),
            smtp: Some("smtp.club.example:587"),
            goa: false,
        };
        let banner = state.banner(&said).unwrap();
        assert_eq!(
            banner.title,
            "Club n’envoie rien\u{202F}: smtp.club.example ne propose pas de connexion chiffrée, \
             et rien ne part sans"
        );
        assert_eq!(banner.actions, [(Action::EditServers, true)]);
        assert_eq!(state.pill(&said).1, "N’envoie rien");
    }
}
