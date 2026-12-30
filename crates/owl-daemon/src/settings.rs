//! The settings sheet's requests (window-reading.md, sections 6 and 9):
//! each change asked by the user's programs, never an agent's, written to
//! `config.toml` by this process alone and applied at once; the answer is
//! the account as it now is, never the window's guess.

use std::sync::Arc;

use owl_config::{Appearance, Colour, Presence, Provider};
use owl_link::{AccountRights, DoneAnswer, Peer, Problem};
use owl_store::{Reader, Who};
use owl_sync::Storage;
use owl_types::{AccountId, AgentsDo, LocalId, same_identity};
use serde_json::Value;

use crate::code;
use crate::daemon::{Daemon, answer, no_such_account, only_the_user, who};

/// The most senders an account sets apart: a list people read and edit.
const MOST_SENDERS: usize = 500;
/// The most senders whose images are always shown.
const MOST_IMAGES_FROM: usize = 2_000;
/// An account's name: a line people read.
const LONGEST_NAME: usize = 100;
/// A signature: a few lines under a mail, not a letter.
const SIGNATURE_LINES: usize = 20;
const SIGNATURE_CHARS: usize = 2_000;

const AGENTS_NO: &str = "Agents cannot change Hocus Owl's settings: the user does, in its window.";

/// What `set_account` changes: those named.
#[derive(Debug, Default)]
pub(crate) struct Change {
    pub name: Option<String>,
    pub colour: Option<Colour>,
    pub presence: Option<Presence>,
    pub set_apart_secrets: Option<bool>,
    pub set_apart_confidential: Option<bool>,
    /// What agents may do: read, or also tidy (triage.md, section 10).
    pub agents_do: Option<AgentsDo>,
    /// Where "Lire et ranger" puts mail on a plain server.
    pub archive_folder: Option<String>,
    /// The name mail sent shows beside the address.
    pub display_name: Option<String>,
    /// The plain text under each new mail and reply.
    pub signature: Option<String>,
    /// "Modifier les serveurs": tried before they are kept.
    pub servers: crate::servers::Servers,
    /// The account's other addresses, the whole list (richer-writing.md
    /// section 3).
    pub addresses: Option<Vec<owl_config::SendAddress>>,
}

/// `set_account`.
pub(crate) async fn set_account(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    change: Change,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    let name = change.name.as_deref().map(account_name).transpose()?;
    if change.servers.asked() {
        // Tried, then kept, before the rest: a refusal keeps nothing.
        crate::servers::set_servers(daemon, peer, id, change.servers).await?;
    }
    if let Some(addresses) = change.addresses {
        crate::send_as::set_addresses(daemon, id, addresses).await?;
    }
    let archive_folder = change
        .archive_folder
        .as_deref()
        .map(folder_name)
        .transpose()?;
    let display_name = change
        .display_name
        .as_deref()
        .map(display_name)
        .transpose()?;
    let signature = change.signature.as_deref().map(signature).transpose()?;
    let mut reduced = false;
    let settings = daemon
        .configure_account(id, |entry| {
            if entry.kept && change.presence.is_some() {
                return Err(kept(&entry.name));
            }
            if let Some(folder) = archive_folder {
                if entry.provider == Provider::Gmail {
                    return Err(bad(
                        "Gmail archives by taking the inbox's label away: there is no archive \
                         folder to choose.",
                    ));
                }
                entry.archive_folder = folder;
            }
            if let Some(agents_do) = change.agents_do {
                reduced = agents_do < entry.agents_do;
                entry.agents_do = agents_do;
            }
            if let Some(name) = name {
                entry.name = name;
            }
            if let Some(display_name) = display_name {
                entry.display_name = display_name;
            }
            if let Some(signature) = signature {
                entry.signature = signature;
            }
            if let Some(colour) = change.colour {
                entry.colour = colour;
            }
            if let Some(presence) = change.presence {
                entry.presence = presence;
            }
            if let Some(on) = change.set_apart_secrets {
                entry.set_apart_secrets = on;
            }
            if let Some(on) = change.set_apart_confidential {
                entry.set_apart_confidential = on;
            }
            Ok(())
        })
        .await?;
    tracing::info!(account = %settings.id, "account's settings set");
    if reduced {
        cancel_agents_in(daemon, id).await;
    }
    account_now(daemon, id).await
}

