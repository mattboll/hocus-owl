use std::fs;
use std::io::{BufRead, BufReader};
use std::marker::PhantomData;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::{Helper, Sandbox, program};

/// The user a test logs in as, and its password: the server is the test's
/// own, on 127.0.0.1.
pub const USER: &str = "owl";
pub const PASSWORD: &str = "owl-bench";

/// The mailboxes every bench Dovecot has, with their special use, as Gmail
/// gives a client its own (spike 6).
pub const SPECIAL_USE: [(&str, &str); 5] = [
    ("Drafts", "\\Drafts"),
    ("Sent", "\\Sent"),
    ("Archive", "\\Archive"),
    ("Junk", "\\Junk"),
    ("Trash", "\\Trash"),
];

/// How a test wants its Dovecot: capabilities left out of `CAPABILITY`,
/// for the plain servers that lack them. Only the list changes: Dovecot
/// still takes `MOVE` and still answers `COPYUID` when told it has
/// neither, so a test checks what the client sent ([`crate::Proxy::commands`]),
/// or has the proxy refuse it ([`crate::Proxy::answer_no`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct DovecotSetup {
    /// QRESYNC left out of CAPABILITY, as Gmail does (spike 6).
    pub hide_qresync: bool,
    /// MOVE left out: a move is `UID COPY`, then `UID EXPUNGE`.
    pub hide_move: bool,
    /// UIDPLUS left out: no `COPYUID` to trust, no `UID EXPUNGE`.
    pub hide_uidplus: bool,
    /// CONDSTORE left out, and QRESYNC with it: no MODSEQ is asked.
    pub hide_condstore: bool,
}

impl DovecotSetup {
    /// The capabilities left out.
    fn hidden(self) -> Vec<&'static str> {
        [
            (self.hide_qresync, "QRESYNC"),
            (self.hide_move, "MOVE"),
            (self.hide_uidplus, "UIDPLUS"),
            (self.hide_condstore, "CONDSTORE"),
            (self.hide_condstore && !self.hide_qresync, "QRESYNC"),
        ]
        .into_iter()
        .filter_map(|(hide, name)| hide.then_some(name))
        .collect()
    }
}

/// Dovecot's name of the virtual mailbox that plays Gmail's All Mail
/// (`\All`) under the proxy's Gmail layer: every message of every mailbox
/// but Trash and Junk, each with a UID of its own there.
pub const ALL_MAIL: &str = "Virtual/All";

/// What [`config`] writes beyond [`DovecotSetup`].
#[derive(Debug, Clone, Copy)]
struct Extras {
    /// The virtual plugin and [`ALL_MAIL`].
    all_mail: bool,
}

/// A Dovecot of the test's own: unprivileged, on 127.0.0.1 at a free port,
/// its configuration, user and mail in the sandbox. Stopped by its PID when
/// dropped, and waited for until none of its processes is left.
#[derive(Debug)]
pub struct Dovecot<'s> {
    master: Option<Helper>,
    dir: PathBuf,
    port: u16,
    _sandbox: PhantomData<&'s Sandbox>,
}

/// Dovecot's two configuration languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    /// 2.3: Ubuntu 24.04's, in CI.
    V23,
    /// 2.4: Debian testing's.
    V24,
}

/// The capabilities Dovecot 2.3 gives after LOGIN: 2.3 can only replace
/// the list, not take one out.
const CAPABILITY_23: &str = "IMAP4rev1 SASL-IR LOGIN-REFERRALS ID ENABLE IDLE \
    SORT SORT=DISPLAY THREAD=REFERENCES THREAD=REFS THREAD=ORDEREDSUBJECT MULTIAPPEND \
    URL-PARTIAL CATENATE UNSELECT CHILDREN NAMESPACE UIDPLUS LIST-EXTENDED I18NLEVEL=1 \
    CONDSTORE QRESYNC ESEARCH ESORT SEARCHRES WITHIN CONTEXT=SEARCH LIST-STATUS BINARY MOVE \
    SNIPPET=FUZZY PREVIEW=FUZZY PREVIEW STATUS=SIZE SAVEDATE LITERAL+ NOTIFY SPECIAL-USE";

