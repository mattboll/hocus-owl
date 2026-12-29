//! What a sheet asks of the background process, as the link's request,
//! its answer back to the sheet that asked.

use std::sync::Arc;

use iced::Task;
use owl_link::{
    AccountRequest, AccountRights, AddAccount, AgentsRightsAnswer, Client, Problem, Request,
    SettingsRequest, WindowRequest,
};
use owl_types::AccountId;
use serde::de::DeserializeOwned;

use super::{Answer, Ask, Msg, Setting};
use crate::app::Message;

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
                    Some(client) => client
                        .typed::<T>(request)
                        .await
                        .map_err(crate::words::problem),
                    None => Err(Problem::new(
                        crate::words::LINK,
                        "The background process does not answer.",
                    )),
                }
            },
            move |result| Message::Sheet(Msg::Answer(n, Box::new(answer(result)))),
        )
    }
    match ask {
        Ask::DesktopAccounts => call(
            client,
            Request::Account(AccountRequest::DesktopAccounts),
            n,
            Answer::Desktop,
        ),
        Ask::FindServer(address) => {
            let asked = address.clone();
            call(
                client,
                Request::Account(AccountRequest::FindServer { address }),
                n,
                move |r| Answer::Found(asked.clone(), r),
            )
        }
        Ask::TrySignIn {
            address,
            sign_in,
            goa_account,
            server,
            app_password,
            smtp,
            smtp_tls,
            user,
        } => call(
            client,
            Request::Account(AccountRequest::TrySignIn {
                address,
                sign_in,
                goa_account,
                server,
                app_password,
                smtp,
                smtp_tls,
                user,
            }),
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
            Request::Account(AccountRequest::AddAccount(AddAccount::Attempt {
                attempt,
                name,
                colour: Some(colour),
                presence,
            })),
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
            set_account(account, |set| {
                set.name = Some(name);
                set.colour = Some(colour);
                set.presence = Some(presence);
            }),
            n,
            |set: Result<AccountRights, Problem>| Answer::Set(set.map(Box::new)),
        ),
        Ask::StartCopy(account) => call(
            client,
            Request::Account(AccountRequest::StartCopy { account }),
            n,
            Answer::Started,
        ),
        Ask::ForgetAttempt(attempt) => call(
            client,
            Request::Account(AccountRequest::ForgetAttempt { attempt }),
            n,
            Answer::Forgot,
        ),
        Ask::Reconnect {
            account,
            app_password,
        } => call(
            client,
            Request::Account(AccountRequest::Reconnect {
                account,
                app_password,
            }),
            n,
            Answer::Reconnected,
        ),
        Ask::Setting(account, setting) => {
            let asked = setting.clone();
            let rights = move |r: Result<AccountRights, Problem>| {
                Answer::Setting(asked.clone(), r.map(|r| Some(Box::new(r))))
            };
            let set = |change: &dyn Fn(&mut Set)| set_account(account.clone(), change);
            match setting {
                Setting::Name(name) => {
                    call(client, set(&|s| s.name = Some(name.clone())), n, rights)
                }
                Setting::DisplayName(name) => call(
                    client,
                    set(&|s| s.display_name = Some(name.clone())),
                    n,
                    rights,
                ),
                Setting::Signature(text) => call(
                    client,
                    set(&|s| s.signature = Some(text.clone())),
                    n,
                    rights,
                ),
                Setting::Colour(c) => call(client, set(&|s| s.colour = Some(c.clone())), n, rights),
                Setting::Presence(p) => call(client, set(&|s| s.presence = Some(p)), n, rights),
                Setting::Secrets(on) => {
                    call(client, set(&|s| s.set_apart_secrets = Some(on)), n, rights)
                }
                Setting::Confidential(on) => call(
                    client,
                    set(&|s| s.set_apart_confidential = Some(on)),
                    n,
                    rights,
                ),
                Setting::Do(agents_do) => {
                    call(client, set(&|s| s.agents_do = Some(agents_do)), n, rights)
                }
                Setting::Servers {
                    imap,
                    smtp,
                    smtp_tls,
                    user,
                } => call(
                    client,
                    set(&|s| {
                        s.imap = Some(imap.clone());
                        s.smtp = Some(smtp.clone());
                        s.smtp_tls = smtp_tls;
                        s.user = Some(user.clone());
                    }),
                    n,
                    rights,
                ),
                Setting::Addresses(addresses) => call(
                    client,
                    set(&|s| s.addresses = Some(addresses.clone())),
                    n,
                    rights,
                ),
                Setting::Senders(senders) => call(
                    client,
                    Request::Settings(SettingsRequest::SetApartSenders {
                        account: account.clone(),
                        senders,
                    }),
                    n,
                    rights,
                ),
                Setting::Read(read) => call(
                    client,
                    Request::Settings(SettingsRequest::SetAgentsRights {
                        account: account.to_string(),
                        read,
                    }),
                    n,
                    move |r: Result<AgentsRightsAnswer, Problem>| {
                        Answer::Setting(Setting::Read(read), r.map(|_| None))
                    },
                ),
            }
        }
        Ask::Agents(on) => call(
            client,
            Request::Settings(SettingsRequest::SetAgents { on }),
            n,
            Answer::Agents,
        ),
        Ask::Appearance(appearance) => call(
            client,
            Request::Settings(SettingsRequest::SetAppearance { appearance }),
            n,
            Answer::Appearance,
        ),
        Ask::Remove { account, keep } => call(
            client,
            Request::Account(AccountRequest::RemoveAccount { account, keep }),
            n,
            move |r| Answer::Removed(keep, r),
        ),
        Ask::Erase(account) => call(
            client,
            Request::Account(AccountRequest::EraseCopy { account }),
            n,
            Answer::Erased,
        ),
        Ask::Status => call(
            client,
            Request::Window(WindowRequest::Status),
            n,
            Answer::Status,
        ),
        Ask::FindGmailSignature {
            account,
            address,
            skip,
        } => call(
            client,
            Request::Settings(SettingsRequest::FindGmailSignature {
                account,
                address,
                skip,
            }),
            n,
            Answer::GmailSignature,
        ),
    }
}