/// `set_apart_senders`: the whole list, each an address or `@domain`,
/// lower case, once.
pub(crate) async fn set_apart_senders(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    senders: Vec<String>,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    if senders.len() > MOST_SENDERS {
        return Err(bad(format!(
            "At most {MOST_SENDERS} senders are set apart in an account."
        )));
    }
    let mut list: Vec<String> = Vec::with_capacity(senders.len());
    for sender in senders {
        let sender = sender_of(&sender)?;
        if !list.contains(&sender) {
            list.push(sender);
        }
    }
    let settings = daemon
        .configure_account(id, |entry| {
            entry.set_apart_senders = list;
            Ok(())
        })
        .await?;
    tracing::info!(
        account = %settings.id,
        senders = settings.set_apart_senders.len(),
        "senders set apart"
    );
    account_now(daemon, id).await
}

/// `set_agents`: "Les agents (MCP)", in every account. Off is the kill
/// switch ("Tout couper"): every agent's record not yet sent is cancelled
/// too (triage.md, section 3), and every agent's draft the user did not
/// edit is discarded, as Supprimer does (writing.md, section 13).
pub(crate) async fn set_agents(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    on: bool,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    daemon
        .configure(|config| {
            config.agents.on = on;
            Ok(())
        })
        .await?;
    tracing::info!(on, "agents turned on or off");
    if !on {
        let who = who(peer);
        for writer in daemon.writers() {
            cut_off_agents(&writer, &who).await;
        }
    }
    let words = if on {
        "Agents are back on, in every account, as each account's settings allow."
    } else {
        "Agents are cut off, in every account: they read nothing until they are back on."
    };
    answer(DoneAnswer {
        words: words.to_owned(),
    })
}

/// `set_appearance`: "Apparence", the window's light or dark. Written to
/// the configuration; every window follows the `accounts` event that
/// taking it sends (window-reading.md, section 3).
pub(crate) async fn set_appearance(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    appearance: Appearance,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    daemon
        .configure(|config| {
            config.window.appearance = appearance;
            Ok(())
        })
        .await?;
    let words = match appearance {
        Appearance::Desktop => "The window is light or dark as the desktop is.",
        Appearance::Light => "The window is light.",
        Appearance::Dark => "The window is dark.",
    };
    answer(DoneAnswer {
        words: words.to_owned(),
    })
}

/// `add_spelling_word`: "Ajouter au dictionnaire" (gmail-misses.md 5.3),
/// one list for every account, written to the configuration; every
/// window follows the `accounts` event that taking it sends.
pub(crate) async fn add_spelling_word(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    word: &str,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    let word = word.trim();
    // A word: letters, an apostrophe or a hyphen inside; nothing a line
    // of the file or the checker would read otherwise.
    let one_word = !word.is_empty()
        && word.chars().count() <= 64
        && word
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-'));
    if !one_word {
        return Err(Problem::new(
            code::BAD_REQUEST,
            "The dictionary takes one word, letters only.",
        ));
    }
    daemon
        .configure(|config| {
            let words = &mut config.spelling.words;
            if !words.iter().any(|w| w == word) {
                words.push(word.to_owned());
                words.sort();
            }
            Ok(())
        })
        .await?;
    answer(DoneAnswer {
        words: "The word is in the dictionary.".to_owned(),
    })
}

async fn cut_off_agents(writer: &crate::writer::Writer, who: &Who) {
    let who = who.clone();
    match writer.run(move |store| store.cut_off_agents(&who)).await {
        Ok(Ok(cut)) => {
            // A discard of a draft on the server has its versions to move.
            if !cut.discarded.is_empty() {
                writer.outbox().ring();
            }
        }
        Ok(Err(e)) => tracing::error!(
            account = %writer.account(),
            error = %e,
            "cutting agents off"
        ),
        // Its store is closing: nothing of it is sent.
        Err(_) => {}
    }
}

