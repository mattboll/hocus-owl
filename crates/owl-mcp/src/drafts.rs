//! The drafts' tools (writing.md, section 7): `create_draft` and
//! `update_draft`, a draft the user finds in Brouillons and in its
//! conversation, which he reviews and sends; no tool sends or discards.
//! The background process checks the right ("Aussi préparer des
//! brouillons"), set apart, the limits, and refuses in words. A file the
//! agent gives comes as base64, 10 MB at most, and goes to the background
//! process in pieces of 512 KiB; never a path.

use std::sync::Arc;

use base64::Engine;
use owl_link::{AgentAttachment, CallError, Client, DraftRequest, Request};
use owl_types::{AccountId, ConversationId, DraftId};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::{Answer, Mail, refuse};

/// A file given, decoded, at most.
const MOST_GIVEN: usize = 10 * 1024 * 1024;
/// A piece of it on the link, decoded.
const PIECE: usize = 512 * 1024;
/// A draft's text, in characters, at most.
const MOST_CHARS: usize = 100_000;

/// What both tools' descriptions end with.
macro_rules! the_user_s {
    () => {
        " You cannot send it, nor discard it: the user reviews and sends it, and can undo its \
         creation. Answered once recorded: the draft's id, its journal number, its state \
         (waiting, done…), how many files it holds."
    };
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AttachmentArg {
    /// A file you give: its name as the user will see it ("devis-v3.pdf"),
    /// never a path. With content.
    pub name: Option<String>,
    /// Its MIME type ("application/pdf"); from the name when left out.
    #[serde(rename = "type")]
    pub mime_type: Option<String>,
    /// Its bytes in base64, 10 MB at most once decoded. With name.
    pub content: Option<String>,
    /// Or an attachment of this account's mail, by the id read_conversation
    /// or list_attachments gave: any size. Alone.
    pub attachment: Option<i64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateDraftArgs {
    /// The account's id, from list_accounts.
    pub account: String,
    /// A reply: the conversation's id (such as "t1832"); its recipients are
    /// the ones the user's reply would have. Leave it out for a new
    /// message, with to.
    pub conversation: Option<String>,
    /// A reply to everyone in the conversation; false when left out.
    pub reply_all: Option<bool>,
    /// A new message's recipients: 1 to 100 addresses ("ines@example.com"
    /// or "Inès <ines@example.com>").
    #[schemars(length(max = 100))]
    pub to: Option<Vec<String>>,
    /// Copies, added to a reply's: up to 100 addresses.
    #[schemars(length(max = 100))]
    pub cc: Option<Vec<String>>,
    /// A new message's subject; a reply keeps its conversation's.
    pub subject: Option<String>,
    /// The text, plain, 100,000 characters at most; the user's signature
    /// goes under it.
    pub text: Option<String>,
    /// Files to attach: each a file you give (name and content) or an
    /// attachment of the account's mail (attachment).
    pub attachments: Option<Vec<AttachmentArg>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateDraftArgs {
    /// The account's id, from list_accounts.
    pub account: String,
    /// The draft's id, from create_draft (such as "d41").
    pub draft: String,
    /// Replaces its recipients: 1 to 100 addresses.
    #[schemars(length(min = 1, max = 100))]
    pub to: Option<Vec<String>>,
    /// Replaces its copies: up to 100 addresses.
    #[schemars(length(max = 100))]
    pub cc: Option<Vec<String>>,
    /// Replaces a new message's subject.
    pub subject: Option<String>,
    /// Replaces its text, plain, 100,000 characters at most.
    pub text: Option<String>,
    /// Replaces its files, the whole list: [] takes them all off.
    pub attachments: Option<Vec<AttachmentArg>>,
}

/// An attachment as the agent gave it, checked.
enum Given {
    File {
        name: String,
        mime_type: Option<String>,
        bytes: Vec<u8>,
    },
    Mail(i64),
}

#[tool_router(router = drafts_router, vis = "pub(crate)")]
impl Mail {
    #[tool(
        description = concat!(
            "Writes a draft the user will find in Brouillons and in its conversation, marked as \
             prepared by you: a reply in a conversation (its recipients resolved as the user's \
             reply would be), or a new message to the addresses given.",
            the_user_s!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn create_draft(&self, Parameters(a): Parameters<CreateDraftArgs>) -> Answer {
        let account = account_id(&a.account)?;
        let conversation = match &a.conversation {
            Some(c) => Some(ConversationId::parse(c).ok_or_else(|| {
                refuse(format!(
                    "\"{c}\" is not a conversation's id: search or changes give them, such as \
                     \"t1832\"."
                ))
            })?),
            None => None,
        };
        let text = a.text.unwrap_or_default();
        checked_text(&text)?;
        let given = given(a.attachments.unwrap_or_default())?;
        let (to, cc, subject, reply_all) = (
            a.to.unwrap_or_default(),
            a.cc.unwrap_or_default(),
            a.subject,
            a.reply_all.unwrap_or(false),
        );
        self.ask("create_draft", |client| async move {
            let attachments = stage(&client, &account, given).await?;
            client
                .agent_draft(Request::Draft(DraftRequest::CreateDraft {
                    account,
                    conversation,
                    reply_all,
                    to,
                    cc,
                    subject,
                    text,
                    attachments,
                }))
                .await
        })
        .await
    }

    #[tool(
        description = concat!(
            "Replaces what you give in a draft you created (what you leave out stays), while \
             the user has not edited or opened it; attachments replaces its files.",
            the_user_s!()
        ),
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn update_draft(&self, Parameters(a): Parameters<UpdateDraftArgs>) -> Answer {
        let account = account_id(&a.account)?;
        let draft = draft_id(&a.draft)?;
        if let Some(text) = &a.text {
            checked_text(text)?;
        }
        let given = a.attachments.map(given).transpose()?;
        let (to, cc, subject, text) = (a.to, a.cc, a.subject, a.text);
        self.ask("update_draft", |client| async move {
            let attachments = match given {
                Some(given) => Some(stage(&client, &account, given).await?),
                None => None,
            };
            client
                .agent_draft(Request::Draft(DraftRequest::UpdateDraft {
                    account,
                    draft,
                    to,
                    cc,
                    subject,
                    text,
                    attachments,
                }))
                .await
        })
        .await
    }
}

fn account_id(account: &str) -> Result<AccountId, CallToolResult> {
    AccountId::try_from(account.to_owned()).map_err(|e| refuse(e.to_string()))
}

/// "d41", or 41.
fn draft_id(draft: &str) -> Result<DraftId, CallToolResult> {
    draft
        .strip_prefix('d')
        .unwrap_or(draft)
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(DraftId)
        .ok_or_else(|| {
            refuse(format!(
                "\"{draft}\" is not a draft's id: create_draft gives them, such as \"d41\"."
            ))
        })
}

fn checked_text(text: &str) -> Result<(), CallToolResult> {
    let chars = text.chars().count();
    if chars > MOST_CHARS {
        return Err(refuse(format!(
            "The text holds {chars} characters: a draft's holds 100,000 at most."
        )));
    }
    Ok(())
}

/// The attachments read and decoded before anything is asked: a file over
/// 10 MB, or one neither given nor named, refused in words.
fn given(list: Vec<AttachmentArg>) -> Result<Vec<Given>, CallToolResult> {
    list.into_iter()
        .map(|a| match (a.name, a.content, a.attachment) {
            (None, None, Some(id)) if a.mime_type.is_none() => Ok(Given::Mail(id)),
            (Some(name), Some(content), None) => {
                // Decoded, it is three quarters of its base64.
                if content.len() / 4 * 3 > MOST_GIVEN + 2 {
                    return Err(too_big(&name));
                }
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(content.trim().as_bytes())
                    .map_err(|_| refuse(format!("\"{name}\": its content is not base64.")))?;
                if bytes.len() > MOST_GIVEN {
                    return Err(too_big(&name));
                }
                Ok(Given::File {
                    name,
                    mime_type: a.mime_type,
                    bytes,
                })
            }
            _ => Err(refuse(
                "An attachment is either a file you give, {\"name\", \"content\"} (and \
                 \"type\" if you know it), or an attachment of the account's mail, \
                 {\"attachment\": id}: never a path.",
            )),
        })
        .collect()
}

fn too_big(name: &str) -> CallToolResult {
    refuse(format!(
        "\"{name}\" weighs more than 10 MB: a bigger file is the user's to attach."
    ))
}

/// Each file given handed to the background process in pieces of 512 KiB;
/// the attachments as the draft's request names them.
async fn stage(
    client: &Arc<Client>,
    account: &AccountId,
    given: Vec<Given>,
) -> Result<Vec<AgentAttachment>, CallError> {
    let mut named = Vec::with_capacity(given.len());
    for g in given {
        match g {
            Given::Mail(attachment) => named.push(AgentAttachment::Mail { attachment }),
            Given::File {
                name,
                mime_type,
                bytes,
            } => {
                let mut staged = None;
                let pieces: Vec<&[u8]> = match bytes.is_empty() {
                    true => vec![&[]],
                    false => bytes.chunks(PIECE).collect(),
                };
                let last = pieces.len() - 1;
                for (i, piece) in pieces.into_iter().enumerate() {
                    let answer = client
                        .draft_attach_bytes(
                            account.clone(),
                            &name,
                            mime_type.clone(),
                            staged,
                            base64::engine::general_purpose::STANDARD.encode(piece),
                            i == last,
                        )
                        .await?;
                    staged = Some(answer.staged);
                }
                if let Some(staged) = staged {
                    named.push(AgentAttachment::Staged { staged });
                }
            }
        }
    }
    Ok(named)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_s_id_reads_with_or_without_its_letter() {
        assert_eq!(draft_id("d41").ok(), Some(DraftId(41)));
        assert_eq!(draft_id("41").ok(), Some(DraftId(41)));
        assert!(draft_id("t41").is_err());
        assert!(draft_id("d0").is_err());
    }

    #[test]
    fn an_attachment_is_a_file_given_or_the_mail_s_never_a_path() {
        let arg = |name: Option<&str>, content: Option<&str>, attachment| AttachmentArg {
            name: name.map(str::to_owned),
            mime_type: None,
            content: content.map(str::to_owned),
            attachment,
        };
        assert!(given(vec![arg(None, None, Some(881))]).is_ok());
        assert!(given(vec![arg(Some("a.txt"), Some("Ym9uam91cg=="), None)]).is_ok());
        assert!(given(vec![arg(Some("/etc/passwd"), None, None)]).is_err());
        assert!(given(vec![arg(Some("a.txt"), Some("not base64!"), None)]).is_err());
        let eleven = "A".repeat(11 * 1024 * 1024 / 3 * 4);
        assert!(given(vec![arg(Some("big.bin"), Some(&eleven), None)]).is_err());
    }
}
