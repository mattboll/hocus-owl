//! Spikes 6, 7, 8, 12: a minimal IMAP client written for the spikes (raw,
//! so the transcripts show exactly what Gmail says), GNOME Online Accounts'
//! token for the test account, and redaction of the test account's address.
//! Throwaway code.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// The test account's address, from the environment only: it is never
/// written in the repository.
pub fn test_account() -> Option<String> {
    std::env::var("OWL_TEST_ACCOUNT").ok().filter(|s| !s.is_empty())
}

/// Every transcript and log line goes through this before it is printed.
pub fn redact(s: &str) -> String {
    let mut out = s.to_string();
    if let Some(a) = test_account() {
        out = out.replace(&a, "test-account@example");
        if let Some(local) = a.split('@').next() {
            // Gmail ignores dots: redact both spellings.
            for l in [local.to_string(), local.replace('.', "")] {
                if l.len() > 3 {
                    out = out.replace(&format!("{l}@gmail.com"), "test-account@example");
                    out = out.replace(&l, "test-account");
                }
            }
        }
    }
    out
}

pub enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(s) => s,
            Stream::Tls(s) => s.get_ref(),
        }
    }
}

impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(b),
            Stream::Tls(s) => s.read(b),
        }
    }
}
impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(b),
            Stream::Tls(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

pub fn tls_config() -> Arc<rustls::ClientConfig> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.into(),
    };
    Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("protocols")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// One untagged or tagged response, with its literals inlined.
#[derive(Debug, Clone)]
pub struct Line {
    pub raw: Vec<u8>,
    pub at: Instant,
}
impl Line {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.raw).into_owned()
    }
}

pub struct Imap {
    r: BufReader<Stream>,
    n: u32,
    /// Redacted transcript: "C: …" and "S: …", literals summarised.
    pub log: Vec<String>,
    pub keep_log: bool,
}

fn literal_len(line: &[u8]) -> Option<usize> {
    let t = line.strip_suffix(b"\r\n").unwrap_or(line);
    let t = t.strip_suffix(b"}")?;
    let open = t.iter().rposition(|&c| c == b'{')?;
    let num = &t[open + 1..];
    let num = num.strip_suffix(b"+").unwrap_or(num);
    std::str::from_utf8(num).ok()?.parse().ok()
}