/// A right taken back stops what it allowed: the account's agents'
/// records not yet sent are cancelled, as the kill switch does (triage.md,
/// section 3).
pub(crate) async fn cancel_agents_in(daemon: &Arc<Daemon>, id: &AccountId) {
    if let Ok((writer, _)) = daemon.writer(id) {
        cancel_agents(&writer).await;
    }
}

async fn cancel_agents(writer: &crate::writer::Writer) {
    match writer.run(|store| store.cancel_agents()).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => tracing::error!(
            account = %writer.account(),
            error = %e,
            "cancelling agents' records"
        ),
        // Its store is closing: nothing of it is sent.
        Err(_) => {}
    }
}

/// `allow_images`: the sender of `message` added to the account's
/// `images-from`, or taken out. Added only when the account's own server
/// says the mail's DMARC passes for its `From`, and the mail is not
/// suspect (CONT-07): a forged sender never gets a tracker in.
pub(crate) async fn allow_images(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    message: LocalId,
    on: bool,
) -> Result<Value, Problem> {
    only_the_user(peer, AGENTS_NO)?;
    let (settings, dir, _) = daemon.readable(id.as_str())?;
    let account = settings.id.clone();
    let trust = tokio::task::spawn_blocking(move || {
        Reader::open(&dir, &account)
            .map_err(|e| e.to_string())
            .and_then(|r| r.trust(message).map_err(|e| e.to_string()))
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|read| read)
    .map_err(|e| {
        tracing::error!(account = %settings.id, error = %e, "reading a message's sender");
        Problem::new(
            code::STORE_ERROR,
            format!("{}'s copy could not be read: {e}.", settings.name),
        )
    })?;
    let Some(trust) = trust else {
        return Err(Problem::new(
            code::NOT_FOUND,
            format!("There is no message {} in {}.", message.0, settings.name),
        ));
    };
    let Some(sender) = trust.from.as_deref().map(str::to_lowercase) else {
        return Err(Problem::new(
            code::IMAGES_REFUSED,
            "This mail names no sender: its images are shown for it alone.",
        ));
    };
    if on {
        let proven = trust
            .auth
            .as_ref()
            .is_some_and(owl_facts::Auth::dmarc_passes);
        if !proven || trust.suspect() {
            tracing::info!(account = %settings.id, "images always: refused, the sender unproven");
            return Err(Problem::new(
                code::IMAGES_REFUSED,
                format!(
                    "{}'s server does not confirm that this mail comes from {sender}: its images \
                     are shown for this mail only.",
                    settings.name
                ),
            ));
        }
    }
    daemon
        .configure_account(id, |entry| {
            if on {
                if !entry.images_from.iter().any(|s| same_identity(s, &sender)) {
                    if entry.images_from.len() >= MOST_IMAGES_FROM {
                        return Err(bad(format!(
                            "At most {MOST_IMAGES_FROM} senders have their images always shown."
                        )));
                    }
                    entry.images_from.push(sender.clone());
                }
            } else {
                entry.images_from.retain(|s| !same_identity(s, &sender));
            }
            Ok(())
        })
        .await?;
    tracing::info!(account = %settings.id, on, "images always shown for a sender, or no more");
    account_now(daemon, id).await
}

/// The account as the user's programs see it now: the sheet's values.
pub(crate) async fn account_now(daemon: &Arc<Daemon>, id: &AccountId) -> Result<Value, Problem> {
    let all = crate::reading::accounts(daemon, None).await;
    let found: Option<AccountRights> = all.accounts.into_iter().find(|a| &a.id == id);
    match found {
        Some(account) => answer(account),
        None => Err(no_such_account(id.as_str())),
    }
}

/// A name the user typed: trimmed, one line, not empty, not too long.
pub(crate) fn account_name(name: &str) -> Result<String, Problem> {
    let name = name.trim();
    if name.is_empty() || name.contains(['\n', '\r']) {
        return Err(bad("An account needs a name, on one line."));
    }
    if name.chars().count() > LONGEST_NAME {
        return Err(bad(format!(
            "An account's name has at most {LONGEST_NAME} characters."
        )));
    }
    Ok(name.to_owned())
}

/// An archive folder the user named: trimmed, one line, not the inbox,
/// nor a role's attribute (`\Trash`); empty for the one found.
fn folder_name(name: &str) -> Result<String, Problem> {
    let name = name.trim();
    if name.chars().any(char::is_control) || name.starts_with('\\') {
        return Err(bad("An archive folder's name is one line of plain text."));
    }
    if name.eq_ignore_ascii_case("INBOX") {
        return Err(bad("The archive folder cannot be the inbox."));
    }
    if name.chars().count() > LONGEST_NAME * 2 {
        return Err(bad(format!(
            "An archive folder's name has at most {} characters.",
            LONGEST_NAME * 2
        )));
    }
    Ok(name.to_owned())
}

/// The name beside the account's address in mail sent: one line, or
/// empty for the address alone.
fn display_name(name: &str) -> Result<String, Problem> {
    let name = name.trim();
    if name.chars().any(char::is_control) {
        return Err(bad("The name shown is one line of plain text."));
    }
    if name.chars().count() > LONGEST_NAME {
        return Err(bad(format!(
            "The name shown has at most {LONGEST_NAME} characters."
        )));
    }
    Ok(name.to_owned())
}

/// The signature as kept: plain text, its lines' trailing blanks and the
/// blank lines around it dropped, `-- ` above it left to the composer.
fn signature(typed: &str) -> Result<String, Problem> {
    let mut lines: Vec<&str> = typed.lines().map(str::trim_end).collect();
    let blank_edges = |lines: &mut Vec<&str>| {
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        let first = lines.iter().take_while(|l| l.trim().is_empty()).count();
        lines.drain(..first);
    };
    blank_edges(&mut lines);
    // The separator is the composer's: typed too, the mail would hold two.
    if lines.first().is_some_and(|l| l.trim() == "--") {
        lines.remove(0);
        blank_edges(&mut lines);
    }
    let signature = lines.join("\n");
    if signature
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(bad("A signature is plain text."));
    }
    if signature.lines().count() > SIGNATURE_LINES {
        return Err(bad(format!(
            "A signature has at most {SIGNATURE_LINES} lines."
        )));
    }
    if signature.chars().count() > SIGNATURE_CHARS {
        return Err(bad(format!(
            "A signature has at most {SIGNATURE_CHARS} characters."
        )));
    }
    Ok(signature.to_owned())
}

