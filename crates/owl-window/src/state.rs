//! An account's state in the header's pill (window-reading.md, section
//! 10), from the background process's state and `reason`, in the
//! catalogue's words. The banners and the rooms' lines say more of the
//! same states with the sidebar's lot.

use chrono::{DateTime, Datelike, Local, Timelike};
use owl_link::{Phase, SyncState, SyncStatus};
use owl_types::Reason;
use owl_words::when::{self, Day, Moment};
use owl_words::{Lang, state};

use crate::ui::pill::Dot;

/// A time the daemon sends (RFC 3339, UTC) as people read it here: `14:20`.
pub fn local_time(lang: Lang, rfc3339: &str) -> Option<String> {
    let at = DateTime::parse_from_rfc3339(rfc3339)
        .ok()?
        .with_timezone(&Local);
    let day = Day::new(at.year(), at.month() as u8, at.day() as u8)?;
    Some(when::time(
        lang,
        Moment {
            day,
            hour: at.hour() as u8,
            minute: at.minute() as u8,
        },
    ))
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

/// The pill of an account: its dot and its short words. `gmail` names
/// the server "Gmail" rather than "le serveur".
pub fn pill(lang: Lang, sync: &SyncStatus, gmail: bool) -> (Dot, String) {
    let at = |rfc: Option<&String>| {
        rfc.and_then(|r| local_time(lang, r))
            .unwrap_or_else(|| "…".to_owned())
    };
    match (sync.state, sync.reason) {
        (_, Some(Reason::ImapOff)) => (Dot::Bad, state::IMAP_OFF.get(lang).to_owned()),
        (_, Some(Reason::Connections)) => (Dot::Busy, state::CONNECTIONS.get(lang).to_owned()),
        (SyncState::Limited, Some(Reason::ServerLimit)) => {
            let until = at(sync.budget.resumes_at.as_ref());
            let words = if gmail {
                state::gmail_limit(lang, until)
            } else {
                state::server_limit(lang, until)
            };
            (Dot::Bad, words)
        }
        (SyncState::Limited, _) => (
            Dot::Waiting,
            state::limited(lang, at(sync.budget.resumes_at.as_ref())),
        ),
        (SyncState::UpToDate, _) if sync.warnings.iter().any(|w| w == "all_mail_hidden") => {
            (Dot::Bad, state::INCOMPLETE.get(lang).to_owned())
        }
        (SyncState::UpToDate, _) => (Dot::Good, state::UP_TO_DATE.get(lang).to_owned()),
        (SyncState::WaitingToStart, _) => {
            (Dot::Waiting, state::WAITING_TO_START.get(lang).to_owned())
        }
        (SyncState::Connecting, _) => (Dot::Busy, state::CONNECTING.get(lang).to_owned()),
        (SyncState::Copying, _) => (Dot::Busy, state::copying(lang, copied_percent(sync))),
        (SyncState::Paused, _) => (Dot::Waiting, state::PAUSED.get(lang).to_owned()),
        (SyncState::Offline, _) => (Dot::Off, state::OFFLINE.get(lang).to_owned()),
        (SyncState::NeedsSignIn, _) => (Dot::Bad, state::NEEDS_SIGN_IN.get(lang).to_owned()),
        (SyncState::Unavailable, _) => (Dot::Bad, state::UNAVAILABLE.get(lang).to_owned()),
        (SyncState::DiskFull, _) => (Dot::Bad, state::DISK_FULL.get(lang).to_owned()),
        (SyncState::Error, _) => (Dot::Bad, state::ERROR.get(lang).to_owned()),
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
    fn each_state_has_its_pill() {
        let fr = Lang::French;
        assert_eq!(
            pill(fr, &sync(SyncState::UpToDate, None), true),
            (Dot::Good, "À jour".to_owned())
        );
        assert_eq!(
            pill(fr, &sync(SyncState::Copying, None), true),
            (Dot::Busy, "Copie 34\u{202F}%".to_owned())
        );
        assert_eq!(pill(fr, &sync(SyncState::Offline, None), true).0, Dot::Off);
        assert_eq!(
            pill(
                fr,
                &sync(SyncState::NeedsSignIn, Some(Reason::ImapOff)),
                true
            )
            .1,
            "IMAP coupé dans Gmail"
        );
        let mut hidden = sync(SyncState::UpToDate, None);
        hidden.warnings.push("all_mail_hidden".to_owned());
        assert_eq!(pill(Lang::English, &hidden, true).1, "Copy incomplete");
    }
}
