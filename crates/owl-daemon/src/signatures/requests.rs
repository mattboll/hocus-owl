//! The window's requests for an address's signature (richer-writing.md
//! section 2): `find_gmail_signature`, `signature_bytes`, `set_signature`.
//!
//! What does not fit in the link's 1 MiB line (pasted HTML holding its
//! images, an image the window fetched) comes in 512 KiB pieces, as an
//! agent's file does; "Image…" names the chosen file's path, as
//! `draft_attach` does. Agents never reach any of it.

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use owl_link::{
    FoundSignature, GmailSignatureAnswer, Peer, Problem, SignatureImageFrom, SignatureImageLine,
    SignatureKeptAnswer, SignatureRemote, SignatureRemoved, Speaker, StagedAnswer, code,
};
use owl_sanitize::signature as clean;
use owl_sync::Storage;
use owl_types::AccountId;
use serde_json::Value;

use super::{Found, LOOKED_AT, MAX_IMAGES_BYTES, Refused};
use crate::daemon::{Daemon, answer};
use crate::drafts::{Given, PIECE};

/// The window's alone: agents and the command line never set a signature.
fn the_window(peer: &Peer) -> Result<(), Problem> {
    match peer.hello().speaker {
        Speaker::Window => Ok(()),
        Speaker::Cli | Speaker::Mcp { .. } => Err(Problem::new(
            code::NOT_ALLOWED,
            "A signature is the user's to set, in Hocus Owl's window.",
        )),
    }
}

fn bad(words: impl Into<String>) -> Problem {
    Problem::new(code::BAD_REQUEST, words)
}

/// The account's own address or one of its aliases', lower case.
fn own_address(settings: &owl_config::Account, address: &str) -> Result<String, Problem> {
    let address = address.trim().to_lowercase();
    let alias = settings
        .addresses
        .iter()
        .any(|a| a.address.eq_ignore_ascii_case(&address));
    if address != settings.address.trim().to_lowercase() && !alias {
        return Err(bad(format!(
            "{address} is not an address {} sends from.",
            settings.name
        )));
    }
    Ok(address)
}

fn removed(r: &clean::Removed) -> SignatureRemoved {
    SignatureRemoved {
        scripts: r.scripts,
        forms: r.forms,
        frames: r.frames,
        events: r.events,
        styles: r.styles,
        metas: r.metas,
        links: r.links,
        images: r.images,
    }
}

fn remote(r: clean::Remote) -> SignatureRemote {
    SignatureRemote {
        url: r.url,
        name: r.name,
        host: r.host,
    }
}

/// What an answer may hold of a found block, its images as `data:`
/// within: under the link's line, with room for the rest.
const MOST_SHOWN: usize = owl_link::MAX_LINE - 64 * 1024;