/// Tries at a new port when another program took the one chosen, between
/// the bench's look and Dovecot's bind.
const PORT_TRIES: usize = 5;

impl Sandbox {
    /// Starts a Dovecot with every capability shown.
    pub fn dovecot(&self) -> Dovecot<'_> {
        self.dovecot_with(DovecotSetup::default())
    }

    pub fn dovecot_with(&self, setup: DovecotSetup) -> Dovecot<'_> {
        self.start_dovecot(setup, Extras { all_mail: false })
    }

    /// The Dovecot under the proxy's Gmail layer ([`crate::Gmail`]):
    /// QRESYNC hidden, and All Mail as [`ALL_MAIL`], a virtual mailbox.
    pub fn gmail_dovecot(&self) -> Dovecot<'_> {
        self.start_dovecot(
            DovecotSetup {
                hide_qresync: true,
                ..DovecotSetup::default()
            },
            Extras { all_mail: true },
        )
    }

    fn start_dovecot(&self, setup: DovecotSetup, extras: Extras) -> Dovecot<'_> {
        let dir = self.root().join("dovecot");
        // `run` is Dovecot's own: it makes it readable by all, inside the
        // sandbox's 0700 folder.
        for folder in ["run", "state", "home"] {
            fs::create_dir_all(dir.join(folder)).expect("cannot make Dovecot's folders");
        }
        fs::write(dir.join("users"), format!("{USER}:{{PLAIN}}{PASSWORD}\n"))
            .expect("cannot write Dovecot's users");
        if extras.all_mail {
            // Virtual mailboxes skip other virtual ones by themselves.
            let all = dir.join("home").join(USER).join("virtual").join("All");
            fs::create_dir_all(&all).expect("cannot make the virtual mailbox's folder");
            fs::write(
                all.join("dovecot-virtual"),
                "*\n-Trash\n-Trash/*\n-Junk\n-Junk/*\n  all\n",
            )
            .expect("cannot write the virtual mailbox's definition");
        }
        let greeting = format!(
            "owl-bench {}",
            self.root().file_name().unwrap().to_string_lossy()
        );
        let language = language();
        let mut last_log = String::new();
        for _ in 0..PORT_TRIES {
            let port = free_port();
            let text = config(language, &dir, port, &greeting, setup, extras);
            fs::write(dir.join("dovecot.conf"), text)
                .expect("cannot write Dovecot's configuration");
            // A former try's words must not be taken for this one's.
            let _ = fs::remove_file(dir.join("dovecot.log"));
            let stderr =
                fs::File::create(dir.join("stderr")).expect("cannot open Dovecot's stderr");
            let mut command = self.command("dovecot");
            command
                .arg("-F")
                .arg("-c")
                .arg(dir.join("dovecot.conf"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(stderr);
            let mut master = Helper::spawn("dovecot", command);
            match wait_ready(&mut master, &dir, port, &greeting) {
                Ready::Yes => {
                    return Dovecot {
                        master: Some(master),
                        dir,
                        port,
                        _sandbox: PhantomData,
                    };
                }
                Ready::PortTaken => {
                    last_log = logs(&dir);
                    continue;
                }
                Ready::No(why) => panic!("Dovecot did not start: {why}\n{}", logs(&dir)),
            }
        }
        panic!("Dovecot found no free port in {PORT_TRIES} tries\n{last_log}")
    }
}

enum Ready {
    Yes,
    PortTaken,
    No(String),
}

