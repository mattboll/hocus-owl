//! The tidying tools (triage.md, section 10): nine gestures an agent asks
//! for as the user makes them, each one record of the account's journal,
//! with its undo. The background process checks everything (the "do"
//! right, set apart, the labels, the limits) and refuses in words; this
//! side reads the agent's arguments, records, and follows the record for
//! up to five seconds so the answer says what the server did. No tool
//! sends, deletes or trashes: `trash` is a kind an agent's record cannot
//! hold.

use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use owl_link::{GestureEvent, RecordState};
use owl_types::{AccountId, ConversationId, Gesture, GestureKind};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;

use crate::{Answer, Mail, json, refuse};

/// How long a gesture's answer waits for the server.
const WAIT_FOR_SERVER: Duration = Duration::from_secs(5);
/// A test's variable (milliseconds): [`WAIT_FOR_SERVER`] shortened, so
/// that a test of the "waiting" answer does not wait the spec's 5 s.
const TEST_WAIT_FOR_SERVER: &str = "OWL_TEST_WAIT_FOR_SERVER_MS";

fn wait_for_server() -> Duration {
    std::env::var(TEST_WAIT_FOR_SERVER)
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok())
        .map_or(WAIT_FOR_SERVER, Duration::from_millis)
}

/// When `later` names a day only, the mail comes back at this time.
const MORNING: NaiveTime = NaiveTime::from_hms_opt(9, 0, 0).expect("9:00 is a time");

