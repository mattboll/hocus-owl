//! The survey before the first copy (copy.md section 6, S1): what the copy
//! will take, read without changing anything, so the user decides before a
//! byte of mail is fetched. LIST, `STATUS` of each synced mailbox,
//! `GETQUOTAROOT INBOX`, and `UID FETCH 1:* (RFC822.SIZE INTERNALDATE)`,
//! about 50 bytes a message.

use std::time::Duration;

use owl_imap::{Item, Mailbox, ReadSession, Role};

/// What the copy fetches each rolling 24 hours, by default
/// (`daily-budget-mb = 2000`, copy.md section 6).
pub const DAILY_BUDGET: u64 = 2_000_000_000;
/// "The last 30 days", copied whole first.
pub const RECENT_DAYS: i64 = 30;
/// The download rate the estimates assume while the budget allows: a
/// guess, for an order of magnitude ("under an hour", "about 9 days").
pub const ASSUMED_RATE: u64 = 1_000_000;
/// The sizes Gmail cuts a folder to when its IMAP settings limit them
/// (SYNC-30): an `\All` of exactly one of these is suspect.
pub const FOLDER_LIMITS: [u32; 4] = [1_000, 2_000, 5_000, 10_000];

/// What the survey found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Survey {
    /// The server is Gmail (`X-GM-EXT-1`).
    pub gmail: bool,
    /// Messages copied whole, and their bytes on the server.
    pub messages: u64,
    pub bytes: u64,
    /// Of those, the last [`RECENT_DAYS`] days', by INTERNALDATE.
    pub recent_messages: u64,
    pub recent_bytes: u64,
    /// Junk's, copied by their headers only.
    pub junk_messages: u64,
    /// The account's storage on the server, in bytes, where it says.
    pub quota: Option<Quota>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub used: u64,
    pub limit: u64,
}

/// What may keep the copy from being complete (copy.md section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// Gmail shows no `\All`: All Mail is hidden from IMAP in its settings.
    AllMailHidden,
    /// `\All` holds exactly a folder size limit's count.
    FolderLimit,
}

impl Warning {
    /// Its name on the link (copy.md section 10).
    pub fn name(self) -> &'static str {
        match self {
            Warning::AllMailHidden => "all_mail_hidden",
            Warning::FolderLimit => "folder_limit",
        }
    }
}

/// Surveys the account behind `session`, read-only. `now` is the wall
/// clock's Unix time: the last 30 days are mail's dates, which people read.
pub async fn survey(session: &mut ReadSession, now: i64) -> owl_imap::Result<Survey> {
    let gmail = session.is_gmail();
    let mailboxes = session.list().await?;
    let mut warnings = Vec::new();
    let all = mailboxes.iter().find(|m| m.role == Some(Role::All));
    let (whole, junk): (Vec<&Mailbox>, Vec<&Mailbox>) = if gmail && all.is_some() {
        // Every message but Trash's and Junk's is in All Mail, once.
        let picked = |role| {
            mailboxes
                .iter()
                .filter(move |m| m.selectable && m.role == Some(role))
        };
        (
            picked(Role::All).chain(picked(Role::Trash)).collect(),
            picked(Role::Junk).collect(),
        )
    } else {
        if gmail {
            warnings.push(Warning::AllMailHidden);
        }
        mailboxes
            .iter()
            .filter(|m| m.selectable)
            .partition(|m| m.role != Some(Role::Junk))
    };
    let since = now - RECENT_DAYS * 24 * 60 * 60;
    let mut survey = Survey {
        gmail,
        messages: 0,
        bytes: 0,
        recent_messages: 0,
        recent_bytes: 0,
        junk_messages: 0,
        quota: None,
        warnings,
    };
    for mailbox in whole {
        let status = session.status(&mailbox.wire).await?;
        let count = status.messages.unwrap_or(0);
        if gmail
            && mailbox.role == Some(Role::All)
            && FOLDER_LIMITS.contains(&count)
            && !survey.warnings.contains(&Warning::FolderLimit)
        {
            survey.warnings.push(Warning::FolderLimit);
        }
        if count == 0 {
            continue;
        }
        session.examine(&mailbox.wire).await?;
        let fetched = session
            .uid_fetch("1:*", &[Item::Size, Item::InternalDate], None)
            .await?;
        for message in fetched {
            let size = u64::from(message.size.unwrap_or(0));
            survey.messages += 1;
            survey.bytes += size;
            if message.internal_date.is_some_and(|d| d.unix >= since) {
                survey.recent_messages += 1;
                survey.recent_bytes += size;
            }
        }
        session.unselect().await?;
    }
    for mailbox in junk {
        let status = session.status(&mailbox.wire).await?;
        survey.junk_messages += u64::from(status.messages.unwrap_or(0));
    }
    survey.quota = session.quota("INBOX").await?.map(|q| Quota {
        used: q.used_kib.saturating_mul(1024),
        limit: q.limit_kib.saturating_mul(1024),
    });
    Ok(survey)
}

/// About how long copying `bytes` takes under `budget` bytes a rolling 24
/// hours: each full budget waits a day, the rest at [`ASSUMED_RATE`].
pub fn estimate(bytes: u64, budget: u64) -> Duration {
    let budget = budget.max(1);
    let full_days = bytes.saturating_sub(1) / budget;
    let rest = bytes - full_days * budget;
    Duration::from_secs(full_days * 24 * 60 * 60 + rest.div_ceil(ASSUMED_RATE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_sets_the_days_and_the_rate_the_rest() {
        const DAY: u64 = 24 * 60 * 60;
        assert_eq!(estimate(0, DAILY_BUDGET), Duration::ZERO);
        assert_eq!(
            estimate(500_000_000, DAILY_BUDGET),
            Duration::from_secs(500)
        );
        assert_eq!(
            estimate(DAILY_BUDGET, DAILY_BUDGET),
            Duration::from_secs(2_000)
        );
        assert_eq!(
            estimate(21_000_000_000, DAILY_BUDGET),
            Duration::from_secs(10 * DAY + 1_000)
        );
    }
}
