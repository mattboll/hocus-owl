//! Where an address's signature with an image or HTML is kept, and its
//! reading (richer-writing.md section 2.1). The background process writes
//! it; the window reads it for the composer's block and the settings'
//! preview, as it reads the rest of the store.

use std::fs;
use std::path::{Path, PathBuf};

/// The kept HTML's file name, beside its images.
pub const SIGNATURE_HTML: &str = "signature.html";

/// The account folder's `signatures/<address>/`.
pub fn signature_dir(account_dir: &Path, address: &str) -> PathBuf {
    account_dir
        .join("signatures")
        .join(address.trim().to_lowercase().replace(['/', '\\'], "_"))
}

/// A signature as kept: its HTML, whose images are `cid:<file>`, and
/// each image's file name and bytes, in the order the HTML names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptSignature {
    pub html: String,
    pub images: Vec<(String, Vec<u8>)>,
}

/// The signature kept in `dir`, `None` when the address has only text;
/// `sources` gives the HTML's image sources (owl-sanitize's). An image
/// whose file is gone is left out.
pub fn read_signature(dir: &Path, sources: &dyn Fn(&str) -> Vec<String>) -> Option<KeptSignature> {
    let html = fs::read_to_string(dir.join(SIGNATURE_HTML)).ok()?;
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    for src in sources(&html) {
        let Some(file) = src.strip_prefix("cid:") else {
            continue;
        };
        // Our own names only: a hash and an extension, nothing to climb.
        if file.contains(['/', '\\'])
            || file.starts_with('.')
            || images.iter().any(|(f, _)| f == file)
        {
            continue;
        }
        if let Ok(bytes) = fs::read(dir.join(file)) {
            images.push((file.to_owned(), bytes));
        }
    }
    Some(KeptSignature { html, images })
}
