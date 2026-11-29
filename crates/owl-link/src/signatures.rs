//! An address's signature with an image or HTML (richer-writing.md
//! section 2): "Reprendre ta signature de Gmail" and keeping one. The
//! window's requests alone; agents never set a signature.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What the sanitizer took out, by kind, for the words ("Retiré :
/// 1 script, 1 formulaire, 2 images à distance").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureRemoved {
    #[serde(default)]
    pub scripts: usize,
    #[serde(default)]
    pub forms: usize,
    #[serde(default)]
    pub frames: usize,
    #[serde(default)]
    pub events: usize,
    #[serde(default)]
    pub styles: usize,
    #[serde(default)]
    pub metas: usize,
    #[serde(default)]
    pub links: usize,
    #[serde(default)]
    pub images: usize,
}

/// An `https` image a signature names: shown by its file and host, never
/// fetched before "La garder".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureRemote {
    pub url: String,
    pub name: String,
    pub host: String,
}

/// A block Gmail's page or app put in a mail sent from the address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundSignature {
    /// Cleaned; its images from the mail's own parts as `data:`, its
    /// remote ones left as named in `remote`.
    pub html: String,
    #[serde(default)]
    pub removed: SignatureRemoved,
    #[serde(default)]
    pub remote: Vec<SignatureRemote>,
    /// The mail's date, seconds since the epoch.
    pub date: i64,
    /// Its first recipient, as its To field names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The `skip` that asks for the next older different block ("Une
    /// autre").
    pub next: usize,
    /// What the plain part would carry.
    pub plain: String,
}

/// `find_gmail_signature`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmailSignatureAnswer {
    /// `None`: none among the mails looked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<FoundSignature>,
    /// How many of the newest mails Gmail sent from the address were
    /// looked at, at most ("parmi tes 200 derniers envoyés").
    pub looked_at: u32,
}

/// Where an image of a signature to keep comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureImageFrom {
    /// "Image…": a file the user chose, read by the background process
    /// as `draft_attach` reads one.
    Path { path: PathBuf },
    /// Bytes given in pieces (`signature_bytes`): an image the window
    /// fetched once on "La garder".
    Staged { staged: u64 },
}

/// An image the HTML names by `src`, with where its bytes are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureImageLine {
    pub src: String,
    #[serde(flatten)]
    pub from: SignatureImageFrom,
}

/// `set_signature`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureKeptAnswer {
    /// The plain-text version kept in the configuration: the text the
    /// plain part carries after `-- `.
    pub text: String,
    /// The images kept.
    pub images: usize,
}