fn wait_ready(master: &mut Helper, dir: &Path, port: u16, greeting: &str) -> Ready {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = master.ended() {
            // Dovecot ends at once when it cannot listen.
            if logs(dir).contains("Address already in use") {
                return Ready::PortTaken;
            }
            return Ready::No(format!("it ended: {status}"));
        }
        if let Ok(stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("a timeout");
            let mut line = String::new();
            let _ = BufReader::new(stream).read_line(&mut line);
            if line.starts_with("* OK") && line.trim_end().ends_with(greeting) {
                return Ready::Yes;
            }
            // Someone else's server at that port: Dovecot will end, unable
            // to listen.
        }
        if Instant::now() > deadline {
            return Ready::No("it did not greet within 20 s".to_owned());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Dovecot<'_> {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn addr(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }

    /// The master's PID.
    pub fn pid(&self) -> u32 {
        self.master.as_ref().expect("running").pid()
    }

    /// The master and the services that live as long as it does (its log,
    /// auth, config…). A connection's processes are left out: each serves
    /// one client and ends on its own once it leaves, so a list of them is
    /// stale as soon as it is read. Start's own greeting check leaves an
    /// `imap-login` that may still be ending here (#119).
    pub fn pids(&self) -> Vec<u32> {
        let master = self.pid();
        let mut pids = vec![master];
        pids.extend(children(master).into_iter().filter(|pid| lasting(*pid)));
        pids
    }

    /// Saves `message` into `mailbox`, as a delivery would, and gives its
    /// UID.
    pub fn seed(&self, mailbox: &str, message: &[u8]) -> u32 {
        self.doveadm_handle()
            .save(mailbox, message)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
    }

    /// Saves each message of the fixture folder `name` ([`fixture`]) into
    /// `mailbox`, in their files' order, and gives their UIDs.
    pub fn seed_fixture(&self, mailbox: &str, name: &str) -> Vec<u32> {
        fixture_messages(name)
            .iter()
            .map(|path| {
                let bytes = fs::read(path)
                    .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
                self.seed(mailbox, &bytes)
            })
            .collect()
    }

    /// The UIDs `mailbox` holds on the server, read past any IMAP session.
    pub fn uids(&self, mailbox: &str) -> Vec<u32> {
        self.doveadm_handle()
            .uids(mailbox)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
    }

    /// The flags of `uid` in `mailbox` on the server; `None` when it is not
    /// there.
    pub fn flags(&self, mailbox: &str, uid: u32) -> Option<Vec<String>> {
        self.fetch(mailbox, &uid.to_string())
            .into_iter()
            .find(|(u, _)| *u == uid)
            .map(|(_, flags)| flags)
    }

    /// Dovecot's GUID of `uid` in `mailbox`, which the Gmail layer's
    /// `X-GM-MSGID` derives from ([`crate::gmail_msgid`]).
    pub fn guid(&self, mailbox: &str, uid: u32) -> String {
        self.doveadm_handle()
            .guid(mailbox, uid)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
    }

    /// The Message-ID header of `uid` in `mailbox`, as written (with its
    /// angle brackets): a plain server's mail found again after a move.
    pub fn message_id(&self, mailbox: &str, uid: u32) -> String {
        self.doveadm_handle()
            .message_id(mailbox, uid)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
    }

    /// The header `field` (`Bcc`) of `uid` in `mailbox`, as written; empty
    /// when it has none: what a sent copy kept.
    pub fn header(&self, mailbox: &str, uid: u32, field: &str) -> String {
        self.doveadm_handle()
            .header(mailbox, uid, field)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
    }

    /// Each message of `mailbox` with the `X-GM-MSGID` the Gmail layer
    /// gives it, in one read: a mail the client moves meanwhile is in one
    /// answer or the other, never listed and then missing.
    pub fn msgids(&self, mailbox: &str) -> Vec<(u32, u64)> {
        self.doveadm_handle()
            .guids(mailbox)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
            .into_iter()
            .map(|(uid, guid)| (uid, crate::gmail_msgid(&guid)))
            .collect()
    }

    /// The `X-GM-MSGID` the Gmail layer gives `uid` of `mailbox`.
    pub fn msgid(&self, mailbox: &str, uid: u32) -> u64 {
        crate::gmail_msgid(&self.guid(mailbox, uid))
    }

    /// `mailbox`'s UIDVALIDITY on the server.
    pub fn uid_validity(&self, mailbox: &str) -> u32 {
        let out = self.doveadm(&[
            "-f",
            "tab",
            "mailbox",
            "status",
            "-u",
            USER,
            "uidvalidity",
            mailbox,
        ]);
        // Its mailbox's name first, whatever was asked.
        let line = out.lines().nth(1).unwrap_or_default();
        let value = line.rsplit('\t').next().unwrap_or_default().trim();
        value
            .parse()
            .unwrap_or_else(|_| panic!("doveadm said a UIDVALIDITY `{value}`"))
    }

    fn fetch(&self, mailbox: &str, uids: &str) -> Vec<(u32, Vec<String>)> {
        self.doveadm_handle()
            .fetch(mailbox, uids)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
    }

    /// "The phone": another client of the same account, changing it
    /// through `doveadm` while the test's client is connected.
    pub fn phone(&self) -> Phone<'_> {
        Phone { dovecot: self }
    }

    /// The configuration, the log and what Dovecot wrote on its stderr, for
    /// a test's failure message.
    pub fn logs(&self) -> String {
        logs(&self.dir)
    }

    /// `doveadm` on this Dovecot, for the bench's own threads, which
    /// must not panic: the SMTP responder's filing, the Gmail layer's
    /// phone.
    pub(crate) fn doveadm_handle(&self) -> Doveadm {
        Doveadm {
            dir: self.dir.clone(),
        }
    }

    fn doveadm(&self, args: &[&str]) -> String {
        self.doveadm_with_input(args, b"")
    }

    fn doveadm_with_input(&self, args: &[&str], input: &[u8]) -> String {
        self.doveadm_handle()
            .run(args, input)
            .unwrap_or_else(|e| panic!("{e}\n{}", self.logs()))
    }
}