impl Imap {
    pub fn connect_tls(host: &str, port: u16) -> Res<Imap> {
        let tcp = TcpStream::connect((host, port))?;
        tcp.set_nodelay(true)?;
        let conn = rustls::ClientConnection::new(tls_config(), host.to_string().try_into()?)?;
        let s = Stream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp)));
        Self::greet(s)
    }
    pub fn connect_plain(host: &str, port: u16) -> Res<Imap> {
        let tcp = TcpStream::connect((host, port))?;
        tcp.set_nodelay(true)?;
        Self::greet(Stream::Plain(tcp))
    }
    fn greet(s: Stream) -> Res<Imap> {
        let mut i = Imap { r: BufReader::with_capacity(1 << 16, s), n: 0, log: vec![], keep_log: true };
        let g = i.read_line()?;
        i.note("S", &g.text());
        Ok(i)
    }
    fn note(&mut self, who: &str, s: &str) {
        if self.keep_log {
            self.log.push(format!("{who}: {}", redact(s.trim_end())));
        }
    }
    pub fn set_timeout(&self, d: Option<Duration>) -> Res<()> {
        self.r.get_ref().tcp().set_read_timeout(d)?;
        Ok(())
    }

    /// One logical line, its literals read in.
    pub fn read_line(&mut self) -> io::Result<Line> {
        let mut raw = Vec::new();
        loop {
            let mut part = Vec::new();
            let n = self.r.read_until(b'\n', &mut part)?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "server closed"));
            }
            raw.extend_from_slice(&part);
            match literal_len(&part) {
                Some(len) => {
                    let mut lit = vec![0u8; len];
                    self.r.read_exact(&mut lit)?;
                    raw.extend_from_slice(&lit);
                }
                None => break,
            }
        }
        Ok(Line { raw, at: Instant::now() })
    }

    fn summary(l: &Line) -> String {
        // Literals over 200 bytes are summarised in the transcript.
        let t = l.text();
        if t.len() > 400 { format!("{} … ({} bytes)", &t[..t.char_indices().nth(200).map(|x| x.0).unwrap_or(t.len())], t.len()) } else { t }
    }

    fn next_tag(&mut self) -> String {
        self.n += 1;
        format!("a{}", self.n)
    }

    /// Sends a command; returns the untagged lines and the tagged one.
    pub fn cmd(&mut self, c: &str) -> Res<(Vec<Line>, Line)> {
        let tag = self.next_tag();
        let shown = if c.starts_with("AUTHENTICATE") { "AUTHENTICATE XOAUTH2 <redacted>".to_string() } else if c.starts_with("LOGIN") { "LOGIN <redacted>".into() } else { c.to_string() };
        self.note("C", &format!("{tag} {shown}"));
        self.r.get_mut().write_all(format!("{tag} {c}\r\n").as_bytes())?;
        self.r.get_mut().flush()?;
        self.collect(&tag)
    }

    fn collect(&mut self, tag: &str) -> Res<(Vec<Line>, Line)> {
        let mut un = vec![];
        loop {
            let l = self.read_line()?;
            let t = l.text();
            let s = Self::summary(&l);
            self.note("S", &s);
            if t.starts_with(&format!("{tag} ")) {
                return Ok((un, l));
            }
            if t.starts_with('+') {
                // a SASL error challenge: answer with an empty line
                self.r.get_mut().write_all(b"\r\n")?;
                self.r.get_mut().flush()?;
                continue;
            }
            un.push(l);
        }
    }

    pub fn ok(&mut self, c: &str) -> Res<Vec<Line>> {
        let (u, t) = self.cmd(c)?;
        let tt = t.text();
        let rest = tt.split_once(' ').map(|x| x.1).unwrap_or("");
        if !rest.starts_with("OK") {
            return Err(format!("{c:.60} -> {}", redact(tt.trim())).into());
        }
        Ok(u)
    }

    pub fn login(&mut self, user: &str, pass: &str) -> Res<()> {
        self.ok(&format!("LOGIN \"{user}\" \"{pass}\""))?;
        Ok(())
    }

    pub fn xoauth2(&mut self, user: &str, token: &str) -> Res<()> {
        use base64::Engine;
        let s = format!("user={user}\x01auth=Bearer {token}\x01\x01");
        let b = base64::engine::general_purpose::STANDARD.encode(s);
        self.ok(&format!("AUTHENTICATE XOAUTH2 {b}"))?;
        Ok(())
    }

    /// APPEND with a synchronising literal.
    pub fn append(&mut self, mailbox: &str, flags: &str, data: &[u8]) -> Res<Line> {
        let tag = self.next_tag();
        self.note("C", &format!("{tag} APPEND {mailbox} ({flags}) {{{}}}", data.len()));
        self.r.get_mut().write_all(format!("{tag} APPEND \"{mailbox}\" ({flags}) {{{}}}\r\n", data.len()).as_bytes())?;
        self.r.get_mut().flush()?;
        let cont = self.read_line()?;
        if !cont.text().starts_with('+') {
            return Err(format!("APPEND refused: {}", redact(&cont.text())).into());
        }
        self.r.get_mut().write_all(data)?;
        self.r.get_mut().write_all(b"\r\n")?;
        self.r.get_mut().flush()?;
        let (_, t) = self.collect(&tag)?;
        if !t.text().contains(" OK") {
            return Err(format!("APPEND: {}", redact(&t.text())).into());
        }
        Ok(t)
    }

    /// Enters IDLE; returns once the server says something (or the timeout
    /// passes), then leaves IDLE. The lines it said, and when.
    pub fn idle_once(&mut self, max: Duration) -> Res<Vec<Line>> {
        let tag = self.next_tag();
        self.note("C", &format!("{tag} IDLE"));
        self.r.get_mut().write_all(format!("{tag} IDLE\r\n").as_bytes())?;
        self.r.get_mut().flush()?;
        let c = self.read_line()?;
        self.note("S", &c.text());
        if !c.text().starts_with('+') {
            return Err(format!("IDLE refused: {}", c.text()).into());
        }
        self.set_timeout(Some(max))?;
        let mut got = vec![];
        match self.read_line() {
            Ok(l) => {
                self.note("S", &Self::summary(&l));
                got.push(l);
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        self.set_timeout(Some(Duration::from_secs(60)))?;
        self.note("C", "DONE");
        self.r.get_mut().write_all(b"DONE\r\n")?;
        self.r.get_mut().flush()?;
        let (u, _) = self.collect(&tag)?;
        got.extend(u);
        self.set_timeout(None)?;
        Ok(got)
    }
}

/// Gmail through GNOME Online Accounts: the test account's object only.
pub mod goa {
    use super::Res;
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue};

    const DEST: &str = "org.gnome.OnlineAccounts";

    pub struct Account {
        pub path: OwnedObjectPath,
        pub mail_enabled: bool,
        pub imap_host: Option<String>,
    }

    fn s(v: &OwnedValue) -> Option<String> {
        String::try_from(v.try_clone().ok()?).ok()
    }

    /// The GOA object whose identity is the test account; nothing else is
    /// kept or printed.
    pub fn find(conn: &zbus::blocking::Connection, identity: &str) -> Res<Option<Account>> {
        let om = zbus::blocking::fdo::ObjectManagerProxy::builder(conn)
            .destination(DEST)?
            .path("/org/gnome/OnlineAccounts")?
            .build()?;
        let objs: HashMap<OwnedObjectPath, HashMap<_, HashMap<String, OwnedValue>>> = om.get_managed_objects()?.into_iter().map(|(p, i)| (p, i.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<HashMap<String, _>>())).collect();
        for (path, ifaces) in objs {
            let Some(acc) = ifaces.get("org.gnome.OnlineAccounts.Account") else { continue };
            // Gmail ignores dots in the local part.
            let norm = |x: &str| x.to_ascii_lowercase().replace('.', "").replace("@gmailcom", "@gmail.com");
            if acc.get("Identity").and_then(s).map(|x| norm(&x)) != Some(norm(identity)) {
                continue;
            }
            let disabled = acc.get("MailDisabled").and_then(|v| bool::try_from(v.try_clone().ok()?).ok()).unwrap_or(true);
            let mail = ifaces.get("org.gnome.OnlineAccounts.Mail");
            return Ok(Some(Account {
                path,
                mail_enabled: !disabled && mail.is_some(),
                imap_host: mail.and_then(|m| m.get("ImapHost")).and_then(s),
            }));
        }
        Ok(None)
    }

    /// An access token for the account; never printed nor stored.
    pub fn token(conn: &zbus::blocking::Connection, path: &OwnedObjectPath) -> Res<(String, i32)> {
        let m = conn.call_method(Some(DEST), path.as_str(), Some("org.gnome.OnlineAccounts.OAuth2Based"), "GetAccessToken", &())?;
        let (t, exp): (String, i32) = m.body().deserialize()?;
        Ok((t, exp))
    }

    /// Connects to Gmail's IMAP with the test account's GOA token.
    pub fn imap() -> Res<super::Imap> {
        let id = super::test_account().ok_or("OWL_TEST_ACCOUNT is not set")?;
        let conn = zbus::blocking::Connection::session()?;
        let acc = find(&conn, &id)?.ok_or("the test account is not in GNOME Online Accounts")?;
        if !acc.mail_enabled {
            return Err("the test account's Mail is off in GNOME Online Accounts".into());
        }
        let (tok, _) = token(&conn, &acc.path)?;
        let mut i = super::Imap::connect_tls(acc.imap_host.as_deref().unwrap_or("imap.gmail.com"), 993)?;
        i.xoauth2(&id, &tok)?;
        Ok(i)
    }
}