/// What a `set_account` the sheets ask sets: those named, the rest left as
/// the background process has them.
#[derive(Default)]
struct Set {
    name: Option<String>,
    colour: Option<owl_config::Colour>,
    presence: Option<owl_config::Presence>,
    set_apart_secrets: Option<bool>,
    set_apart_confidential: Option<bool>,
    agents_do: Option<owl_types::AgentsDo>,
    display_name: Option<String>,
    signature: Option<String>,
    imap: Option<String>,
    smtp: Option<String>,
    smtp_tls: Option<owl_config::SmtpTls>,
    user: Option<String>,
    addresses: Option<Vec<owl_config::SendAddress>>,
}

/// `set_account` with the account's addresses, the whole list
/// (richer-writing.md section 3.5).
pub(crate) fn set_addresses(
    account: AccountId,
    addresses: Vec<owl_config::SendAddress>,
) -> Request {
    set_account(account, |set| set.addresses = Some(addresses))
}

/// `set_account` for `account`, setting what `change` names.
fn set_account(account: AccountId, change: impl FnOnce(&mut Set)) -> Request {
    let mut set = Set::default();
    change(&mut set);
    Request::Settings(SettingsRequest::SetAccount {
        account,
        name: set.name,
        colour: set.colour,
        presence: set.presence,
        set_apart_secrets: set.set_apart_secrets,
        set_apart_confidential: set.set_apart_confidential,
        agents_do: set.agents_do,
        archive_folder: None,
        display_name: set.display_name,
        signature: set.signature,
        imap: set.imap,
        smtp: set.smtp,
        smtp_tls: set.smtp_tls,
        user: set.user,
        addresses: set.addresses,
    })
}
