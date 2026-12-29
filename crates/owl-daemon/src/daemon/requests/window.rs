//! The background process's and the window's requests.

use std::sync::Arc;

use owl_link::{Peer, Problem, ShowAnswer, SubscribeAnswer, WindowRequest};
use owl_types::Origin;
use serde_json::Value;

use crate::code;
use crate::daemon::{Daemon, Followed, answer, follow, only_the_user};
use crate::windows::{Showing, Shown};

pub(in crate::daemon) async fn handle(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    request: WindowRequest,
) -> Result<Value, Problem> {
    match request {
        WindowRequest::Status => answer(daemon.status().await),
        WindowRequest::Subscribe { account: id, after } => {
            let (writer, _) = daemon.writer(&id)?;
            let feed = writer.feed();
            let now = feed.borrow().seq;
            let reports = daemon.reports_of(&id).subscribe();
            let followed = Followed {
                feed,
                reports,
                events: writer.events(),
            };
            tokio::spawn(follow(peer.clone(), id, after, followed));
            answer(SubscribeAnswer { seq: now })
        }
        WindowRequest::ShowWindow { account, mailto } => {
            only_the_user(peer, "Agents cannot show Hocus Owl's window.")?;
            let showing = Showing {
                account,
                mailto,
                ..Showing::default()
            };
            let shown = match daemon.windows.show(showing) {
                Shown::Told => ShowAnswer::Told,
                Shown::Started => ShowAnswer::Started,
                Shown::Starting => ShowAnswer::Starting,
                Shown::Nothing => ShowAnswer::Nothing,
            };
            answer(shown)
        }
        WindowRequest::WindowState { focused, account } => {
            if peer.hello().origin() != Origin::Window {
                return Err(Problem::new(
                    code::NOT_ALLOWED,
                    "Only Hocus Owl's window says where it is.",
                ));
            }
            if focused {
                daemon.look();
            }
            if let Some(account) = daemon.windows.set_state(peer, focused, account) {
                daemon.notifications.looked(account);
            }
            answer(owl_link::DoneAnswer {
                words: "Noted.".to_owned(),
            })
        }
        WindowRequest::Report => crate::diagnosis::report(daemon, peer).await,
        WindowRequest::Damaged { account, message } => {
            crate::diagnosis::damaged(daemon, peer, &account, message).await
        }
        WindowRequest::ReaderRefused { errno } => {
            crate::diagnosis::reader_refused(daemon, peer, errno)
        }
    }
}