/// `doveadm` on a bench Dovecot, its failures in words.
#[derive(Debug, Clone)]
pub(crate) struct Doveadm {
    dir: PathBuf,
}

impl Doveadm {
    /// Saves `message` into `mailbox`, as a delivery would, and gives its
    /// UID: the one new there, or of the new ones (a client appended
    /// meanwhile) the one with its Message-ID.
    pub(crate) fn save(&self, mailbox: &str, message: &[u8]) -> Result<u32, String> {
        let before = self.uids(mailbox)?;
        self.run(&["save", "-u", USER, "-m", mailbox], message)?;
        let new: Vec<u32> = self
            .uids(mailbox)?
            .into_iter()
            .filter(|uid| !before.contains(uid))
            .collect();
        if let [uid] = new[..] {
            return Ok(uid);
        }
        let id = header_message_id(message).ok_or_else(|| {
            format!(
                "{} new messages in {mailbox}, ours without a Message-ID",
                new.len()
            )
        })?;
        for uid in new {
            if self.message_id(mailbox, uid)? == id {
                return Ok(uid);
            }
        }
        Err(format!("the message saved into {mailbox} has no UID"))
    }

    /// Each message of `mailbox` with its GUID, in one `doveadm fetch`.
    pub(crate) fn guids(&self, mailbox: &str) -> Result<Vec<(u32, String)>, String> {
        let out = self.run(
            &[
                "-f", "tab", "fetch", "-u", USER, "uid guid", "mailbox", mailbox, "all",
            ],
            b"",
        )?;
        out.lines()
            .skip(1)
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let (uid, guid) = line
                    .split_once('\t')
                    .ok_or_else(|| format!("doveadm's line {line:?} has no tab"))?;
                let uid = uid
                    .trim()
                    .parse()
                    .map_err(|_| format!("doveadm's uid {uid:?} is no number"))?;
                Ok((uid, guid.trim().to_owned()))
            })
            .collect()
    }

    /// The Message-ID header of `uid` in `mailbox`, as written.
    pub(crate) fn message_id(&self, mailbox: &str, uid: u32) -> Result<String, String> {
        self.header(mailbox, uid, "message-id")
    }

    /// The header `field` (`bcc`) of `uid` in `mailbox`, as written;
    /// empty when it has none.
    pub(crate) fn header(&self, mailbox: &str, uid: u32, field: &str) -> Result<String, String> {
        let uid = uid.to_string();
        let field = format!("hdr.{}", field.to_ascii_lowercase());
        let out = self.run(
            &[
                "-f", "tab", "fetch", "-u", USER, &field, "mailbox", mailbox, "uid", &uid,
            ],
            b"",
        )?;
        Ok(out.lines().nth(1).unwrap_or_default().trim().to_owned())
    }

    pub(crate) fn uids(&self, mailbox: &str) -> Result<Vec<u32>, String> {
        Ok(self
            .fetch(mailbox, "1:*")?
            .into_iter()
            .map(|(uid, _)| uid)
            .collect())
    }

    /// Adds `flags` (`"\\Seen \\Draft"`) to `uid` of `mailbox`.
    pub(crate) fn flag(&self, mailbox: &str, uid: u32, flags: &str) -> Result<(), String> {
        let uid = uid.to_string();
        self.run(
            &[
                "flags", "add", "-u", USER, flags, "mailbox", mailbox, "uid", &uid,
            ],
            b"",
        )
        .map(drop)
    }

    /// Expunges `uid` from `mailbox`: on the test's own server only.
    pub(crate) fn expunge(&self, mailbox: &str, uid: u32) -> Result<(), String> {
        let uid = uid.to_string();
        self.run(
            &["expunge", "-u", USER, "mailbox", mailbox, "uid", &uid],
            b"",
        )
        .map(drop)
    }

    /// Dovecot's GUID of `uid` in `mailbox`.
    pub(crate) fn guid(&self, mailbox: &str, uid: u32) -> Result<String, String> {
        let uid = uid.to_string();
        let out = self.run(
            &[
                "-f", "tab", "fetch", "-u", USER, "guid", "mailbox", mailbox, "uid", &uid,
            ],
            b"",
        )?;
        let guid = out.lines().nth(1).unwrap_or_default().trim();
        if guid.is_empty() {
            return Err(format!("no message {uid} in {mailbox}: {out}"));
        }
        Ok(guid.to_owned())
    }

    fn fetch(&self, mailbox: &str, uids: &str) -> Result<Vec<(u32, Vec<String>)>, String> {
        let out = self.run(
            &[
                "-f",
                "tab",
                "fetch",
                "-u",
                USER,
                "uid flags",
                "mailbox",
                mailbox,
                "uid",
                uids,
            ],
            b"",
        )?;
        out.lines()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .map(|line| {
                let (uid, flags) = line.split_once('\t').unwrap_or((line, ""));
                let uid = uid
                    .trim()
                    .parse()
                    .map_err(|_| format!("doveadm said a UID `{uid}`"))?;
                // Dovecot's own, never Gmail's nor a client's.
                let flags = flags
                    .split_whitespace()
                    .filter(|f| *f != "\\Recent")
                    .map(str::to_owned)
                    .collect();
                Ok((uid, flags))
            })
            .collect()
    }

    fn run(&self, args: &[&str], input: &[u8]) -> Result<String, String> {
        use std::io::Write;
        let mut command = std::process::Command::new(program("doveadm"));
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .arg("-c")
            .arg(self.dir.join("dovecot.conf"))
            .args(args)
            .current_dir(&self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot start doveadm: {e}"))?;
        let mut stdin = child.stdin.take().expect("piped");
        stdin
            .write_all(input)
            .map_err(|e| format!("cannot give doveadm its input: {e}"))?;
        drop(stdin);
        let Output {
            status,
            stdout,
            stderr,
        } = child
            .wait_with_output()
            .map_err(|e| format!("doveadm did not end: {e}"))?;
        if !status.success() {
            return Err(format!(
                "doveadm {args:?} failed ({status}): {}",
                String::from_utf8_lossy(&stderr)
            ));
        }
        String::from_utf8(stdout).map_err(|_| "doveadm wrote something not UTF-8".to_owned())
    }
}