/// What every tidying tool's description ends with.
macro_rules! as_the_user {
    () => {
        " One gesture, as the user's own: the window and the phone follow, and the user can \
         undo it. Answered once recorded, after up to 5 seconds for the server: its journal \
         number, its state (waiting, done, refused…), the conversations and the messages it \
         changes."
    };
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TidyArgs {
    /// The account's id, from list_accounts.
    pub account: String,
    /// The conversations' ids, from search, read_conversation or changes
    /// (such as "t1832"): 1 to 200.
    #[schemars(length(min = 1, max = 200))]
    pub conversations: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LaterArgs {
    /// The account's id, from list_accounts.
    pub account: String,
    /// The conversations' ids, from search, read_conversation or changes
    /// (such as "t1832"): 1 to 200.
    #[schemars(length(min = 1, max = 200))]
    pub conversations: Vec<String>,
    /// When they come back, in the user's time: a date ("2026-12-03", at
    /// 9:00), or a date and time ("2026-12-03 14:30").
    pub until: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LabelArgs {
    /// The account's id, from list_accounts: a Gmail account.
    pub account: String,
    /// The conversations' ids, from search, read_conversation or changes
    /// (such as "t1832"): 1 to 200.
    #[schemars(length(min = 1, max = 200))]
    pub conversations: Vec<String>,
    /// The label's name, as Gmail shows it; "/" for a nested one
    /// ("Clients/Devis").
    pub label: String,
}

/// A gesture's answer.
#[derive(Debug, Serialize)]
struct Tidied {
    journal: i64,
    state: RecordState,
    conversations: u64,
    messages: u64,
    /// A refusal, in the server's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    words: Option<String>,
}

#[tool_router(router = tidy_router, vis = "pub(crate)")]
impl Mail {
    #[tool(
        description = concat!("Marks conversations read, as the user would.", as_the_user!()),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn mark_read(&self, Parameters(a): Parameters<TidyArgs>) -> Answer {
        let gesture = on(GestureKind::MarkRead, &a.conversations)?;
        self.tidy("mark_read", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Marks conversations unread, as the user would: Hocus Owl keeps them at the top of \
             the inbox until they are opened.",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn mark_unread(&self, Parameters(a): Parameters<TidyArgs>) -> Answer {
        let gesture = on(GestureKind::MarkUnread, &a.conversations)?;
        self.tidy("mark_unread", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Reads and archives conversations (the user's \"Ranger\", \"Archive\" in \
             English): read, and out of the inbox.",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn archive(&self, Parameters(a): Parameters<TidyArgs>) -> Answer {
        let gesture = on(GestureKind::Archive, &a.conversations)?;
        self.tidy("archive", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Puts conversations back in the inbox, ending a \"later\".",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn move_to_inbox(&self, Parameters(a): Parameters<TidyArgs>) -> Answer {
        let gesture = on(GestureKind::MoveToInbox, &a.conversations)?;
        self.tidy("move_to_inbox", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Takes conversations out of the inbox until a date, or a date and time; they come \
             back unread, at the top, when Hocus Owl runs then.",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn later(&self, Parameters(a): Parameters<LaterArgs>) -> Answer {
        let until = until(&a.until)?;
        let gesture = on(GestureKind::Later, &a.conversations)?.until(until);
        self.tidy("later", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Puts a Gmail label on conversations. System labels (\\Inbox, \\Trash…), Gmail's \
             own folders and Hocus Owl's own labels are refused: other tools do those.",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn add_label(&self, Parameters(a): Parameters<LabelArgs>) -> Answer {
        let gesture = on(GestureKind::AddLabel, &a.conversations)?.with_label(&a.label);
        self.tidy("add_label", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Takes a Gmail label off conversations. System labels (\\Inbox, \\Trash…), Gmail's \
             own folders and Hocus Owl's own labels are refused: other tools do those.",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn remove_label(&self, Parameters(a): Parameters<LabelArgs>) -> Answer {
        let gesture = on(GestureKind::RemoveLabel, &a.conversations)?.with_label(&a.label);
        self.tidy("remove_label", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Marks conversations important: the red dot in Hocus Owl, a label of Hocus Owl's \
             own on the server.",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn mark_important(&self, Parameters(a): Parameters<TidyArgs>) -> Answer {
        let gesture = on(GestureKind::MarkImportant, &a.conversations)?;
        self.tidy("mark_important", &a.account, gesture).await
    }

    #[tool(
        description = concat!(
            "Takes Hocus Owl's important mark off conversations: no red dot, unless a mail \
             was written to the user directly.",
            as_the_user!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn unmark_important(&self, Parameters(a): Parameters<TidyArgs>) -> Answer {
        let gesture = on(GestureKind::UnmarkImportant, &a.conversations)?;
        self.tidy("unmark_important", &a.account, gesture).await
    }
}

impl Mail {
    /// Records `gesture` in `account`, then follows its record until the
    /// server settles it or [`WAIT_FOR_SERVER`] ends: the answer says the
    /// state reached.
    async fn tidy(&self, tool: &'static str, account: &str, gesture: Gesture) -> Answer {
        let started = Instant::now();
        let account = AccountId::try_from(account.to_owned()).map_err(|e| refuse(e.to_string()))?;
        let connection = self.connection().await?;
        // Listening, then following the account, before recording: every
        // event of the record comes after both. An account that cannot be
        // followed is refused by the gesture itself, in its words.
        let mut events = connection.gestures.resubscribe();
        let following = connection.follow_account(&account).await.is_ok();
        let recorded = match connection.client.gesture(account.clone(), gesture).await {
            Ok(recorded) => recorded,
            Err(e) => {
                tracing::info!(tool, ok = false, ms = elapsed(started), "answered");
                return Err(self.failed(&connection, e).await);
            }
        };
        let mut tidied = Tidied {
            journal: recorded.journal,
            state: recorded.state.unwrap_or(RecordState::Waiting),
            conversations: recorded.conversations,
            messages: recorded.messages,
            words: None,
        };
        if following && !settled(tidied.state) {
            let deadline = tokio::time::Instant::now() + wait_for_server();
            loop {
                let event = match tokio::time::timeout_at(deadline, events.recv()).await {
                    Err(_) | Ok(Err(RecvError::Closed)) => break,
                    Ok(Err(RecvError::Lagged(_))) => continue,
                    Ok(Ok(event)) => event,
                };
                if is_of(&event, &account, tidied.journal) {
                    tidied.state = event.state;
                    tidied.words = event.words;
                    if settled(tidied.state) {
                        break;
                    }
                }
            }
        }
        tracing::info!(tool, ok = true, state = ?tidied.state, ms = elapsed(started), "answered");
        json(&tidied)
    }
}

fn elapsed(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

fn is_of(event: &GestureEvent, account: &AccountId, journal: i64) -> bool {
    &event.account == account && event.record == journal
}

/// A state the record stays in.
fn settled(state: RecordState) -> bool {
    matches!(
        state,
        RecordState::Done | RecordState::Refused | RecordState::Cancelled | RecordState::Undone
    )
}

/// `kind` on the conversations the agent named.
fn on(kind: GestureKind, conversations: &[String]) -> Result<Gesture, CallToolResult> {
    let ids = conversations
        .iter()
        .map(|text| {
            ConversationId::parse(text.trim()).ok_or_else(|| {
                refuse(format!(
                    "\"{text}\" is not a conversation's id: give the ids search, \
                     read_conversation or changes return, such as \"t1832\"."
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Gesture::on(kind, ids))
}

/// `until` as seconds since the epoch: a date at 9:00, or a date and time,
/// in the user's time zone (the background process's, on this computer).
/// Whether it is past is the background process's to say.
fn until(text: &str) -> Result<i64, CallToolResult> {
    let text = text.trim();
    let bad = || {
        refuse(
            "until is not a date: give a date (\"2026-12-03\", back at 9:00) or a date and time \
             (\"2026-12-03 14:30\"), in the user's time.",
        )
    };
    let local = match NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        Ok(day) => day.and_time(MORNING),
        Err(_) => [
            "%Y-%m-%d %H:%M",
            "%Y-%m-%dT%H:%M",
            "%Y-%m-%d %H:%M:%S",
            "%Y-%m-%dT%H:%M:%S",
        ]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
        .ok_or_else(bad)?,
    };
    // A time a clock change skips is no time; one it repeats is its first.
    Local
        .from_local_datetime(&local)
        .earliest()
        .map(|at| at.timestamp())
        .ok_or_else(|| {
            refuse("until falls in a clock change, a time that does not exist: give another.")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn until_reads_a_date_at_nine_or_a_date_and_time() {
        // The tests run with TZ=UTC: 2026-12-03, 9:00 and 14:30.
        const NINE: i64 = 1_796_288_400;
        const HALF_PAST_TWO: i64 = 1_796_308_200;
        assert_eq!(until("2026-12-03").ok(), Some(NINE));
        assert_eq!(until(" 2026-12-03 14:30 ").ok(), Some(HALF_PAST_TWO));
        assert_eq!(until("2026-12-03T14:30:00").ok(), Some(HALF_PAST_TWO));
        for bad in ["demain", "03/12/2026", "2026-13-01", ""] {
            assert!(until(bad).is_err(), "{bad}");
        }
    }
}
