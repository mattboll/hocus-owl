//! The settings' requests: written to the configuration or kept for an
//! account.

use std::sync::Arc;

use owl_link::{Peer, Problem, SettingsRequest};
use serde_json::Value;

use crate::daemon::{Daemon, answer};
use crate::settings;

pub(in crate::daemon) async fn handle(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    request: SettingsRequest,
) -> Result<Value, Problem> {
    match request {
        SettingsRequest::SetAccount {
            account,
            name,
            colour,
            presence,
            set_apart_secrets,
            set_apart_confidential,
            agents_do,
            archive_folder,
            display_name,
            signature,
            imap,
            smtp,
            smtp_tls,
            user,
            addresses,
        } => {
            let change = settings::Change {
                name,
                colour,
                presence,
                set_apart_secrets,
                set_apart_confidential,
                agents_do,
                archive_folder,
                display_name,
                signature,
                servers: crate::servers::Servers {
                    imap,
                    smtp,
                    smtp_tls,
                    user,
                },
                addresses,
            };
            settings::set_account(daemon, peer, &account, change).await
        }
        SettingsRequest::SetApartSenders { account, senders } => {
            settings::set_apart_senders(daemon, peer, &account, senders).await
        }
        SettingsRequest::SetAgents { on } => settings::set_agents(daemon, peer, on).await,
        SettingsRequest::SetAppearance { appearance } => {
            settings::set_appearance(daemon, peer, appearance).await
        }
        SettingsRequest::AddSpellingWord { word } => {
            settings::add_spelling_word(daemon, peer, &word).await
        }
        SettingsRequest::AllowImages {
            account,
            message,
            on,
        } => settings::allow_images(daemon, peer, &account, message, on).await,
        SettingsRequest::SetApartList { account, cursor } => {
            answer(daemon.set_apart_list(peer, &account, cursor).await?)
        }
        SettingsRequest::SetAgentsRights { account, read } => {
            crate::rights::set_agents_rights(daemon, peer, &account, read).await
        }
        SettingsRequest::FindGmailSignature {
            account,
            address,
            skip,
        } => crate::signatures::find_gmail_signature(daemon, peer, &account, address, skip).await,
        SettingsRequest::SignatureBytes {
            account,
            staged,
            piece,
            last,
        } => crate::signatures::signature_bytes(daemon, peer, &account, staged, piece, last).await,
        SettingsRequest::SetSignature {
            account,
            address,
            html,
            html_staged,
            images,
        } => {
            crate::signatures::set_signature(
                daemon,
                peer,
                &account,
                address,
                html,
                html_staged,
                images,
            )
            .await
        }
    }
}