impl Drop for Dovecot<'_> {
    fn drop(&mut self) {
        let Some(master) = self.master.take() else {
            return;
        };
        // Read before the master ends: its children are then anyone's.
        let children = children(master.pid());
        drop(master);
        // They end on their own once the master is gone; a test that ends
        // leaves none behind.
        let deadline = Instant::now() + Duration::from_secs(10);
        while children.iter().any(|pid| alive(*pid)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Another client of the account, acting while the test's is connected.
#[derive(Debug)]
pub struct Phone<'d> {
    dovecot: &'d Dovecot<'d>,
}

impl Phone<'_> {
    pub fn flag(&self, mailbox: &str, uid: u32, flag: &str) {
        self.flags("add", mailbox, uid, flag);
    }

    pub fn unflag(&self, mailbox: &str, uid: u32, flag: &str) {
        self.flags("remove", mailbox, uid, flag);
    }

    fn flags(&self, how: &str, mailbox: &str, uid: u32, flag: &str) {
        self.dovecot.doveadm(&[
            "flags",
            how,
            "-u",
            USER,
            flag,
            "mailbox",
            mailbox,
            "uid",
            &uid.to_string(),
        ]);
    }

    /// Gives `uid` of `mailbox` Gmail's label `label`, as the Gmail
    /// layer shows it ([`crate::label_keyword`]).
    pub fn label(&self, mailbox: &str, uid: u32, label: &str) {
        self.flag(mailbox, uid, &crate::label_keyword(label));
    }

    pub fn unlabel(&self, mailbox: &str, uid: u32, label: &str) {
        self.unflag(mailbox, uid, &crate::label_keyword(label));
    }

    /// Moves `uid` from `mailbox` to `to`.
    pub fn move_to(&self, mailbox: &str, uid: u32, to: &str) {
        self.dovecot.doveadm(&[
            "move",
            "-u",
            USER,
            to,
            "mailbox",
            mailbox,
            "uid",
            &uid.to_string(),
        ]);
    }

    /// Creates `mailbox`, as another client would (through the Gmail layer,
    /// a label's own mailbox: what `STATUS` and `DELETE` name).
    pub fn create(&self, mailbox: &str) {
        self.dovecot
            .doveadm(&["mailbox", "create", "-u", USER, mailbox]);
    }

    /// Gives `mailbox` a new UIDVALIDITY, one above its own, as a server
    /// that rebuilt it would (SYNC-02).
    pub fn bump_uid_validity(&self, mailbox: &str) {
        let next = self.dovecot.uid_validity(mailbox) + 1;
        self.dovecot.doveadm(&[
            "mailbox",
            "update",
            "-u",
            USER,
            "--uid-validity",
            &next.to_string(),
            mailbox,
        ]);
    }

    /// Deletes `mailbox` with what it holds and creates it again, empty,
    /// as a server that rebuilt it or a client that removed it would
    /// (SYNC-02): a new UIDVALIDITY, and its UIDs given again from 1. On
    /// the test's own server only.
    pub fn recreate(&self, mailbox: &str) {
        let before = self.dovecot.uid_validity(mailbox);
        self.dovecot
            .doveadm(&["mailbox", "delete", "-u", USER, mailbox]);
        self.create(mailbox);
        // Dovecot gives a new one by itself; a test must not hang on it.
        if self.dovecot.uid_validity(mailbox) == before {
            self.bump_uid_validity(mailbox);
        }
    }

    /// Expunges `uid` from `mailbox`: on the test's own server only.
    pub fn expunge(&self, mailbox: &str, uid: u32) {
        self.dovecot.doveadm(&[
            "expunge",
            "-u",
            USER,
            "mailbox",
            mailbox,
            "uid",
            &uid.to_string(),
        ]);
    }
}

