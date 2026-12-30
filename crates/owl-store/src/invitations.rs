//! Calendar invitations (gmail-misses.md section 6.3): each event the
//! attachments' worker read of a calendar part, kept with its UID, and
//! what the window's card shows of it beside the event's other versions
//! in the copy: an update and the time it replaces, a card replaced or
//! cancelled since, the user's own answer.

use owl_types::invitation::{Answer, Invitation, Method, When};
use owl_types::{ConversationId, LocalId};
use rusqlite::{Connection, Transaction, params};

use crate::error::StoreError;
use crate::reader::Reader;
use crate::store::AttachmentId;

/// A card, as the window shows it above a mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationShown {
    pub message: LocalId,
    /// The calendar part it was read from: "Enregistrer le fichier .ics".
    pub part: String,
    pub invitation: Invitation,
    /// A REQUEST with a higher SEQUENCE than one already in the copy.
    pub update: bool,
    /// The version it updates, when its time differs: struck through.
    pub was: Option<When>,
    /// A later version or a cancellation in the copy.
    pub replaced: Option<Replaced>,
    /// The user's own answer: this ICS's, else a later REPLY's in the copy.
    pub answer: Option<Answer>,
    /// `answer` was the version before's.
    pub answered_before: bool,
}

/// The mail that replaced a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replaced {
    pub message: LocalId,
    pub conversation: ConversationId,
    /// The mail's date, seconds since the epoch, UTC.
    pub at: i64,
    pub cancelled: bool,
}

/// Each row of the store's `invitations` table, decoded.
struct Row {
    message: LocalId,
    part: String,
    date: i64,
    conversation: i64,
    invitation: Invitation,
}

/// Rewrites the events read of `attachment`: none for a part that is not
/// a calendar, or no longer reads as one.
pub(crate) fn set(
    tx: &Transaction<'_>,
    attachment: AttachmentId,
    message: i64,
    events: &[Invitation],
) -> Result<(), StoreError> {
    let err = || StoreError::sqlite("keeping an invitation");
    tx.execute(
        "DELETE FROM invitations WHERE attachment = ?1",
        params![attachment.0],
    )
    .map_err(err())?;
    for e in events {
        let summary = serde_json::to_string(e)
            .map_err(|e| StoreError::Corrupt {
                doing: "keeping an invitation",
                what: e.to_string(),
            })?;
        tx.execute(
            "INSERT INTO invitations (message, attachment, uid, sequence, recurrence_id, method, summary)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                message,
                attachment.0,
                e.uid,
                e.sequence,
                e.recurrence_id,
                e.method.as_str(),
                summary
            ],
        )
        .map_err(err())?;
    }
    Ok(())
}

impl Reader {
    /// The cards of `messages` (a conversation's), in their order, one
    /// per event (UID and RECURRENCE-ID) of a message; `me`, the account's
    /// addresses, lower case.
    pub fn invitations_shown(
        &self,
        messages: &[LocalId],
        me: &[String],
    ) -> Result<Vec<InvitationShown>, StoreError> {
        shown(&self.db, messages, me)
    }
}

fn rows(db: &Connection, sql: &str, values: impl rusqlite::Params) -> Result<Vec<Row>, StoreError> {
    let err = || StoreError::sqlite("reading invitations");
    let mut statement = db.prepare_cached(sql).map_err(err())?;
    let rows = statement
        .query_map(values, |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
        .map_err(err())?;
    Ok(rows
        .into_iter()
        .filter_map(|(message, part, date, conversation, json)| {
            // A row this version cannot read is no card, not an error.
            let invitation = serde_json::from_str(&json).ok()?;
            Some(Row {
                message: LocalId(message),
                part,
                date,
                conversation,
                invitation,
            })
        })
        .collect())
}

const SELECT: &str = "SELECT i.message, a.part, coalesce(m.date, m.internal_date),
        coalesce(m.thread, -m.id), i.summary
     FROM invitations i JOIN attachments a ON a.id = i.attachment
     JOIN messages m ON m.id = i.message";

fn shown(
    db: &Connection,
    messages: &[LocalId],
    me: &[String],
) -> Result<Vec<InvitationShown>, StoreError> {
    let mut out: Vec<InvitationShown> = Vec::new();
    for &message in messages {
        let mine = rows(
            db,
            &format!("{SELECT} WHERE i.message = ?1 ORDER BY i.id"),
            [message.0],
        )?;
        // One card per event: Google's invite.ics says again what the
        // inline part said; a recurring event's moved instance goes with
        // its series.
        let mut seen: Vec<String> = Vec::new();
        for row in mine {
            let e = &row.invitation;
            if seen.contains(&e.uid) {
                continue;
            }
            let Row {
                message,
                part,
                date,
                invitation,
                ..
            } = row;
            seen.push(invitation.uid.clone());
            let others = others(db, &invitation.uid, message)?;
            out.push(card(message, part, date, invitation, &others, me));
        }
    }
    Ok(out)
}

/// The event's versions in other mails of the copy.
fn others(db: &Connection, uid: &str, message: LocalId) -> Result<Vec<Row>, StoreError> {
    rows(
        db,
        &format!("{SELECT} WHERE i.uid = ?1 AND i.message <> ?2 ORDER BY i.id"),
        params![uid, message.0],
    )
}

fn card(
    message: LocalId,
    part: String,
    date: i64,
    invitation: Invitation,
    others: &[Row],
    me: &[String],
) -> InvitationShown {
    let same = |r: &&Row| r.invitation.recurrence_id == invitation.recurrence_id;
    let is_request = invitation.method == Method::Request;
    // The version just before, among the requests.
    let before = others
        .iter()
        .filter(same)
        .filter(|r| {
            r.invitation.method == Method::Request && r.invitation.sequence < invitation.sequence
        })
        .max_by_key(|r| (r.invitation.sequence, r.date));
    let update = is_request && before.is_some();
    let was = before
        .filter(|_| update)
        .and_then(|b| b.invitation.when.clone())
        .filter(|w| Some(w) != invitation.when.as_ref());
    let replaced = if is_request {
        others
            .iter()
            .filter(same)
            .filter(|r| {
                let o = &r.invitation;
                (o.method == Method::Request && o.sequence > invitation.sequence)
                    || (o.method == Method::Cancel && o.sequence >= invitation.sequence)
            })
            .max_by_key(|r| (r.invitation.sequence, r.date))
            .map(|r| Replaced {
                message: r.message,
                conversation: ConversationId::from_key(r.conversation),
                at: r.date,
                cancelled: r.invitation.method == Method::Cancel,
            })
    } else {
        None
    };
    let said = |e: &Invitation| {
        e.attendees
            .iter()
            .find(|a| me.contains(&a.address))
            .map(|a| a.answer)
            .filter(|a| *a != Answer::None)
    };
    let mut answer = said(&invitation);
    let mut answered_before = false;
    if answer.is_none() && is_request {
        // A later REPLY of the user's, then the version before's answer.
        answer = others
            .iter()
            .filter(|r| r.invitation.method == Method::Reply && r.date >= date)
            .max_by_key(|r| r.date)
            .and_then(|r| said(&r.invitation));
        if answer.is_none() {
            answer = before.and_then(|b| said(&b.invitation));
            answered_before = answer.is_some();
        }
    }
    InvitationShown {
        message,
        part,
        invitation,
        update,
        was,
        replaced,
        answer,
        answered_before,
    }
}
