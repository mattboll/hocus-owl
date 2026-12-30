//! A raw IMAP connection to Gmail, and "the phone" on the Gmail test
//! account (copy.md section 13): what the product's client cannot send, for
//! the Gmail tests run on purpose only. The probes of Gmail's own answers,
//! and the phone's writes, the only ones the spec allows: a small mail
//! appended to INBOX, the test label set on it, and (triage.md section 14)
//! a mail archived while hocus-owl marks it read. Nothing here prints
//! Gmail's words that name the address, nor a token.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::{TEST_LABEL, base64_encode};

const HOST: &str = "imap.gmail.com";
const PORT: u16 = 993;
/// Gmail over the network, under load.
const PATIENCE: Duration = Duration::from_secs(60);

/// A raw IMAP connection to Gmail.
pub struct RawGmail {
    io: BufReader<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>,
    tags: u32,
}

impl RawGmail {
    pub async fn connect() -> RawGmail {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let tcp = tokio::time::timeout(PATIENCE, tokio::net::TcpStream::connect((HOST, PORT)))
            .await
            .expect("Gmail answers in time")
            .expect("Gmail reached");
        let name = rustls::pki_types::ServerName::try_from(HOST).unwrap();
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .expect("TLS with Gmail");
        let mut raw = RawGmail {
            io: BufReader::new(tls),
            tags: 0,
        };
        // Its words name our address on the network: not printed.
        let greeting = raw.line().await;
        assert!(greeting.starts_with("* OK"), "Gmail did not greet");
        raw
    }

    /// The next line, without its line end; a literal it announces is read
    /// into it.
    pub async fn line(&mut self) -> String {
        let mut out = Vec::new();
        loop {
            let mut line = Vec::new();
            let read = tokio::time::timeout(PATIENCE, self.io.read_until(b'\n', &mut line))
                .await
                .expect("an answer in time")
                .expect("reading Gmail");
            assert!(read > 0, "Gmail closed the connection");
            while line.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
                line.pop();
            }
            let literal = std::str::from_utf8(&line)
                .ok()
                .and_then(|l| l.strip_suffix('}'))
                .and_then(|l| l.rsplit_once('{'))
                .and_then(|(_, n)| n.parse::<usize>().ok());
            out.extend_from_slice(&line);
            let Some(n) = literal else { break };
            let mut bytes = vec![0; n];
            self.io.read_exact(&mut bytes).await.expect("a literal");
            out.extend_from_slice(&bytes);
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    pub async fn write(&mut self, bytes: &[u8]) {
        let io = self.io.get_mut();
        io.write_all(bytes).await.expect("writing to Gmail");
        io.flush().await.expect("writing to Gmail");
    }

    pub fn tag(&mut self) -> String {
        self.tags += 1;
        format!("p{}", self.tags)
    }

    /// `text` under a new tag: the untagged lines, then the tagged line's
    /// status and words.
    pub async fn command(&mut self, text: &str) -> (Vec<String>, String) {
        let tag = self.tag();
        self.write(format!("{tag} {text}\r\n").as_bytes()).await;
        self.tagged(&tag).await
    }

    pub async fn tagged(&mut self, tag: &str) -> (Vec<String>, String) {
        let mut untagged = Vec::new();
        loop {
            let line = self.line().await;
            match line.strip_prefix(tag).and_then(|r| r.strip_prefix(' ')) {
                Some(done) => return (untagged, done.to_owned()),
                None => untagged.push(line),
            }
        }
    }

    /// XOAUTH2's initial response for `user` and `token`.
    pub fn xoauth2(user: &str, token: &str) -> String {
        base64_encode(format!("user={user}\x01auth=Bearer {token}\x01\x01").as_bytes())
    }
}

/// "The phone" (copy.md section 13): the one writer to the test account,
/// as the spec lets it.
pub struct GmailPhone {
    raw: RawGmail,
    all_mail: String,
}

impl GmailPhone {
    /// Signed in to the test account with `token`, which the test took from
    /// GNOME's accounts; `all_mail` is All Mail's name on the wire.
    pub async fn new(address: &str, token: &str, all_mail: &str) -> GmailPhone {
        let mut raw = RawGmail::connect().await;
        let (_, done) = raw
            .command(&format!(
                "AUTHENTICATE XOAUTH2 {}",
                RawGmail::xoauth2(address, token)
            ))
            .await;
        // Its words on success name the address: not printed.
        assert!(done.starts_with("OK"), "the phone was refused");
        GmailPhone {
            raw,
            all_mail: all_mail.to_owned(),
        }
    }

    /// Appends `mail` to INBOX.
    pub async fn append(&mut self, mail: &[u8]) {
        self.append_to("INBOX", "", mail).await;
    }

    /// Appends `mail` to `mailbox` (its name on the wire) with `flags`,
    /// written as IMAP does (`(\Draft) `), or none when empty.
    pub async fn append_to(&mut self, mailbox: &str, flags: &str, mail: &[u8]) {
        let tag = self.raw.tag();
        let line = format!("{tag} APPEND \"{mailbox}\" {flags}{{{}}}\r\n", mail.len());
        self.raw.write(line.as_bytes()).await;
        let go = self.raw.line().await;
        assert!(go.starts_with('+'), "APPEND: {go}");
        let mut bytes = mail.to_vec();
        bytes.extend_from_slice(b"\r\n");
        self.raw.write(&bytes).await;
        let (_, done) = self.raw.tagged(&tag).await;
        assert!(done.starts_with("OK"), "APPEND: {done}");
    }

