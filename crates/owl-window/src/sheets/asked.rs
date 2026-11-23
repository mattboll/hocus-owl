//! What a sheet asks of the background process, as the link's request,
//! its answer back to the sheet that asked.

use std::sync::Arc;

use iced::Task;
use owl_link::{
    AccountRights, AddAccount, AgentsRightsAnswer, CallError, Client, Problem, Request,
};
use serde::de::DeserializeOwned;

use super::{Answer, Ask, Msg, Setting};
use crate::app::Message;

/// The link's failure as a refusal.
fn problem_of(error: CallError) -> Problem {
    match error {
        CallError::Answer(problem) => problem,
        CallError::Link(e) => Problem::new("link", e.to_string()),
    }
}

/// `ask` of the background process; its answer back to sheet `n`.
pub(super) fn asked(client: Option<Arc<Client>>, n: u64, ask: Ask) -> Task<Message> {
    fn call<T: DeserializeOwned + Send + 'static>(
        client: Option<Arc<Client>>,
        request: Request,
        n: u64,
        answer: impl Fn(Result<T, Problem>) -> Answer + Send + 'static,
    ) -> Task<Message> {
        Task::perform(
            async move {
                match client {
                    Some(client) => client.typed::<T>(request).await.map_err(problem_of),
                    None => Err(Problem::new(
                        "link",
                        "The background process does not answer.",
                    )),
                }
            },
            move |result| Message::Sheet(Msg::Answer(n, Box::new(answer(result)))),
        )
    }
    match ask {
        Ask::DesktopAccounts => call(client, Request::DesktopAccounts, n, Answer::Desktop),
        Ask::FindServer(address) => {
            let asked = address.clone();
            call(client, Request::FindServer { address }, n, move |r| {
                Answer::Found(asked.clone(), r)
            })
        }
        Ask::TrySignIn {
            address,
            sign_in,
            goa_account,
            server,
            app_password,
        } => call(
            client,
            Request::TrySignIn {
                address,
                sign_in,
                goa_account,
                server,
                app_password,
            },
            n,
            Answer::Tried,
        ),
        Ask::AddAccount {
            attempt,
            name,
            colour,
            presence,
        } => call(
            client,
            Request::AddAccount(AddAccount::Attempt {
                attempt,
                name,
                colour: Some(colour),
                presence,
            }),
            n,
            Answer::Added,
        ),
        Ask::SetAccount {
            account,
            name,
            colour,
            presence,
        } => call(
            client,
            Request::SetAccount {
                account,
                name: Some(name),
                colour: Some(colour),
                presence: Some(presence),
                set_apart_secrets: None,
                set_apart_confidential: None,
                agents_do: None,
                archive_folder: None,
                display_name: None,
            },
            n,
            Answer::Set,
        ),
        Ask::StartCopy(account) => call(client, Request::StartCopy { account }, n, Answer::Started),
        Ask::ForgetAttempt(attempt) => call(
            client,
            Request::ForgetAttempt { attempt },
            n,
            Answer::Forgot,
        ),
        Ask::Reconnect {
            account,
            app_password,
        } => call(
            client,
            Request::Reconnect {
                account,
                app_password,
            },
            n,
            Answer::Reconnected,
        ),
        Ask::Setting(account, setting) => {
            let asked = setting.clone();
            let rights = move |r: Result<AccountRights, Problem>| {
                Answer::Setting(asked.clone(), r.map(|r| Some(Box::new(r))))
            };
            let set = |name, colour, presence, secrets, confidential| Request::SetAccount {
                account: account.clone(),
                name,
                colour,
                presence,
                set_apart_secrets: secrets,
                set_apart_confidential: confidential,
                agents_do: None,
                archive_folder: None,
                display_name: None,
            };
            match setting {
                Setting::Name(name) => {
                    call(client, set(Some(name), None, None, None, None), n, rights)
                }
                Setting::Colour(c) => call(client, set(None, Some(c), None, None, None), n, rights),
                Setting::Presence(p) => {
                    call(client, set(None, None, Some(p), None, None), n, rights)
                }
                Setting::Secrets(on) => {
                    call(client, set(None, None, None, Some(on), None), n, rights)
                }
                Setting::Confidential(on) => {
                    call(client, set(None, None, None, None, Some(on)), n, rights)
                }
                Setting::Senders(senders) => call(
                    client,
                    Request::SetApartSenders {
                        account: account.clone(),
                        senders,
                    },
                    n,
                    rights,
                ),
                Setting::Do(agents_do) => call(
                    client,
                    Request::SetAccount {
                        account: account.clone(),
                        name: None,
                        colour: None,
                        presence: None,
                        set_apart_secrets: None,
                        set_apart_confidential: None,
                        agents_do: Some(agents_do),
                        archive_folder: None,
                        display_name: None,
                    },
                    n,
                    rights,
                ),
                Setting::Read(read) => call(
                    client,
                    Request::SetAgentsRights {
                        account: account.to_string(),
                        read,
                    },
                    n,
                    move |r: Result<AgentsRightsAnswer, Problem>| {
                        Answer::Setting(Setting::Read(read), r.map(|_| None))
                    },
                ),
            }
        }
        Ask::Agents(on) => call(client, Request::SetAgents { on }, n, move |r| {
            Answer::Agents(on, r)
        }),
        Ask::Remove { account, keep } => call(
            client,
            Request::RemoveAccount { account, keep },
            n,
            move |r| Answer::Removed(keep, r),
        ),
        Ask::Erase(account) => call(client, Request::EraseCopy { account }, n, Answer::Erased),
        Ask::Status => call(client, Request::Status, n, Answer::Status),
    }
}
