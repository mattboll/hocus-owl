//! The drafts' requests and sending.

use std::sync::Arc;

use owl_link::{DraftRequest, Peer, Problem};
use serde_json::Value;

use crate::daemon::Daemon;

pub(in crate::daemon) async fn handle(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    request: DraftRequest,
) -> Result<Value, Problem> {
    match request {
        DraftRequest::DraftOpen {
            account,
            mode,
            conversation,
            message,
            draft,
            mailto,
        } => {
            let opening = crate::drafts::Opening {
                mode,
                conversation,
                message,
                draft,
                mailto,
            };
            crate::drafts::draft_open(daemon, peer, &account, opening).await
        }
        DraftRequest::DraftSave {
            account,
            draft,
            fields,
        } => crate::drafts::draft_save(daemon, peer, &account, draft, fields).await,
        DraftRequest::DraftFrom {
            account,
            draft,
            from,
        } => crate::drafts::draft_from(daemon, peer, &account, draft, from).await,
        DraftRequest::DraftAttach {
            account,
            draft,
            path,
        } => crate::drafts::draft_attach(daemon, peer, &account, draft, path).await,
        DraftRequest::DraftDetach {
            account,
            draft,
            attachment,
        } => crate::drafts::draft_detach(daemon, peer, &account, draft, attachment).await,
        DraftRequest::DraftClose { account, draft } => {
            crate::drafts::draft_close(daemon, peer, &account, draft).await
        }
        DraftRequest::DraftDiscard { account, draft } => {
            crate::drafts::draft_discard(daemon, peer, &account, draft).await
        }
        DraftRequest::DraftChoose {
            account,
            draft,
            choice,
        } => crate::drafts::draft_choose(daemon, peer, &account, draft, choice).await,
        DraftRequest::DraftAttachBytes {
            account,
            name,
            mime_type,
            staged,
            piece,
            last,
        } => {
            let piece = crate::drafts::Piece {
                name,
                mime_type,
                staged,
                piece,
                last,
            };
            crate::drafts::draft_attach_bytes(daemon, peer, &account, piece).await
        }
        DraftRequest::CreateDraft {
            account,
            conversation,
            reply_all,
            to,
            cc,
            subject,
            text,
            attachments,
        } => {
            let asked = crate::drafts::Creating {
                conversation,
                reply_all,
                to,
                cc,
                subject,
                text,
                attachments,
            };
            crate::drafts::create_draft(daemon, peer, &account, asked).await
        }
        DraftRequest::UpdateDraft {
            account,
            draft,
            to,
            cc,
            subject,
            text,
            attachments,
        } => {
            let asked = crate::drafts::Updating {
                draft,
                to,
                cc,
                subject,
                text,
                attachments,
            };
            crate::drafts::update_draft(daemon, peer, &account, asked).await
        }
        DraftRequest::Send { account, draft } => {
            crate::drafts::send(daemon, peer, &account, draft).await
        }
        DraftRequest::Outbox {
            account,
            entry,
            action,
        } => crate::drafts::outbox(daemon, peer, &account, entry, action).await,
    }
}