/// A sender as the list keeps it: an address, or `@domain`, lower case.
fn sender_of(typed: &str) -> Result<String, Problem> {
    let sender = typed.trim().to_lowercase();
    let well_formed = match sender.split_once('@') {
        Some((local, domain)) => {
            !domain.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !domain.contains('@')
                && !local.contains(char::is_whitespace)
                && !domain.contains(char::is_whitespace)
                && !sender.chars().any(char::is_control)
        }
        None => false,
    };
    if well_formed {
        Ok(sender)
    } else {
        Err(bad(format!(
            "\"{}\" is neither an address nor @ and a domain (@example.com).",
            typed.trim()
        )))
    }
}

fn bad(words: impl Into<String>) -> Problem {
    Problem::new(code::BAD_SETTING, words)
}

fn kept(name: &str) -> Problem {
    Problem::new(
        code::KEPT,
        format!("{name} is a kept copy: it is never connected. Reconnect it first."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senders_are_addresses_or_domains() {
        assert_eq!(sender_of(" Ada@Example.COM ").unwrap(), "ada@example.com");
        assert_eq!(sender_of("@example.com").unwrap(), "@example.com");
        for wrong in [
            "example.com",
            "@",
            "ada@",
            "ada@example",
            "a b@example.com",
            "@.com",
        ] {
            assert!(sender_of(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_signature_is_kept_without_its_separator_or_blank_edges() {
        assert_eq!(
            signature("-- \nAda  \n\nLovelace & Co\n\n").unwrap(),
            "Ada\n\nLovelace & Co"
        );
        assert_eq!(signature("--\r\n\nAda").unwrap(), "Ada");
        assert_eq!(signature("\n -- \n").unwrap(), "");
        assert_eq!(signature("Ada -- Lovelace").unwrap(), "Ada -- Lovelace");
        assert!(signature("Ada\u{7}").is_err());
        assert!(signature(&"Ada\n".repeat(SIGNATURE_LINES + 1)).is_err());
    }
}
