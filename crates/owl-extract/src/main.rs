//! hocus-owl-extract: reads one decoded attachment on its standard input
//! and writes its status, then its text, on its standard output
//! (`owl_extract`'s documentation). It trusts nothing it reads: its parent
//! limits it, it confines itself before reading a byte (owl-confine: a
//! root holding the time-zone database only, no socket) and says so on its first line, and it
//! refuses archives past the zip checks before reading an entry. Run by
//! the background process only.
//!
//! hocus-owl-extract --type MIME [--ext EXTENSION]
//! hocus-owl-extract --serve (parts in turn, `owl_extract::Worker`)

mod worker;

use std::io::{BufRead, Read, Write};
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
    if std::env::args().nth(1).as_deref() == Some(owl_confine::PROBE) {
        return owl_confine::probe(std::env::args().skip(2), READ_ONLY, Vec::new);
    }
    // Its arguments are its parent's, and checked before: the part is not
    // read until it is confined.
    let serving = std::env::args().nth(1).as_deref() == Some(owl_extract::SERVE);
    let hint = if serving { None } else { hint() };
    if !serving && hint.is_none() {
        eprintln!(
            "usage: hocus-owl-extract --type MIME [--ext EXTENSION]\n\nReads one attachment on \
             standard input and writes its text. Run by Hocus Owl's background process."
        );
        return ExitCode::from(2);
    }
    let layer = owl_confine::enter(READ_ONLY);
    if say_confined(layer).is_err() {
        return ExitCode::FAILURE;
    }
    let Some(hint) = hint else {
        return serve();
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
        read_part(&part, &hint)
    };
    let mut out = std::io::stdout().lock();
    let written = writeln!(out, "{word} {why}")
        .and_then(|()| match text {
            Some(text) => out.write_all(text.as_bytes()),
            None => Ok(()),
        })
        .and_then(|()| out.flush());
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// What the extractor reads besides its input: the system's time-zone
/// database, for an invitation's zones (gmail-misses.md section 6), in
/// the folders jiff looks in (its environment is empty: no `TZDIR`); a
/// folder the system does not have is left out. Every format it knows is
/// parsed from the bytes it is given (calamine, zip and quick-xml,
/// pdf-extract from memory), with no font or map read from disk.
const READ_ONLY: &[&str] = &[
    "/usr/share/zoneinfo",
    "/usr/share/lib/zoneinfo",
    "/etc/zoneinfo",
];

/// The first line, before any answer: what confines it.
fn say_confined(layer: owl_confine::Layer) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{} {}", owl_extract::CONFINED, layer.words())?;
    out.flush()
}

/// A part's status word, why, and text.
fn read_part(part: &[u8], hint: &Hint) -> (&'static str, String, Option<String>) {
    match worker::extract(part, hint) {
        Found::Text(text) => (status::TEXT, String::new(), Some(owl_extract::capped(text))),
        Found::Calendar(mut calendar) => {
            // The events first: the words are what gives way to the cap.
            calendar.text = owl_extract::capped_to(calendar.text, owl_extract::MAX_OUT / 2);
            // Said, for the parent's logs: with no database, a zone is
            // read from the calendar's own VTIMEZONE, or the time floats.
            let why = if jiff::tz::db().is_definitively_empty() {
                "no time-zone database".to_owned()
            } else {
                String::new()
            };
            match serde_json::to_string(&calendar) {
                Ok(json) if json.len() <= owl_extract::MAX_OUT => {
                    (status::CALENDAR, why, Some(json))
                }
                _ => (
                    status::TEXT,
                    "events too large".to_owned(),
                    Some(calendar.text),
                ),
            }
        }
        Found::NoText(why) => (status::NONE, why, None),
        Found::Bomb(why) => (status::BOMB, why, None),
    }
}

/// Serves parts in turn until its input ends (`owl_extract::Worker`): each
/// with its own CPU time, the soft limit moved past what the ones before
/// took, never past the hard limit its parent set.
fn serve() -> ExitCode {
    let allowance = cpu_soft_limit();
    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    loop {
        let mut line = Vec::new();
        match (&mut input).take(256).read_until(b'\n', &mut line) {
            Ok(0) => return ExitCode::SUCCESS,
            Ok(_) if line.last() == Some(&b'\n') => {}
            _ => return ExitCode::FAILURE,
        }
        let line = String::from_utf8_lossy(line.strip_suffix(b"\n").unwrap_or(&line)).into_owned();
        let mut fields = line.split(' ');
        let (Some(len), Some(mime_type), Some(ext)) = (
            fields.next().and_then(|l| l.parse::<usize>().ok()),
            fields.next(),
            fields.next(),
        ) else {
            return ExitCode::FAILURE;
        };
        if len > MAX_IN {
            return ExitCode::FAILURE;
        }
        let mut part = vec![0; len];
        if input.read_exact(&mut part).is_err() {
            return ExitCode::FAILURE;
        }
        let hint = Hint {
            mime_type: mime_type.to_owned(),
            extension: (ext != "-").then(|| ext.to_owned()),
        };
        if let Some(allowance) = allowance
            && !allow_cpu(allowance)
        {
            return ExitCode::FAILURE;
        }
        let (word, why, text) = read_part(&part, &hint);
        let text = text.unwrap_or_default();
        // One line, whatever a parser said.
        let why: String = why.replace('\n', " ").chars().take(200).collect();
        let written = writeln!(out, "{word} {} {why}", text.len())
            .and_then(|()| out.write_all(text.as_bytes()))
            .and_then(|()| out.flush());
        if written.is_err() {
            return ExitCode::FAILURE;
        }
    }
}

/// The CPU seconds each part may take: the soft limit the parent set.
fn cpu_soft_limit() -> Option<u64> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes the struct it is given, nothing else.
    let read = unsafe { libc::getrlimit(libc::RLIMIT_CPU, &mut limit) } == 0;
    (read && limit.rlim_cur != libc::RLIM_INFINITY).then_some(limit.rlim_cur)
}

/// The soft CPU limit moved to `allowance` seconds past what this process
/// took so far; false when the hard limit leaves no room (the parent
/// starts a fresh worker before that).
fn allow_cpu(allowance: u64) -> bool {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrusage and getrlimit write the structs they are given,
    // zeroed beforehand, nothing else.
    let usage = unsafe {
        if libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) != 0
            || libc::getrlimit(libc::RLIMIT_CPU, &mut limit) != 0
        {
            return false;
        }
        usage.assume_init()
    };
    // Whole seconds, rounded up: never less than the allowance.
    let used = (usage.ru_utime.tv_sec + usage.ru_stime.tv_sec + 1).max(0) as u64;
    let soft = used + allowance;
    if soft > limit.rlim_max {
        return false;
    }
    limit.rlim_cur = soft;
    // SAFETY: setrlimit reads the struct it is given, nothing else.
    unsafe { libc::setrlimit(libc::RLIMIT_CPU, &limit) == 0 }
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
