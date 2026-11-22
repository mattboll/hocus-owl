//! A conversation set apart by hand (search-mcp.md, section 7), the user's
//! gesture alone. What an agent may see of an account is
//! `owl_sync::apart::audience`, read from the configuration at each
//! request.

use owl_link::{Peer, Problem, SetApartAnswer, SetApartCounts, SetApartListAnswer, SetApartListed};
use owl_store::{
    ApartCursor, ApartReason, Audience, ByHand, ConversationId, MAX_PAGE, Reader, StoreError,
};
use owl_sync::Storage;
use owl_types::{AccountId, Origin};

use crate::daemon::{Daemon, stopping};

mod code {
    pub const NOT_ALLOWED: &str = "not_allowed";
    pub const NO_SUCH_CONVERSATION: &str = "no_such_conversation";
    pub const STORE_ERROR: &str = "store_error";
    pub const BAD_CURSOR: &str = "bad_cursor";
}

/// The user's alone: an agent never learns what is set apart, nor why.
fn only_the_user(peer: &Peer, words: &str) -> Result<(), Problem> {
    if peer.hello().client == Origin::Mcp {
        return Err(Problem::new(code::NOT_ALLOWED, words));
    }
    Ok(())
}

impl Daemon {
    /// `set_apart`: the user's alone; an agent never sets mail apart, nor
    /// brings it back.
    pub async fn set_apart(
        &self,
        peer: &Peer,
        account: &AccountId,
        conversation: &str,
        on: bool,
    ) -> Result<SetApartAnswer, Problem> {
        only_the_user(
            peer,
            "Only the user sets mail apart from agents, or brings it back.",
        )?;
        let (writer, allowed) = self.writer(account)?;
        let name = allowed.name;
        let unknown = || {
            Problem::new(
                code::NO_SUCH_CONVERSATION,
                format!("There is no conversation \"{conversation}\" in {name}."),
            )
        };
        let id = ConversationId::parse(conversation).ok_or_else(unknown)?;
        let done = writer
            .run(move |store| -> Result<ByHand, StoreError> { store.set_apart_by_hand(id, on) })
            .await
            .map_err(|_| stopping(&name))?;
        match done {
            Ok(ByHand::Done) => {
                tracing::info!(account = %account, on, "conversation set apart by hand");
                Ok(SetApartAnswer {
                    words: if on {
                        format!(
                            "This conversation is set apart for agents in {name}, its new \
                             messages too: they see only its senders and dates."
                        )
                    } else {
                        format!("This conversation is no longer set apart by hand in {name}.")
                    },
                })
            }
            Ok(ByHand::NoSuchConversation) => Err(unknown()),
            Ok(ByHand::NoIdentity) => Err(Problem::new(
                code::NO_SUCH_CONVERSATION,
                format!(
                    "This conversation in {name} has no Message-ID to keep it by: it cannot be \
                     set apart by hand."
                ),
            )),
            Err(e) => {
                tracing::error!(account = %account, error = %e, "setting a conversation apart");
                Err(Problem::new(
                    code::STORE_ERROR,
                    format!("{name}: the change could not be written: {e}."),
                ))
            }
        }
    }

    /// `set_apart_list`: what is set apart for agents in `account` under
    /// its settings as they are now, for the user's review.
    pub async fn set_apart_list(
        &self,
        peer: &Peer,
        account: &AccountId,
        cursor: Option<String>,
    ) -> Result<SetApartListAnswer, Problem> {
        only_the_user(peer, "Only the user reviews what is set apart from agents.")?;
        let (settings, dir, _) = self.readable(account.as_str())?;
        let cursor = match cursor.as_deref().map(ApartCursor::parse) {
            None => None,
            Some(Some(cursor)) => Some(cursor),
            Some(None) => {
                return Err(Problem::new(
                    code::BAD_CURSOR,
                    "This cursor is not one the list gave: list again without it.",
                ));
            }
        };
        // What an agent's audience would mask, whatever its read right.
        let Audience::Agent { mask, senders, .. } =
            owl_sync::apart::audience(Origin::Mcp, &settings)
        else {
            return Err(Problem::new(code::STORE_ERROR, "No agent's view to list."));
        };
        let id = settings.id.clone();
        let name = settings.name.clone();
        let read = tokio::task::spawn_blocking(move || {
            Reader::open(&dir, &id)
                .map_err(|e| e.to_string())?
                .set_apart_list(mask, &senders, MAX_PAGE, cursor)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        let list = read.map_err(|e| {
            tracing::error!(account = %account, error = %e, "listing what is set apart");
            Problem::new(code::STORE_ERROR, format!("{name} could not be read: {e}."))
        })?;
        tracing::info!(account = %account, count = list.listed.len(), "set-apart list read");
        let c = list.counts;
        Ok(SetApartListAnswer {
            account: account.clone(),
            counts: SetApartCounts {
                conversations: c.conversations,
                secret: c.secret,
                confidential: c.confidential,
                sender: c.sender,
                by_hand: c.by_hand,
                unsure: c.unsure,
                unchecked: c.unchecked,
            },
            conversations: list
                .listed
                .into_iter()
                .map(|l| SetApartListed {
                    conversation: l.conversation.to_string(),
                    reasons: l
                        .reasons
                        .iter()
                        .map(|r| reason_name(*r).to_owned())
                        .collect(),
                    date: crate::reading::utc(l.date),
                    from: l.from.map(crate::reading::person),
                    subject: l.subject,
                    messages: l.messages,
                })
                .collect(),
            next_cursor: list.next.map(|c| c.to_string()),
        })
    }
}

fn reason_name(reason: ApartReason) -> &'static str {
    match reason {
        ApartReason::Secret => "secret",
        ApartReason::Confidential => "confidential",
        ApartReason::Sender => "sender",
        ApartReason::ByHand => "by_hand",
        ApartReason::Unsure => "unsure",
        ApartReason::Unchecked => "unchecked",
    }
}
