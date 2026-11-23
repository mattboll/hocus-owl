//! What the tests share: a server that plays a written conversation, and
//! the bench's credentials.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use owl_bench::{PASSWORD, USER};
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

/// A server that plays one conversation of `tests/fixtures/` (each
/// folder's `SOURCE` says how they are written), to one client, and says
/// how the client strayed from it, and what it wrote after its end.
pub struct Transcript {
    addr: SocketAddr,
    thread: Option<JoinHandle<Result<Vec<u8>, String>>>,
}

impl Transcript {
    /// `name`: the folder and the file, without `.txt` (`x-gm/crowded`).
    pub fn play(name: &str) -> Transcript {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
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

    /// Waits for the conversation's end, and the client's: fails the test
    /// if the client strayed. Gives every byte the client wrote after the
    /// conversation's end, as the server read them.
    pub fn finish(mut self) -> Vec<u8> {
        let thread = self.thread.take().expect("finished once");
        match thread.join() {
            Ok(Ok(rest)) => rest,
            Ok(Err(why)) => panic!("the client strayed from the conversation: {why}"),
            Err(_) => panic!("the conversation's server panicked"),
        }
    }
}

fn play(listener: &TcpListener, text: &str) -> Result<Vec<u8>, String> {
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
    Ok(rest)
}