    /// The message `message_id` of `from` moved to `to` (names on the
    /// wire), as the phone does with a draft it replaced: Gmail's own
    /// move, nothing expunged by us.
    pub async fn move_to(&mut self, from: &str, message_id: &str, to: &str) {
        let (_, done) = self.raw.command(&format!("SELECT \"{from}\"")).await;
        assert!(done.starts_with("OK"), "SELECT: {done}");
        let uid = self.uid_of(message_id).await;
        let (_, done) = self.raw.command(&format!("UID MOVE {uid} \"{to}\"")).await;
        assert!(done.starts_with("OK"), "MOVE: {done}");
        let (_, done) = self.raw.command("UNSELECT").await;
        assert!(done.starts_with("OK"), "UNSELECT: {done}");
    }

    /// The UID of the message `message_id` in the mailbox selected.
    async fn uid_of(&mut self, message_id: &str) -> String {
        let (found, done) = self
            .raw
            .command(&format!("UID SEARCH HEADER Message-ID \"{message_id}\""))
            .await;
        assert!(done.starts_with("OK"), "SEARCH: {done}");
        found
            .iter()
            .find_map(|l| l.strip_prefix("* SEARCH "))
            .and_then(|uids| uids.split_whitespace().next())
            .unwrap_or_else(|| panic!("the mail is not there: {found:?}"))
            .to_owned()
    }

    /// The test label set on the message `message_id`, in All Mail.
    pub async fn label(&mut self, message_id: &str) {
        self.store(message_id, &format!("+X-GM-LABELS ({TEST_LABEL})"))
            .await;
    }

    /// The message `message_id` archived, as the phone's own gesture
    /// (triage.md section 14): out of the inbox, nothing else touched.
    pub async fn archive(&mut self, message_id: &str) {
        self.store(message_id, "-X-GM-LABELS (\\Inbox)").await;
    }

    /// One `UID STORE` of `change` on the message `message_id`, found by its
    /// Message-ID in All Mail; left by `UNSELECT`, which expunges nothing.
    async fn store(&mut self, message_id: &str, change: &str) {
        let (_, done) = self
            .raw
            .command(&format!("SELECT \"{}\"", self.all_mail))
            .await;
        assert!(done.starts_with("OK"), "SELECT: {done}");
        let uid = self.uid_of(message_id).await;
        let (_, done) = self.raw.command(&format!("UID STORE {uid} {change}")).await;
        assert!(done.starts_with("OK"), "STORE: {done}");
        let (_, done) = self.raw.command("UNSELECT").await;
        assert!(done.starts_with("OK"), "UNSELECT: {done}");
    }

    /// A probe, read-only: the UIDs Gmail's own search (`X-GM-RAW`) finds
    /// for `query` in `mailbox` (its name on the wire), which `EXAMINE`
    /// opens; `query` holds no `"` nor `\`.
    pub async fn search(&mut self, mailbox: &str, query: &str) -> BTreeSet<u32> {
        assert!(!query.contains(['"', '\\']), "a query the probe can quote");
        self.examine(mailbox).await;
        let (found, done) = self
            .raw
            .command(&format!("UID SEARCH X-GM-RAW \"{query}\""))
            .await;
        assert!(done.starts_with("OK"), "X-GM-RAW: {done}");
        self.unselect().await;
        found
            .iter()
            .filter_map(|l| l.strip_prefix("* SEARCH"))
            .flat_map(|uids| uids.split_whitespace().map(|u| u.parse().unwrap()))
            .collect()
    }

    /// The UID of the message `message_id` in `mailbox`, read-only.
    pub async fn uid_in(&mut self, mailbox: &str, message_id: &str) -> u32 {
        self.examine(mailbox).await;
        let uid = self.uid_of(message_id).await.parse().unwrap();
        self.unselect().await;
        uid
    }

    async fn examine(&mut self, mailbox: &str) {
        let (_, done) = self.raw.command(&format!("EXAMINE \"{mailbox}\"")).await;
        assert!(done.starts_with("OK"), "EXAMINE: {done}");
    }

    async fn unselect(&mut self) {
        let (_, done) = self.raw.command("UNSELECT").await;
        assert!(done.starts_with("OK"), "UNSELECT: {done}");
    }

    pub async fn logout(mut self) {
        let _ = self.raw.command("LOGOUT").await;
    }
}

/// A small mail of the tests' own, from `from` (an `example.com` address)
/// with `body`: the mail, its Message-ID and its Subject, which ends with
/// the time it was made, so that each is the only one of its subject.
pub fn small_mail(what: &str, from: &str, body: &str) -> (Vec<u8>, String, String) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = format!("hocus-owl-{nanos}@example.com");
    let subject = format!("hocus-owl test {what} {nanos}");
    let date = chrono::Utc::now().to_rfc2822();
    let mail = format!(
        "From: Hocus Owl test <{from}>\r\nTo: Hocus Owl test <test@example.com>\r\n\
         Subject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    );
    (mail.into_bytes(), format!("<{id}>"), subject)
}
