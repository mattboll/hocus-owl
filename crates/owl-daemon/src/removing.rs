//! Removing an account (window-reading.md, section 9): it no longer
//! connects; its app password leaves the keyring; GNOME's accounts and the
//! server are never touched. Its copy is kept, read-only and never
//! connected, or erased: the only deletion of a store, always this
//! gesture, and only of the account's own folder.

use std::io;
use std::path::Path;
use std::sync::Arc;

use owl_config::SignInMethod;
use owl_link::{DoneAnswer, Peer, Problem};
use owl_secrets::{Keyring, KeyringError};
use owl_types::AccountId;
use serde_json::Value;

use crate::code;
use crate::daemon::{Daemon, answer, no_such_account, only_the_user, read};

const AGENTS_NO: &str = "Agents cannot remove an account: the user does, in Hocus Owl's settings.";

/// `remove_account`.
pub(crate) async fn remove_account(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    keep: bool,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    let settings = settings(daemon, id)?;
    if keep {
        // Its sync and its writer stop as the configuration is taken.
        daemon
            .configure_account(id, |entry| {
                entry.kept = true;
                Ok(())
            })
            .await?;
        tracing::info!(account = %id, "account removed, its copy kept");
    } else {
        daemon
            .configure(|config| {
                config.accounts.retain(|a| &a.id != id);
                Ok(())
            })
            .await?;
        tracing::info!(account = %id, "account removed");
    }
    let forgot = forget_password(daemon, id, settings.sign_in).await;
    let erased = if keep {
        Ok(())
    } else {
        erase(daemon, id).await
    };
    let name = &settings.name;
    let mut words = if keep {
        format!("{name} is removed from Hocus Owl; its copy stays here, read-only.")
    } else {
        format!("{name} is removed from Hocus Owl, and its copy erased from this computer.")
    };
    if let Err(e) = forgot {
        words.push_str(&format!(
            " Its app password could not leave the keyring: {e}."
        ));
    }
    erased?;
    answer(DoneAnswer { words })
}

/// `erase_copy`: a kept copy erased, its folder and its keyring item.
pub(crate) async fn erase_copy(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    let settings = settings(daemon, id)?;
    if !settings.kept {
        return Err(Problem::new(
            code::NOT_KEPT,
            format!(
                "{} is not a kept copy: remove the account first, and choose to erase its copy.",
                settings.name
            ),
        ));
    }
    daemon
        .configure(|config| {
            config.accounts.retain(|a| &a.id != id);
            Ok(())
        })
        .await?;
    let forgot = forget_password(daemon, id, settings.sign_in).await;
    erase(daemon, id).await?;
    let mut words = format!("{}'s copy is erased from this computer.", settings.name);
    if let Err(e) = forgot {
        words.push_str(&format!(
            " Its app password could not leave the keyring: {e}."
        ));
    }
    answer(DoneAnswer { words })
}

fn settings(daemon: &Daemon, id: &AccountId) -> Result<owl_config::Account, Problem> {
    read(&daemon.config)
        .accounts
        .iter()
        .find(|a| &a.id == id)
        .cloned()
        .ok_or_else(|| no_such_account(id.as_str()))
}

/// The account's own keyring item, whichever way it signs in now (it may
/// have signed in with an app password before). GNOME's accounts keep
/// theirs: they are the desktop's.
async fn forget_password(
    daemon: &Daemon,
    id: &AccountId,
    sign_in: SignInMethod,
) -> Result<(), KeyringError> {
    if daemon.network.session_bus.is_none() {
        return match sign_in {
            SignInMethod::AppPassword => Err(KeyringError::Absent),
            SignInMethod::Goa => Ok(()),
        };
    }
    match Keyring::session().remove_app_password(id).await {
        Ok(_) => Ok(()),
        // An account of GNOME's has nothing there, keyring or not.
        Err(_) if sign_in == SignInMethod::Goa => Ok(()),
        Err(e) => Err(e),
    }
}

/// The account's store folder deleted, once its writer has stopped (the
/// configuration taken without it): that folder alone, by its name.
async fn erase(daemon: &Daemon, id: &AccountId) -> Result<(), Problem> {
    let dir = daemon.paths.store_dir(id);
    let account = id.clone();
    let erased = tokio::task::spawn_blocking(move || erase_folder(&dir))
        .await
        .map_err(io::Error::other)
        .and_then(|erased| erased);
    daemon.forget(id);
    match erased {
        Ok(()) => {
            tracing::info!(account = %account, "copy erased");
            Ok(())
        }
        Err(e) => {
            tracing::error!(account = %account, error = %e, "erasing a copy");
            Err(Problem::new(
                code::ERASE_FAILED,
                format!("The copy could not be erased from this computer: {e}."),
            ))
        }
    }
}

/// Deletes `dir`, a store's folder: a link there is removed, never
/// followed; a folder that holds no store is left alone.
fn erase_folder(dir: &Path) -> io::Result<()> {
    let meta = match dir.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() {
        return std::fs::remove_file(dir);
    }
    if !dir.join(owl_store::DATABASE).is_file() {
        return Err(io::Error::other(format!(
            "{} holds no store: it is left as it is",
            dir.display()
        )));
    }
    std::fs::remove_dir_all(dir)
}
