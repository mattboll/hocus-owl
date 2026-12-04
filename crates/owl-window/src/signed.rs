//! An address's signature as the window handles it (richer-writing.md
//! section 2): read from the account's folder for the composer's block
//! and the settings' preview, made ready for the reader, and handed to
//! the background process, the one writer, to keep. Its words never go
//! to a log (section 2.7).

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use owl_link::{Client, Problem, SignatureImageFrom, SignatureImageLine, SignatureKeptAnswer};
use owl_sanitize::signature as clean;
use owl_store::KeptSignature;
use owl_types::AccountId;

/// A piece given to `signature_bytes`, before base64: under its 512 KiB.
const PIECE: usize = 384 * 1024;
/// The HTML one line carries; longer, it goes in pieces.
const LINE_HTML: usize = 256 * 1024;

/// The signature kept for `address` in the account's folder, `None` for
/// a text one. Reads the disk: off the event loop.
pub fn read_kept(store_dir: &Path, address: &str) -> Option<KeptSignature> {
    owl_store::read_signature(
        &owl_store::signature_dir(store_dir, address),
        &clean::image_sources,
    )
}

/// [`read_kept`] on a blocking thread.
pub async fn kept(store_dir: PathBuf, address: String) -> Option<Arc<KeptSignature>> {
    tokio::task::spawn_blocking(move || read_kept(&store_dir, &address))
        .await
        .ok()
        .flatten()
        .map(Arc::new)
}

/// A text signature as HTML, for the reader: its lines, escaped.
pub fn text_html(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(escape).collect();
    format!("<div>{}</div>", lines.join("<br>"))
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// What tells a drawing from another.
pub fn stamp(html: &str) -> u64 {
    let mut h = DefaultHasher::new();
    html.hash(&mut h);
    h.finish()
}

/// A kept signature for the reader: its HTML, its images by Content-ID.
pub fn drawn(kept: &KeptSignature) -> (String, Vec<(String, Vec<u8>)>) {
    (kept.html.clone(), kept.images.clone())
}

/// Where an image to keep comes from.
#[derive(Debug, Clone)]
pub enum Image {
    Bytes(Vec<u8>),
    /// "Image…"'s file, read by the background process.
    Path(PathBuf),
}

/// A signature to keep: its HTML, each image by the `src` it names.
#[derive(Debug, Clone)]
pub struct ToKeep {
    pub html: String,
    pub images: Vec<(String, Image)>,
}

/// `html` (cleaned) with its `data:` images, and its remote ones that
/// came (`fetched`, by URL), named `cid:`, their bytes beside: a line
/// carries the HTML short, and Gmail's 10,000 characters are counted on
/// the text, not on the images. A remote image that did not come is left
/// out, as its `alt` text.
pub fn to_keep(html: &str, fetched: &[(String, Vec<u8>)]) -> ToKeep {
    let images: RefCell<Vec<(String, String, Image)>> = RefCell::new(Vec::new());
    let out = clean::resolve(html, &|src| {
        if src.starts_with("cid:") {
            return Some(src.to_owned());
        }
        if let Some((_, name, _)) = images.borrow().iter().find(|(s, _, _)| s == src) {
            return Some(name.clone());
        }
        let bytes = match src.split_once(";base64,") {
            Some((_, data)) => STANDARD.decode(data.trim()).ok(),
            None => fetched
                .iter()
                .find(|(url, _)| url == src)
                .map(|(_, b)| b.clone()),
        }?;
        let mut images = images.borrow_mut();
        let name = format!("cid:image{}@hocus-owl", images.len() + 1);
        images.push((src.to_owned(), name.clone(), Image::Bytes(bytes)));
        Some(name)
    });
    ToKeep {
        html: out,
        images: images
            .into_inner()
            .into_iter()
            .map(|(_, name, image)| (name, image))
            .collect(),
    }
}

/// `address`'s signature kept as `keep` says, or back to text (`None`).
pub async fn keep(
    client: Arc<Client>,
    account: AccountId,
    address: String,
    keep: Option<ToKeep>,
) -> Result<SignatureKeptAnswer, Problem> {
    let Some(ToKeep { html, images }) = keep else {
        return client
            .set_signature(account, &address, None, None, Vec::new())
            .await
            .map_err(crate::words::problem);
    };
    let mut lines = Vec::with_capacity(images.len());
    for (src, image) in images {
        let from = match image {
            Image::Path(path) => SignatureImageFrom::Path { path },
            Image::Bytes(bytes) => SignatureImageFrom::Staged {
                staged: give(&client, &account, &bytes).await?,
            },
        };
        lines.push(SignatureImageLine { src, from });
    }
    let (inline, staged) = if html.len() > LINE_HTML {
        (None, Some(give(&client, &account, html.as_bytes()).await?))
    } else {
        (Some(html), None)
    };
    client
        .set_signature(account, &address, inline, staged, lines)
        .await
        .map_err(crate::words::problem)
}

/// `bytes` given in pieces; the number `set_signature` names them by.
async fn give(client: &Client, account: &AccountId, bytes: &[u8]) -> Result<u64, Problem> {
    let pieces: Vec<&[u8]> = if bytes.is_empty() {
        vec![bytes]
    } else {
        bytes.chunks(PIECE).collect()
    };
    let last = pieces.len();
    let mut staged = None;
    for (i, piece) in pieces.into_iter().enumerate() {
        let answer = client
            .signature_bytes(
                account.clone(),
                staged,
                STANDARD.encode(piece),
                i + 1 == last,
            )
            .await
            .map_err(crate::words::problem)?;
        staged = Some(answer.staged);
    }
    staged.ok_or_else(|| Problem::new(crate::words::LINK, "Nothing was given."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_and_fetched_images_become_cid_with_their_bytes() {
        let html = r#"<div>Alex</div><img src="data:image/png;base64,iVBORw0KGgo=" alt="Logo"><img src="https://cdn.example/a.png" alt="A"><img src="https://cdn.example/b.png" alt="B">"#;
        let cleaned = clean::clean(html).expect("short").html;
        let kept = to_keep(
            &cleaned,
            &[("https://cdn.example/a.png".to_owned(), vec![1, 2, 3])],
        );
        assert!(kept.html.contains("cid:image1@hocus-owl"));
        assert!(kept.html.contains("cid:image2@hocus-owl"));
        assert!(!kept.html.contains("data:"));
        assert!(!kept.html.contains("https://cdn.example"));
        assert_eq!(kept.images.len(), 2);
        assert!(matches!(&kept.images[1].1, Image::Bytes(b) if b == &vec![1, 2, 3]));
    }

    #[test]
    fn a_text_signature_is_escaped() {
        assert_eq!(
            text_html("A <b>\nB & C"),
            "<div>A &lt;b&gt;<br>B &amp; C</div>"
        );
    }
}