/// Extracts `UID n` and other `KEY value` pairs of a FETCH line, crudely.
pub fn fetch_field(line: &str, key: &str) -> Option<String> {
    let i = line.find(&format!("{key} "))?;
    let rest = &line[i + key.len() + 1..];
    if rest.starts_with('(') {
        let mut depth = 0;
        for (j, c) in rest.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(rest[..=j].to_string());
                    }
                }
                _ => {}
            }
        }
        None
    } else {
        Some(rest.split([' ', ')']).next()?.to_string())
    }
}

pub fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(b))
}

/// The mailbox with this special-use flag (`\All`, `\Drafts`, `\Sent`…):
/// Gmail's names depend on the account's language.
pub fn special(imap: &mut Imap, flag: &str) -> Res<String> {
    for l in imap.ok("LIST \"\" \"*\"")? {
        let t = l.text();
        if t.contains(flag) {
            if let Some(q) = t.trim_end().rsplit_once(" \"") {
                return Ok(q.1.trim_end_matches('"').to_string());
            }
        }
    }
    Err(format!("no {flag} mailbox").into())
}

/// SMTP through GOA's token (XOAUTH2), to the test account itself.
pub fn send_to_self(subject: &str, body: &str) -> Res<()> {
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};
    use lettre::{Message, SmtpTransport, Transport};
    let id = test_account().ok_or("OWL_TEST_ACCOUNT")?;
    let conn = zbus::blocking::Connection::session()?;
    let acc = goa::find(&conn, &id)?.ok_or("not in GOA")?;
    let (tok, _) = goa::token(&conn, &acc.path)?;
    let m = Message::builder().from(id.parse()?).to(id.parse()?).subject(subject).body(body.to_string())?;
    let t = SmtpTransport::relay("smtp.gmail.com")?
        .credentials(Credentials::new(id.clone(), tok))
        .authentication(vec![Mechanism::Xoauth2])
        .build();
    t.send(&m)?;
    Ok(())
}
