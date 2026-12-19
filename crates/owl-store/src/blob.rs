//! Raw messages as files named by the SHA-256 of their bytes, zstd level 3
//! (foundations.md, section 3, rules 1, 2 and 6). Ported from spike 10's
//! `put` and `write_blob`: the order and its fsyncs as they were proven,
//! with the files' modes, a tidy-up of the temporary file on failure, and
//! the hash checked on every read.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use owl_types::BlobHash;
use sha2::{Digest, Sha256};

use crate::faults::{Step, hook};

const LEVEL: i32 = 3;

pub fn hash_of(raw: &[u8]) -> BlobHash {
    BlobHash(Sha256::digest(raw).into())
}

/// `blobs/<first two hex>/<sha>.zst`.
pub(crate) fn path_of(blobs: &Path, hash: &str) -> PathBuf {
    blobs
        .join(hash.get(..2).unwrap_or("00"))
        .join(format!("{hash}.zst"))
}

/// The hash a blob's file name says, if it is one of ours.
pub(crate) fn hash_named(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?.strip_suffix(".zst")?;
    (name.len() == 64 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then_some(name)
}

pub(crate) fn make_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

pub(crate) fn fsync_dir(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

/// Writes `raw` durably at its place under `blobs`, through `tmp`: temp
/// file, fsync, rename, fsync of the folder. On failure the temporary
/// file is removed; a failure after the rename leaves a file no row names,
/// swept at the next start.
pub(crate) fn write(blobs: &Path, tmp_dir: &Path, hash: &str, raw: &[u8]) -> io::Result<()> {
    let tmp = tmp_dir.join(hash);
    let result = write_steps(blobs, &tmp, hash, raw);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_steps(blobs: &Path, tmp: &Path, hash: &str, raw: &[u8]) -> io::Result<()> {
    let z = zstd::encode_all(raw, LEVEL)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(tmp)?;
    hook(Step::TmpCreated)?;
    let (first, second) = z.split_at(z.len() / 2);
    file.write_all(first)?;
    hook(Step::HalfWritten)?;
    file.write_all(second)?;
    hook(Step::Written)?;
    file.sync_all()?;
    hook(Step::FileSynced)?;
    drop(file);
    let path = path_of(blobs, hash);
    let parent = path.parent().unwrap_or(blobs);
    if !parent.is_dir() {
        make_dir(parent)?;
        fsync_dir(blobs)?;
    }
    fs::rename(tmp, &path)?;
    hook(Step::Renamed)?;
    fsync_dir(parent)?;
    hook(Step::DirSynced)?;
    Ok(())
}

/// What a blob's file holds.
pub(crate) enum Read {
    Good(Vec<u8>),
    Missing,
    /// Not zstd, or not the bytes its name says.
    Altered,
}

pub(crate) fn read(blobs: &Path, hash: &str) -> io::Result<Read> {
    let z = match fs::read(path_of(blobs, hash)) {
        Ok(z) => z,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Read::Missing),
        Err(e) => return Err(e),
    };
    Ok(match zstd::decode_all(&z[..]) {
        Ok(raw) if hash_of(&raw).to_string() == hash => Read::Good(raw),
        _ => Read::Altered,
    })
}
