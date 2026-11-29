//! hocus-owl-extract: reads one decoded attachment on its standard input
//! and writes its status, then its text, on its standard output
//! (`owl_extract`'s documentation). It trusts nothing it reads: its parent
//! confines it, and it refuses archives past the zip checks before
//! reading an entry. Run by the background process only.
//!
//! hocus-owl-extract --type MIME [--ext EXTENSION]

mod worker;

use std::io::{Read, Write};
use std::process::ExitCode;

use owl_extract::{Hint, MAX_IN, status};

use crate::worker::Found;

/// The version every program of hocus-owl says: `OWL_VERSION` when the
/// build has it, else Cargo's (as `owl_link::VERSION`, which this program
/// does not link).
const VERSION: &str = match option_env!("OWL_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("hocus-owl-extract {VERSION}");
        return ExitCode::SUCCESS;
    }
    let Some(hint) = hint() else {
        eprintln!(
            "usage: hocus-owl-extract --type MIME [--ext EXTENSION]\n\nReads one attachment on \
             standard input and writes its text. Run by Hocus Owl's background process."
        );
        return ExitCode::from(2);
    };
    let mut part = Vec::new();
    let read = std::io::stdin()
        .lock()
        .take(MAX_IN as u64 + 1)
        .read_to_end(&mut part);
    let (word, why, text) = if read.is_err() {
        (status::NONE, "unreadable input".to_owned(), None)
    } else if part.len() > MAX_IN {
        (status::TOO_LARGE, String::new(), None)
    } else {
        match worker::extract(&part, &hint) {
            Found::Text(text) => (status::TEXT, String::new(), Some(text)),
            Found::NoText(why) => (status::NONE, why, None),
            Found::Bomb(why) => (status::BOMB, why, None),
        }
    };
    let mut out = std::io::stdout().lock();
    let written = writeln!(out, "{word} {why}")
        .and_then(|()| match text {
            Some(text) => out.write_all(owl_extract::capped(text).as_bytes()),
            None => Ok(()),
        })
        .and_then(|()| out.flush());
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn hint() -> Option<Hint> {
    let mut args = std::env::args().skip(1);
    let (mut mime_type, mut extension) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--type" => mime_type = Some(args.next()?),
            "--ext" => extension = Some(args.next()?),
            _ => return None,
        }
    }
    Some(Hint {
        mime_type: mime_type?,
        extension,
    })
}
