//! The accounts' requests: adding, signing in, copying, removing.

use std::sync::Arc;

use owl_link::{AccountRequest, AddAccount, CheckAnswer, Peer, Problem};
use serde_json::Value;

use crate::adding::{Chosen, Signing};
use crate::daemon::{Daemon, answer, only_the_user, stopping};
use crate::writer::Stopped;
use crate::{attempts, code};

pub(in crate::daemon) async fn handle(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    request: AccountRequest,
) -> Result<Value, Problem> {
    match request {
        AccountRequest::Check { account } => {
            let (writer, allowed) = daemon.writer(&account)?;
            match writer.check().await {
                Err(Stopped) => Err(stopping(&allowed.name)),
                Ok(Ok(checked)) => answer(CheckAnswer {
                    messages: checked.messages,
                    good_files: checked.good_blobs,
                    altered_files: checked.altered_blobs,
                    damaged: checked.damaged,
                }),
                Ok(Err(e)) => Err(Problem::new(
                    code::STORE_ERROR,
                    format!("{}: the check could not finish: {e}.", allowed.name),
                )),
            }
        }
        AccountRequest::AddAccount(AddAccount::Direct {
            name,
            address,
            sign_in,
            presence,
            app_password,
        }) => {
            only_the_user(
                peer,
                "Agents cannot add an account: the user does, in Hocus Owl's window.",
            )?;
            let signing = Signing {
                address,
                sign_in,
                goa_account: None,
                server: None,
                app_password,
                smtp: None,
                smtp_tls: None,
                user: None,
            };
            let chosen = Chosen {
                name,
                colour: None,
                presence,
            };
            answer(daemon.add_directly(signing, chosen).await?)
        }
        AccountRequest::AddAccount(AddAccount::Attempt {
            attempt,
            name,
            colour,
            presence,
        }) => {
            answer(attempts::add_from_attempt(daemon, peer, attempt, name, colour, presence).await?)
        }
        AccountRequest::TrySignIn {
            address,
            sign_in,
            goa_account,
            server,
            app_password,
            smtp,
            smtp_tls,
            user,
        } => {
            let trying = attempts::Trying {
                address,
                sign_in,
                goa_account,
                server,
                app_password,
                smtp,
                smtp_tls,
                user,
            };
            answer(attempts::try_sign_in(daemon, peer, trying).await?)
        }
        AccountRequest::ForgetAttempt { attempt } => {
            answer(attempts::forget(daemon, peer, attempt)?)
        }
        AccountRequest::FindServer { address } => {
            only_the_user(peer, "Agents do not add accounts.")?;
            answer(crate::finding::find_server(&daemon.network, &address).await?)
        }
        AccountRequest::DesktopAccounts => crate::desktop::desktop_accounts(daemon, peer).await,
        AccountRequest::Reconnect {
            account,
            app_password,
        } => crate::adding::reconnect(daemon, peer, &account, app_password).await,
        AccountRequest::RemoveAccount { account, keep } => {
            crate::removing::remove_account(daemon, peer, &account, keep).await
        }
        AccountRequest::EraseCopy { account } => {
            crate::removing::erase_copy(daemon, peer, &account).await
        }
        AccountRequest::CatchUp { account } => crate::now::catch_up(daemon, peer, &account).await,
        AccountRequest::FetchNow { account, message } => {
            crate::now::fetch_now(daemon, peer, &account, message).await
        }
        AccountRequest::StartCopy { account } => answer(daemon.start_copy(&account).await?),
        AccountRequest::Copy { account, action } => answer(daemon.copy(&account, action).await?),
    }
}