pub(crate) async fn find_gmail_signature(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    address: String,
    skip: usize,
) -> Result<Value, Problem> {
    the_window(peer)?;
    let (settings, dir, _) = daemon.readable(id.as_str())?;
    let address = own_address(&settings, &address)?;
    let account = settings.id.clone();
    let found = tokio::task::spawn_blocking(move || {
        let reader = owl_store::Reader::open(&dir, &account).map_err(|e| e.to_string())?;
        let sent = reader
            .sent_by_gmail(&address, LOOKED_AT)
            .map_err(|e| e.to_string())?;
        let mails = sent
            .into_iter()
            .filter_map(|(id, date)| reader.read_raw(id).ok().map(|raw| (raw, date)));
        Ok::<_, String>(super::find(mails, skip))
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|found| found)
    .map_err(|e| {
        tracing::error!(account = %settings.id, error = %e, "looking for Gmail's signature");
        Problem::new(
            code::STORE_ERROR,
            format!("{}'s copy could not be read: {e}.", settings.name),
        )
    })?;
    tracing::info!(
        account = %settings.id,
        found = found.is_some(),
        skip,
        "Gmail's signature looked for"
    );
    let found = found.map(shown).transpose()?;
    answer(GmailSignatureAnswer {
        found,
        looked_at: LOOKED_AT,
    })
}

fn shown(found: Found) -> Result<FoundSignature, Problem> {
    if found.html.len() > MOST_SHOWN {
        return Err(Problem::new(
            code::TOO_LARGE,
            "This signature's images weigh more than a signature's 1 MB.",
        ));
    }
    Ok(FoundSignature {
        plain: clean::plain(&found.html),
        removed: removed(&found.removed),
        remote: found.remote.into_iter().map(remote).collect(),
        html: found.html,
        date: found.date,
        to: found.to,
        next: found.next,
    })
}

pub(crate) async fn signature_bytes(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    staged: Option<u64>,
    piece: String,
    last: bool,
) -> Result<Value, Problem> {
    the_window(peer)?;
    daemon.writer(id)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(piece.as_bytes())
        .map_err(|_| bad("A signature's piece is not base64."))?;
    if bytes.len() > PIECE {
        return Err(bad("A signature's piece holds 512 KiB at most."));
    }
    let given = Given {
        name: "signature".to_owned(),
        mime_type: "application/octet-stream".to_owned(),
        number: staged,
        last,
        // Pasted HTML with its images inline: 1 MB of images in base64,
        // and the text around them.
        most: 2 * 1024 * 1024,
        too_large: "A signature weighs 1 MB at most with its images.",
    };
    let (staged, size) = daemon
        .staged
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .add(peer, id, given, &bytes)?;
    answer(StagedAnswer { staged, size })
}

pub(crate) async fn set_signature(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    address: String,
    html: Option<String>,
    html_staged: Option<u64>,
    images: Vec<SignatureImageLine>,
) -> Result<Value, Problem> {
    the_window(peer)?;
    let (settings, _, _) = daemon.readable(id.as_str())?;
    let address = own_address(&settings, &address)?;
    let (writer, allowed) = daemon.writer(id)?;
    let taken = |staged: u64| {
        daemon
            .staged
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(peer, id, staged)
            .map(|(_, _, bytes)| bytes)
            .ok_or_else(|| bad(format!("No piece {staged} was given whole: give it again.")))
    };
    let html = match (html, html_staged) {
        (Some(html), None) => Some(html),
        (None, Some(staged)) => Some(
            String::from_utf8(taken(staged)?).map_err(|_| bad("A signature's HTML is UTF-8."))?,
        ),
        (None, None) => None,
        (Some(_), Some(_)) => return Err(bad("Give html or html_staged, not both.")),
    };
    let mut given: Vec<(String, Given2)> = Vec::new();
    for image in images {
        let from = match image.from {
            SignatureImageFrom::Path { path } => Given2::Path(path),
            SignatureImageFrom::Staged { staged } => Given2::Bytes(taken(staged)?),
        };
        given.push((image.src, from));
    }
    let name = allowed.name.clone();
    let at = address.clone();
    let kept = writer
        .run(move |store| {
            let dir = super::dir(store.dir(), &at);
            let Some(html) = html else {
                super::forget(&dir).map_err(|e| Refused::Disk(e.to_string()))?;
                return Ok((None, 0));
            };
            let cleaned = clean::clean(&html).map_err(|_| Refused::TooLong {
                chars: html.chars().count(),
            })?;
            let mut fetched = Vec::with_capacity(given.len());
            for (src, from) in given {
                let bytes = match from {
                    Given2::Bytes(bytes) => bytes,
                    Given2::Path(path) => read_image(&path)?,
                };
                fetched.push((src, bytes));
            }
            let images = clean::image_sources(&cleaned.html).len();
            let plain = super::keep(&dir, &cleaned.html, &fetched)?;
            Ok::<_, Refused>((Some(plain), images))
        })
        .await
        .map_err(|_| Problem::new(code::STORE_ERROR, format!("{name} is stopping.")))?
        .map_err(|r| refused(&r))?;
    let (plain, images) = kept;
    let text = match plain {
        Some(plain) => {
            daemon
                .configure_account(id, |entry| {
                    match entry
                        .addresses
                        .iter_mut()
                        .find(|a| a.address.eq_ignore_ascii_case(&address))
                    {
                        Some(alias) => alias.signature = plain.clone(),
                        None => entry.signature = plain.clone(),
                    }
                    Ok(())
                })
                .await?;
            plain
        }
        None => crate::drafts::plain_signature(daemon, id)
            .of(&address)
            .to_owned(),
    };
    answer(SignatureKeptAnswer { text, images })
}

enum Given2 {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

/// "Image…"'s file: a regular file of at most a signature's 1 MB, read
/// on the store's thread (off the event loop). Never its path in logs.
fn read_image(path: &std::path::Path) -> Result<Vec<u8>, Refused> {
    let meta = std::fs::metadata(path).map_err(|e| Refused::Disk(e.to_string()))?;
    if !meta.is_file() {
        return Err(Refused::Disk("not a file".to_owned()));
    }
    if meta.len() > MAX_IMAGES_BYTES as u64 {
        return Err(Refused::TooHeavy {
            bytes: meta.len() as usize,
        });
    }
    std::fs::read(path).map_err(|e| Refused::Disk(e.to_string()))
}

/// A refusal in the window's words (it says them in its own language
/// from the code and the numbers; these are the English ones).
fn refused(r: &Refused) -> Problem {
    match r {
        Refused::TooLong { chars } => Problem::new(
            code::TOO_LARGE,
            format!(
                "A signature holds {} characters at most; this one {chars}.",
                clean::MAX_HTML
            ),
        ),
        Refused::TooManyImages { count } => Problem::new(
            code::TOO_LARGE,
            format!(
                "A signature holds {} images at most; this one {count}.",
                super::MAX_IMAGES
            ),
        ),
        Refused::TooHeavy { bytes } => Problem::new(
            code::TOO_LARGE,
            format!(
                "A signature's images weigh 1 MB at most together; these {:.1} MB.",
                *bytes as f64 / 1_000_000.0
            ),
        ),
        Refused::NotAnImage { index } => Problem::new(
            code::BAD_FILE,
            format!("Image {} is not a PNG, JPEG or GIF.", index + 1),
        ),
        Refused::Disk(e) => {
            tracing::error!(error = %e, "keeping a signature");
            Problem::new(
                code::STORE_ERROR,
                "The signature could not be kept on disk.",
            )
        }
    }
}