/// The Message-ID header of a message's bytes, trimmed, if it has one.
fn header_message_id(message: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(message);
    let header = text.split("\r\n\r\n").next()?;
    header.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("Message-ID")
            .then(|| value.trim().to_owned())
    })
}

/// The fixture folder `name` of the bench's `fixtures/`: mail of our own,
/// with its `SOURCE`.
pub fn fixture(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    assert!(
        path.join("SOURCE").is_file(),
        "the fixture folder {} has no SOURCE",
        path.display()
    );
    path
}

/// The messages (`*.eml`) of the fixture folder `name`, in their names'
/// order.
pub fn fixture_messages(name: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(fixture(name))
        .expect("a fixture folder reads")
        .map(|entry| entry.expect("a fixture folder reads").path())
        .filter(|path| path.extension().is_some_and(|e| e == "eml"))
        .collect();
    paths.sort();
    paths
}

fn language() -> Language {
    static LANGUAGE: OnceLock<Language> = OnceLock::new();
    *LANGUAGE.get_or_init(|| {
        let out = std::process::Command::new(program("dovecot"))
            .arg("--version")
            .env_clear()
            .output()
            .expect("dovecot --version runs");
        let version = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut numbers = version.split(['.', ' ']).map(|n| n.parse::<u32>().ok());
        match (numbers.next().flatten(), numbers.next().flatten()) {
            (Some(2), Some(3)) => Language::V23,
            (Some(2), Some(m)) if m >= 4 => Language::V24,
            _ => panic!(
                "the bench knows Dovecot 2.3 and 2.4, not `{}`",
                version.trim()
            ),
        }
    })
}

