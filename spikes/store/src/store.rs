//! Spike 10: raw messages as content-addressed files, rows in SQLite after
//! the file is durable (CONT-29). Every step of a write can be made to
//! crash (`OWL_CRASH_AT`) or fail with "no space left" (`OWL_FAIL_AT`), on
//! the message whose number is `OWL_FAULT_ON` (default: every message).

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const STEPS: &[&str] = &[
    "tmp-created",
    "half-written",
    "written",
    "file-synced",
    "renamed",
    "dir-synced",
    "in-transaction",
    "committed",
];

static PUT: AtomicU64 = AtomicU64::new(0);

fn hook(step: &str) -> io::Result<()> {
    let n = PUT.load(Ordering::Relaxed);
    let on = std::env::var("OWL_FAULT_ON").ok().and_then(|v| v.parse::<u64>().ok());
    if on.is_some_and(|k| k != n) {
        return Ok(());
    }
    if std::env::var("OWL_CRASH_AT").is_ok_and(|s| s == step) {
        // Exactly what kill -9 does, at exactly this point.
        unsafe { libc::raise(libc::SIGKILL) };
    }
    if std::env::var("OWL_FAIL_AT").is_ok_and(|s| s == step) {
        return Err(io::Error::from_raw_os_error(libc::ENOSPC));
    }
    Ok(())
}

pub struct Store {
    pub dir: PathBuf,
    pub db: Connection,
}

#[derive(Debug, Default)]
pub struct Check {
    pub rows: u64,
    pub blobs: u64,
    pub tmp_removed: u64,
    pub orphans_swept: u64,
    pub missing: u64,
    pub bad_hash: u64,
}

pub fn sha(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}

fn fsync_dir(p: &Path) -> io::Result<()> {
    File::open(p)?.sync_all()
}

fn sql(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}

impl Store {
    pub fn open(dir: &Path) -> io::Result<Store> {
        fs::create_dir_all(dir.join("blobs"))?;
        fs::create_dir_all(dir.join("tmp"))?;
        let db = Connection::open(dir.join("store.sqlite")).map_err(sql)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS messages(id INTEGER PRIMARY KEY, sha TEXT NOT NULL, size INTEGER, subject TEXT);
             CREATE TABLE IF NOT EXISTS attachments(msg INTEGER, name TEXT, status TEXT, chars INTEGER);
             CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(subject, body, att_text, tokenize='unicode61 remove_diacritics 2');",
        )
        .map_err(sql)?;
        Ok(Store { dir: dir.to_owned(), db })
    }

    pub fn blob_path(&self, sha: &str) -> PathBuf {
        self.dir.join("blobs").join(&sha[..2]).join(format!("{sha}.zst"))
    }

    /// Writes the raw bytes, durably, then the row. Returns the message id.
    pub fn put(&mut self, id: i64, raw: &[u8], subject: &str, body: &str) -> io::Result<()> {
        PUT.fetch_add(1, Ordering::Relaxed);
        let sha = sha(raw);
        let path = self.blob_path(&sha);
        if !path.exists() {
            let tmp = self.dir.join("tmp").join(format!("{sha}.{}", std::process::id()));
            if let Err(e) = self.write_blob(raw, &tmp, &path) {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        }
        let tx = self.db.transaction().map_err(sql)?;
        tx.execute("INSERT INTO messages(id, sha, size, subject) VALUES (?1, ?2, ?3, ?4)", params![id, sha, raw.len() as i64, subject])
            .map_err(sql)?;
        tx.execute("INSERT INTO fts(rowid, subject, body, att_text) VALUES (?1, ?2, ?3, '')", params![id, crate::text::fold(subject), crate::text::fold(body)])
            .map_err(sql)?;
        hook("in-transaction")?;
        tx.commit().map_err(sql)?;
        hook("committed")?;
        Ok(())
    }

    fn write_blob(&self, raw: &[u8], tmp: &Path, path: &Path) -> io::Result<()> {
        let z = zstd::encode_all(raw, 3)?;
        let mut f = File::create(tmp)?;
        hook("tmp-created")?;
        let half = z.len() / 2;
        f.write_all(&z[..half])?;
        hook("half-written")?;
        f.write_all(&z[half..])?;
        hook("written")?;
        f.sync_all()?;
        hook("file-synced")?;
        let parent = path.parent().expect("a blob has a parent");
        if !parent.exists() {
            fs::create_dir_all(parent)?;
            fsync_dir(&self.dir.join("blobs"))?;
        }
        fs::rename(tmp, path)?;
        hook("renamed")?;
        fsync_dir(parent)?;
        hook("dir-synced")?;
        Ok(())
    }

    /// What runs at start: leftovers of `tmp/` removed, every row's file
    /// checked against its hash, files no row names swept.
    pub fn recover(&self) -> io::Result<Check> {
        let mut c = Check::default();
        for e in fs::read_dir(self.dir.join("tmp"))? {
            fs::remove_file(e?.path())?;
            c.tmp_removed += 1;
        }
        let mut named = std::collections::HashSet::new();
        let mut st = self.db.prepare("SELECT sha FROM messages").map_err(sql)?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(sql)?;
        for s in rows {
            let s = s.map_err(sql)?;
            c.rows += 1;
            let p = self.blob_path(&s);
            match fs::read(&p) {
                Err(_) => c.missing += 1,
                Ok(z) => match zstd::decode_all(&z[..]) {
                    Ok(raw) if sha(&raw) == s => {}
                    _ => c.bad_hash += 1,
                },
            }
            named.insert(s);
        }
        for d in fs::read_dir(self.dir.join("blobs"))? {
            for e in fs::read_dir(d?.path())? {
                let p = e?.path();
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").trim_end_matches(".zst").to_owned();
                if named.contains(&name) {
                    c.blobs += 1;
                } else {
                    fs::remove_file(&p)?;
                    c.orphans_swept += 1;
                }
            }
        }
        Ok(c)
    }
}

/// A raw RFC 822 message for corpus message `m`, padded to `pad` extra bytes
/// of body when asked (to make big ones).
pub fn raw_of(m: &crate::corpus::Msg, pad: usize) -> Vec<u8> {
    let mut s = format!(
        "From: {} <{}>\r\nTo: <{}>\r\nSubject: {}\r\nMessage-ID: <{}@spike.example>\r\nDate: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}",
        m.from_name, m.from_addr, m.to, m.subject, m.id, m.date, m.body.replace('\n', "\r\n")
    );
    for i in 0..pad / 64 {
        s.push_str(&format!("\r\npadding line {i:08} ......................................"));
    }
    s.into_bytes()
}
