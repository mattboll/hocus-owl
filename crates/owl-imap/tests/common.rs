//! What the tests share: a server that plays a written conversation, and
//! a look at the bench's Dovecot that passes by no client of ours.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use owl_bench::{Dovecot, PASSWORD, SPECIAL_USE, USER};
use owl_imap::{Credentials, Server};

/// Long enough under load; a test that waits this long has failed.
pub const PATIENCE: Duration = Duration::from_secs(10);

pub fn bench_credentials() -> Credentials<'static> {
    Credentials::Password {
        user: USER,
        password: PASSWORD,
    }
}

pub fn server(addr: SocketAddr) -> Server {
    let mut server = Server::loopback(addr).expect("a loopback address");
    server.timeouts.connect = PATIENCE;
    server.timeouts.answer = PATIENCE;
    server
}

/// A server that plays one conversation of `tests/fixtures/x-gm/` (its
/// `SOURCE` says how they are written), to one client, and says how the
/// client strayed from it.
pub struct Transcript {
    addr: SocketAddr,
    thread: Option<JoinHandle<Result<(), String>>>,
}

impl Transcript {
    pub fn play(name: &str) -> Transcript {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/x-gm")
            .join(format!("{name}.txt"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let addr = listener.local_addr().expect("an address");
        let thread = std::thread::spawn(move || play(&listener, &text));
        Transcript {
            addr,
            thread: Some(thread),
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Waits for the conversation's end; fails the test if the client
    /// strayed.
    pub fn finish(mut self) {
        let thread = self.thread.take().expect("finished once");
        match thread.join() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => panic!("the client strayed from the conversation: {why}"),
            Err(_) => panic!("the conversation's server panicked"),
        }
    }
}

fn play(listener: &TcpListener, text: &str) -> Result<(), String> {
    let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    let mut tag = String::new();
    for line in text.lines() {
        if let Some(said) = line.strip_prefix("S: ") {
            let said = said
                .replace("$TAG", &tag)
                .replace("<CRLF>", "\r\n")
                .replace("<SP>", " ");
            writer
                .write_all(format!("{said}\r\n").as_bytes())
                .map_err(|e| format!("cannot say `{said}`: {e}"))?;
        } else if let Some(expected) = line.strip_prefix("C: ") {
            let mut heard = String::new();
            reader
                .read_line(&mut heard)
                .map_err(|e| format!("nothing came for `{expected}`: {e}"))?;
            let heard = heard.trim_end_matches(['\r', '\n']);
            match expected {
                "*" => {}
                "=" if heard.is_empty() => {}
                "=" => return Err(format!("`{heard}` for an empty line")),
                // A SASL response: no tag.
                _ if heard == expected => {}
                _ => {
                    let (t, rest) = heard
                        .split_once(' ')
                        .ok_or_else(|| format!("`{heard}` for `{expected}`"))?;
                    if !rest.starts_with(expected) && rest != expected {
                        return Err(format!("`{rest}` for `{expected}`"));
                    }
                    t.clone_into(&mut tag);
                }
            }
        }
    }
    // The end: the server closes, then waits for the client to.
    let _ = writer.shutdown(Shutdown::Write);
    let mut rest = Vec::new();
    let _ = reader.read_to_end(&mut rest);
    Ok(())
}

/// Every mailbox of the bench's Dovecot: its HIGHESTMODSEQ, and every
/// message's flags. Read past the proxy and past our client: `STATUS` on a
/// connection of its own, flags through `doveadm`.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub modseqs: BTreeMap<String, u64>,
    pub flags: BTreeMap<(String, u32), Vec<String>>,
}

pub fn mailboxes() -> Vec<&'static str> {
    let mut all = vec!["INBOX"];
    all.extend(SPECIAL_USE.iter().map(|(name, _)| *name));
    all
}

pub fn snapshot(dovecot: &Dovecot<'_>) -> Snapshot {
    let stream = TcpStream::connect(dovecot.addr()).expect("Dovecot");
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    let mut command = |tag: &str, text: &str| -> Vec<String> {
        writer
            .write_all(format!("{tag} {text}\r\n").as_bytes())
            .unwrap();
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("Dovecot answers");
            let done = line.starts_with(&format!("{tag} "));
            lines.push(line.trim_end().to_owned());
            if done {
                assert!(lines.last().unwrap().contains(" OK"), "{lines:?}");
                return lines;
            }
        }
    };
    // The greeting is read with the first answer.
    command("s0", "NOOP");
    command("s1", &format!("LOGIN {USER} {PASSWORD}"));
    let mut modseqs = BTreeMap::new();
    let mut flags = BTreeMap::new();
    for (i, mailbox) in mailboxes().into_iter().enumerate() {
        let lines = command(
            &format!("m{i}"),
            &format!("STATUS \"{mailbox}\" (HIGHESTMODSEQ)"),
        );
        let modseq = lines
            .iter()
            .find_map(|l| {
                let at = l.find("HIGHESTMODSEQ ")?;
                l[at + 14..].trim_end_matches(')').parse().ok()
            })
            .unwrap_or_else(|| panic!("no HIGHESTMODSEQ for {mailbox}: {lines:?}"));
        modseqs.insert(mailbox.to_owned(), modseq);
        for uid in dovecot.uids(mailbox) {
            let mut f = dovecot.flags(mailbox, uid).unwrap_or_default();
            f.sort();
            flags.insert((mailbox.to_owned(), uid), f);
        }
    }
    command("s2", "LOGOUT");
    Snapshot { modseqs, flags }
}