/// A port nobody listens on now. Another program may take it before
/// Dovecot does: [`Sandbox::dovecot_with`] then tries another.
fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .expect("a free port on 127.0.0.1")
        .port()
}

fn config(
    language: Language,
    dir: &Path,
    port: u16,
    greeting: &str,
    setup: DovecotSetup,
    extras: Extras,
) -> String {
    let dir = dir.to_str().expect("the sandbox's path is UTF-8");
    let (user, group) = identity();
    let (uid, gid) = (
        rustix::process::getuid().as_raw(),
        rustix::process::getgid().as_raw(),
    );
    let mut text = String::new();
    let mut line = |l: String| {
        text.push_str(&l);
        text.push('\n');
    };
    if language == Language::V24 {
        line("dovecot_config_version = 2.4.0".into());
        line("dovecot_storage_version = 2.4.0".into());
    }
    line(format!("base_dir = {dir}/run"));
    line(format!("state_dir = {dir}/state"));
    line(format!("log_path = {dir}/dovecot.log"));
    line(format!("default_internal_user = {user}"));
    line(format!("default_internal_group = {group}"));
    line(format!("default_login_user = {user}"));
    line("protocols = imap".into());
    line("listen = 127.0.0.1".into());
    line("ssl = no".into());
    // A refused login answers at once: the default's 2 s are waited by
    // every test of a wrong password, and protect nothing here.
    line("auth_failure_delay = 0".into());
    line(format!("login_greeting = {greeting}"));
    match language {
        Language::V23 => {
            line("disable_plaintext_auth = no".into());
            line("mail_location = maildir:~/Maildir".into());
            let hidden = setup.hidden();
            if !hidden.is_empty() {
                let shown: Vec<&str> = CAPABILITY_23
                    .split_ascii_whitespace()
                    .filter(|c| !hidden.contains(c))
                    .collect();
                line(format!("imap_capability = {}", shown.join(" ")));
            }
        }
        Language::V24 => {
            line("auth_allow_cleartext = yes".into());
            line("mail_driver = maildir".into());
            line("mail_path = ~/Maildir".into());
            // 2.4 adds keywords of its own ($HasNoAttachment) that Gmail
            // never sets.
            line("mail_attachment_detection_options =".into());
            let hidden = setup.hidden();
            if !hidden.is_empty() {
                line("imap_capability {".into());
                for name in hidden {
                    line(format!("  {name} = no"));
                }
                line("}".into());
            }
        }
    }
    line("namespace inbox {\n  inbox = yes\n  separator = /".into());
    for (name, used) in SPECIAL_USE {
        line(format!(
            "  mailbox {name} {{\n    special_use = {used}\n    auto = subscribe\n  }}"
        ));
    }
    line("}".into());
    if extras.all_mail {
        let prefix = ALL_MAIL.split_once('/').expect("a prefix").0;
        match language {
            Language::V23 => {
                line("mail_plugins = $mail_plugins virtual".into());
                line(format!(
                    "namespace virtual {{\n  prefix = {prefix}/\n  separator = /\n  \
                     location = virtual:~/virtual"
                ));
            }
            Language::V24 => {
                line("mail_plugins {\n  virtual = yes\n}".into());
                line(format!(
                    "namespace virtual {{\n  prefix = {prefix}/\n  separator = /\n  \
                     mail_driver = virtual\n  mail_path = ~/virtual"
                ));
            }
        }
        line("  mailbox All {\n    special_use = \\All\n  }\n}".into());
    }
    line(format!(
        "service imap-login {{\n  chroot =\n  inet_listener imap {{\n    port = {port}\n  }}\n  \
         inet_listener imaps {{\n    port = 0\n  }}\n}}"
    ));
    line("service anvil {\n  chroot =\n}".into());
    match language {
        Language::V23 => {
            line(format!(
                "passdb {{\n  driver = passwd-file\n  args = {dir}/users\n}}"
            ));
            line(format!(
                "userdb {{\n  driver = static\n  args = uid={uid} gid={gid} home={dir}/home/%u\n}}"
            ));
        }
        Language::V24 => {
            line(format!(
                "passdb passwd-file {{\n  passwd_file_path = {dir}/users\n}}"
            ));
            line(format!(
                "userdb static {{\n  fields {{\n    uid = {uid}\n    gid = {gid}\n    \
                 home = {dir}/home/%{{user}}\n  }}\n}}"
            ));
        }
    }
    text
}

