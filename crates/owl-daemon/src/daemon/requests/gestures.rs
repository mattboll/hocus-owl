//! The gestures' requests: a change, its undo, a refused record's fate.

use std::sync::Arc;

use owl_link::{GestureRequest, Peer, Problem};
use serde_json::Value;

use crate::daemon::{Daemon, answer};
use crate::gestures;

pub(in crate::daemon) async fn handle(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    request: GestureRequest,
) -> Result<Value, Problem> {
    match request {
        GestureRequest::Gesture { account, gesture } => {
            gestures::gesture(daemon, peer, &account, gesture).await
        }
        GestureRequest::Opened {
            account,
            conversation,
            spam,
        } => gestures::opened(daemon, peer, &account, conversation, spam).await,
        GestureRequest::Undo { account } => gestures::undo(daemon, peer, &account).await,
        GestureRequest::Retry { account, record } => {
            gestures::retry(daemon, peer, &account, record).await
        }
        GestureRequest::Drop { account, record } => {
            gestures::drop_refused(daemon, peer, &account, record).await
        }
        GestureRequest::SetApart {
            account,
            conversation,
            on,
        } => answer(daemon.set_apart(peer, &account, &conversation, on).await?),
        GestureRequest::Unsubscribe { account, message } => {
            crate::unsubscribe::unsubscribe(daemon, peer, &account, message).await
        }
        GestureRequest::UnsubscribeCancel { account, record } => {
            crate::unsubscribe::cancel(daemon, peer, &account, record).await
        }
    }
}