/// This process's user and group names: Dovecot runs all its processes as
/// them, never as root.
fn identity() -> (String, String) {
    let uid = rustix::process::getuid().as_raw();
    let gid = rustix::process::getgid().as_raw();
    let name = |file: &str, id: u32| {
        fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .find_map(|l| {
                let mut fields = l.split(':');
                let name = fields.next()?;
                fields.next()?;
                (fields.next()?.parse::<u32>().ok()? == id).then(|| name.to_owned())
            })
            .unwrap_or_else(|| panic!("no name for the id {id} in {file}, which Dovecot needs"))
    };
    (name("/etc/passwd", uid), name("/etc/group", gid))
}

fn logs(dir: &Path) -> String {
    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();
    format!(
        "--- Dovecot's configuration\n{}--- its log\n{}--- its stderr\n{}",
        read("dovecot.conf"),
        read("dovecot.log"),
        read("stderr")
    )
}

/// The processes whose parent is `pid`.
fn children(pid: u32) -> Vec<u32> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|child| {
            fs::read_to_string(format!("/proc/{child}/stat"))
                .ok()
                .and_then(|stat| {
                    // The name, in parentheses, may hold spaces.
                    let rest = stat.rsplit_once(')')?.1;
                    rest.split_whitespace().nth(1)?.parse::<u32>().ok()
                })
                == Some(pid)
        })
        .collect()
}

/// Neither gone already nor a login or session process (Dovecot starts one
/// per connection).
fn lasting(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/comm"))
        .is_ok_and(|name| !matches!(name.trim_end(), "imap-login" | "imap"))
}

/// Running, a zombie aside.
pub fn alive(pid: u32) -> bool {
    match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
        Err(_) => false,
    }
}
