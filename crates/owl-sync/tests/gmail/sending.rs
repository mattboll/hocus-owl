//! Sending on the Gmail test account (writing.md section 14, ticket 7.13,
//! under the MVP cut: sending only, no drafts on Gmail), run on purpose
//! only, as the rest of `gmail::`: the product's path, the account's runner
//! with its outbox's sender to `smtp.gmail.com`, signed in with GNOME's
//! token; each message built by `owl-compose` and written to the outbox as
//! the window's `send` does, then read back from a second connection by
//! `X-GM-RAW "rfc822msgid:"` in All Mail.
//!
//! **Every message goes to the test account's own address, and nowhere
//! else**: [`only_to_itself`] refuses any other recipient, To, Cc or Bcc,
//! before the outbox is written, and again on the envelope `owl-compose`
//! built. Each test ends with the wire's counts free of `EXPUNGE` and
//! `CLOSE`, nothing refused, no entry deferred or rejected. Nothing here
//! prints the address or a token.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{Direction, GMAIL_SIZE, Proxy, Sandbox};
use owl_compose::{Limits, Mailbox, Stamp};
use owl_imap::{Fetched, Item, ReadSession, Role, Wire};
use owl_store::{DraftFields, NewDraft, NewSend, Pace, Person, Who};
use owl_sync::{
    Control, Post, RunSettings, Runner, Schedule, State, Storage, StoreThread, SystemClock,
};
use owl_types::{BlobHash, DraftMode, OutboxId, OutboxState, SentCopy};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::{PATIENCE, address, open, open_store, opener, start, token, wire_of};
use crate::bench::facts_account;
use crate::sending::user_rights;

/// The copy's budget before sending: the account's headers, enough for the
/// store to know it and its mailboxes.
pub(super) const HEADERS_BUDGET: u64 = 10_000_000;
/// From Envoyer to the copy found in All Mail: the hold (10 s), the
/// session, and Gmail filing it.
pub(super) const SENT_WITHIN: Duration = Duration::from_secs(3 * 60);

/// The harness's guard: every recipient of `draft` is the test account's
/// own address, `account`; the message is refused otherwise, before
/// anything is written.
pub(super) fn only_to_itself(account: &str, draft: &owl_compose::Draft) -> Result<(), String> {
    let others: Vec<&str> = draft
        .to
        .iter()
        .chain(&draft.cc)
        .chain(&draft.bcc)
        .map(|m| m.address.as_str())
        .filter(|a| !same_address(a, account))
        .collect();
    if draft.to.is_empty() && draft.cc.is_empty() && draft.bcc.is_empty() {
        return Err("a message to nobody".to_owned());
    }
    if others.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} recipient(s) other than the test account: the Gmail tests send to \
             the test account's own address only",
            others.len()
        ))
    }
}

fn same_address(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// What a test sends: who it goes to, among the test account's own
/// address alone, and what it answers.
#[derive(Default)]
pub(super) struct Letter {
    pub(super) to: bool,
    pub(super) bcc: bool,
    pub(super) subject: String,
    /// The message answered, without angle brackets.
    pub(super) answers: Option<String>,
    pub(super) signature: Option<owl_compose::Signature>,
}

/// A message sent: its entry and Message-ID (without angle brackets).
pub(super) struct Sent {
    pub(super) entry: OutboxId,
    pub(super) message_id: String,
}

/// The test account, its headers copied into a store of the test's sandbox
/// by its runner, whose outbox goes to `smtp`.
struct Sending {
    address: String,
    wire: Wire,
    storage: Arc<StoreThread>,
    post: Post,
    all_mail: String,
    controls: mpsc::UnboundedSender<Control>,
    task: JoinHandle<()>,
    /// Every state each entry went through, in order.
    states: Arc<Mutex<Vec<(OutboxId, OutboxState)>>>,
    _store: PathBuf,
    _sandbox: Sandbox,
}

impl Sending {
    async fn start(smtp: owl_smtp::Server) -> Sending {
        let address = address();
        let sandbox = Sandbox::new();
        let store = sandbox.root().join("store");
        let wire = Wire::default();
        let mut session = open(&mut opener(&address, &wire)).await;
        let all_mail = wire_of(&mut session, Role::All).await;
        let _ = session.logout().await;
        start(&store);
        let storage = Arc::new(StoreThread::spawn(open_store(&store)));
        let post = Post::default();
        let runner = Runner::new(
            opener(&address, &wire),
            Arc::clone(&storage),
            SystemClock,
            RunSettings {
                budget: HEADERS_BUDGET,
                schedule: Schedule::default(),
                account: facts_account(),
            },
        )
        .submitting(smtp, post.clone());
        let (controls, receiver) = mpsc::unbounded_channel();
        let (sender, mut state) = watch::channel(State::Connecting);
        let task = tokio::spawn(async move { runner.run(receiver, &sender).await });
        let started = Instant::now();
        let resting = tokio::time::timeout(
            Duration::from_secs(10 * 60),
            state.wait_for(|s| matches!(s, State::UpToDate | State::Limited { .. })),
        )
        .await
        .map(|waited| waited.map(|s| s.clone()));
        assert!(matches!(resting, Ok(Ok(_))), "{:?}", *state.borrow());
        println!("the runner kept up after {:?}", started.elapsed());
        let states = Arc::new(Mutex::new(Vec::new()));
        {
            // Every move of every entry, as often as the store can tell.
            let states = Arc::clone(&states);
            let storage = Arc::clone(&storage);
            tokio::spawn(async move {
                loop {
                    let Ok(Ok(entries)) = storage.run(|s| s.outbox()).await else {
                        return;
                    };
                    for entry in entries {
                        saw(&states, entry.id, entry.state);
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            });
        }
        Sending {
            address,
            wire,
            storage,
            post,
            all_mail,
            controls,
            task,
            states,
            _store: store,
            _sandbox: sandbox,
        }
    }

    async fn envoyer(&self, letter: &Letter) -> Sent {
        envoyer(&self.address, &self.storage, &self.post, letter).await
    }

    async fn state_of(&self, entry: OutboxId) -> OutboxState {
        self.storage
            .run(move |s| s.outbox_entry(entry))
            .await
            .unwrap()
            .unwrap()
            .expect("the entry")
            .state
    }

    /// Waits until `entry` is `state`; how long it took.
    async fn until(&self, entry: OutboxId, state: OutboxState, within: Duration) -> Duration {
        let start = Instant::now();
        loop {
            let now = self.state_of(entry).await;
            self.saw(entry, now);
            if now == state {
                return start.elapsed();
            }
            assert!(
                start.elapsed() < within,
                "entry {} not {state} within {within:?}: {:?}",
                entry.0,
                self.seen(entry)
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn saw(&self, entry: OutboxId, state: OutboxState) {
        saw(&self.states, entry, state);
    }

    /// Every state `entry` went through, in order.
    fn seen(&self, entry: OutboxId) -> Vec<OutboxState> {
        self.states
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| *id == entry)
            .map(|(_, s)| *s)
            .collect()
    }

    /// A read-only session, the test account's label checked, in All Mail.
    async fn all_mail(&self) -> ReadSession {
        let mut session = open(&mut opener(&self.address, &self.wire)).await;
        session.examine(&self.all_mail).await.expect("EXAMINE");
        session
    }

    /// The copies of `message_id` in All Mail, found by `rfc822msgid:`,
    /// with their ids, labels and header.
    async fn copies(&self, session: &mut ReadSession, message_id: &str) -> Vec<Fetched> {
        let uids = session
            .uid_search(&format!("X-GM-RAW \"rfc822msgid:{message_id}\""))
            .await
            .expect("X-GM-RAW");
        if uids.is_empty() {
            return Vec::new();
        }
        let set = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let items = [
            Item::GmMsgId,
            Item::GmThrId,
            Item::GmLabels,
            Item::Flags,
            Item::Header,
        ];
        session.uid_fetch(&set, &items, None).await.expect("FETCH")
    }

    /// The one copy of `message_id`, once it holds every label of
    /// `labels`; fails with what it holds after `within`.
    async fn one_copy(&self, message_id: &str, labels: &[&str], within: Duration) -> Fetched {
        let mut session = self.all_mail().await;
        let start = Instant::now();
        loop {
            let mut copies = self.copies(&mut session, message_id).await;
            assert!(copies.len() <= 1, "{} copies in All Mail", copies.len());
            if let Some(copy) = copies.pop() {
                let has = copy.gm_labels.clone().unwrap_or_default();
                if labels.iter().all(|l| has.iter().any(|h| h == l)) {
                    let _ = session.logout().await;
                    return copy;
                }
                assert!(
                    start.elapsed() < within,
                    "the copy's labels are {has:?}, not all of {labels:?}"
                );
            } else {
                assert!(start.elapsed() < within, "no copy in All Mail");
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            // A search sees what Gmail filed since the EXAMINE only once
            // the mailbox is selected again.
            session.examine(&self.all_mail).await.expect("EXAMINE");
        }
    }

    fn smtp_messages(&self) -> u64 {
        self.wire
            .counts()
            .sent
            .get("SMTP MESSAGE")
            .copied()
            .unwrap_or(0)
    }

    /// What `status --wire` says of the product's sessions: no `EXPUNGE`
    /// in any form, no `CLOSE`, nothing the guards refused; and no entry
    /// the server deferred or refused.
    fn assert_clean(&self) {
        let counts = self.wire.counts();
        println!("the wire: {:?}", counts.sent);
        assert!(
            counts
                .sent
                .keys()
                .all(|verb| !verb.contains("EXPUNGE") && verb != "CLOSE"),
            "{:?}",
            counts.sent
        );
        assert!(counts.refused.is_empty(), "{:?}", counts.refused);
        let states = self.states.lock().unwrap();
        assert!(
            states
                .iter()
                .all(|(_, s)| !matches!(s, OutboxState::Deferred | OutboxState::Rejected)),
            "{states:?}"
        );
    }

    async fn stop(self) {
        let _ = self.controls.send(Control::Stop);
        tokio::time::timeout(PATIENCE, self.task)
            .await
            .expect("the runner stops")
            .expect("the runner's task");
    }
}

/// Envoyer: the message built, checked by [`only_to_itself`], its draft
/// and entry written in one job as the window's `send` does, `post`
/// rung.
pub(super) async fn envoyer(
    address: &str,
    storage: &StoreThread,
    post: &Post,
    letter: &Letter,
) -> Sent {
    let me = Mailbox::new(None, address);
    let draft = owl_compose::Draft {
        signature: letter.signature.clone(),
        formats: None,
        from: me.clone(),
        to: if letter.to { vec![me.clone()] } else { vec![] },
        cc: Vec::new(),
        bcc: if letter.bcc { vec![me.clone()] } else { vec![] },
        subject: letter.subject.clone(),
        text: format!(
            "{}: a mail of hocus-owl's Gmail tests (writing.md section 14).",
            letter.subject
        ),
        quote: None,
        in_reply_to: letter.answers.clone(),
        references: letter.answers.iter().cloned().collect(),
        attachments: Vec::new(),
        inline: Vec::new(),
        lang: owl_words::Lang::French,
    };
    only_to_itself(address, &draft).unwrap_or_else(|refused| panic!("{refused}"));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let stamp = Stamp {
        message_id: owl_compose::new_message_id(&me).unwrap(),
        date: owl_compose::local_date(now).unwrap(),
    };
    let built = owl_compose::build(&draft, &stamp, &Limits::GMAIL).unwrap();
    assert!(
        built
            .envelope
            .recipients
            .iter()
            .all(|r| same_address(r, address)),
        "the envelope holds another recipient"
    );
    let person = Person {
        name: None,
        address: address.to_owned(),
    };
    let fields = DraftFields {
        to: if letter.to {
            vec![person.clone()]
        } else {
            vec![]
        },
        bcc: if letter.bcc {
            vec![person.clone()]
        } else {
            vec![]
        },
        subject: draft.subject.clone(),
        text: draft.text.clone(),
        ..DraftFields::default()
    };
    let new = NewDraft {
        mode: if letter.answers.is_some() {
            DraftMode::Reply
        } else {
            DraftMode::New
        },
        conversation: None,
        answered: None,
        from: person,
        fields: fields.clone(),
        in_reply_to: draft.in_reply_to.clone(),
        references: draft.references.clone(),
    };
    let message_id = stamp.message_id.clone();
    let entry = storage
        .run(move |s| {
            let draft = s
                .create_draft(
                    &Who::user(),
                    &new,
                    &user_rights(),
                    &mut Pace::new(),
                    Instant::now(),
                )
                .unwrap()
                .draft;
            let send = NewSend {
                fields: &fields,
                message_id: &stamp.message_id,
                bytes: &built.bytes,
                with_bcc: None,
                from: &built.envelope.from,
                recipients: &built.envelope.recipients,
                sent_copy: SentCopy::ServerSaves,
            };
            s.enqueue(draft, &send).unwrap().0
        })
        .await
        .unwrap();
    post.ring();
    Sent { entry, message_id }
}

/// `entry` is `state` now: kept unless it was its last state seen.
fn saw(states: &Mutex<Vec<(OutboxId, OutboxState)>>, entry: OutboxId, state: OutboxState) {
    let mut seen = states.lock().unwrap();
    let last = seen.iter().rev().find(|(id, _)| *id == entry);
    if last.map(|(_, s)| *s) != Some(state) {
        seen.push((entry, state));
    }
}

/// A subject of its own, so that a test finds its mail alone.
pub(super) fn subject(what: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("hocus-owl test {what} {nanos}")
}

fn header_field(copy: &Fetched, name: &str) -> Option<String> {
    let header = String::from_utf8_lossy(copy.header.as_deref().unwrap_or_default()).into_owned();
    let prefix = format!("{}:", name.to_ascii_lowercase());
    header
        .split("\r\n")
        .find(|line| line.to_ascii_lowercase().starts_with(&prefix))
        .map(|line| line[prefix.len()..].trim().to_owned())
}

// --- The tests ---

/// The harness refuses any recipient but the test account, To, Cc or Bcc,
/// whatever its case; and a message to nobody. Needs no account: it runs
/// with the rest of the suite (CI leaves every `gmail::` test out).
#[test]
fn the_harness_refuses_any_other_recipient() {
    let account = "test.account@gmail.example";
    let me = Mailbox::new(None, account);
    let other = Mailbox::new(None, "someone@example.com");
    let draft = |to: Vec<Mailbox>, cc: Vec<Mailbox>, bcc: Vec<Mailbox>| owl_compose::Draft {
        signature: None,
        formats: None,
        from: me.clone(),
        to,
        cc,
        bcc,
        subject: "s".to_owned(),
        text: "t".to_owned(),
        quote: None,
        in_reply_to: None,
        references: Vec::new(),
        attachments: Vec::new(),
        inline: Vec::new(),
        lang: owl_words::Lang::French,
    };
    assert_eq!(
        only_to_itself(account, &draft(vec![me.clone()], vec![], vec![])),
        Ok(())
    );
    assert_eq!(
        only_to_itself(
            account,
            &draft(
                vec![Mailbox::new(None, "Test.Account@GMAIL.example")],
                vec![],
                vec![me.clone()]
            )
        ),
        Ok(())
    );
    for refused in [
        draft(vec![other.clone()], vec![], vec![]),
        draft(vec![me.clone()], vec![other.clone()], vec![]),
        draft(vec![me.clone()], vec![], vec![other.clone()]),
        draft(
            vec![Mailbox::new(None, "test.account+x@gmail.example")],
            vec![],
            vec![],
        ),
        draft(vec![], vec![], vec![]),
    ] {
        assert!(only_to_itself(account, &refused).is_err(), "{refused:?}");
    }
}

/// The limits Gmail announces: SMTP's `SIZE` after `EHLO`, as the bench's
/// responder says it, and IMAP's `APPENDLIMIT` after login, as the Gmail
/// layer does. The SMTP session signs in and quits: no `MAIL`.
#[tokio::test]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn gmail_announces_its_limits() {
    let address = address();
    let wire = Wire::default();
    let mut session = open(&mut opener(&address, &wire)).await;
    let caps = session.capability().await.expect("CAPABILITY").clone();
    let _ = session.logout().await;
    let append_limit = format!("APPENDLIMIT={}", owl_bench::APPENDLIMIT);
    assert!(caps.contains(&append_limit), "{caps:?}");

    let (token, _) = token(&address).await;
    let record = owl_smtp::Submission {
        from: address.clone(),
        recipients: vec![address.clone()],
        size: 0,
        blob: BlobHash([0; 32]),
    };
    let credentials = owl_smtp::Credentials::XOAuth2 {
        user: &address,
        token: token.expose(),
    };
    let smtp = owl_smtp::connect(&owl_smtp::Server::gmail(), &credentials, record, &wire)
        .await
        .unwrap_or_else(|e| panic!("signed in to smtp.gmail.com: {e}"));
    assert_eq!(smtp.size_limit(), Some(GMAIL_SIZE));
    const { assert!(GMAIL_SIZE > Limits::GMAIL.size) };
    smtp.quit().await.expect("QUIT");
    let counts = wire.counts();
    println!("the wire: {:?}", counts.sent);
    assert!(!counts.sent.contains_key("SMTP MAIL"), "{:?}", counts.sent);
    assert!(counts.refused.is_empty(), "{:?}", counts.refused);
}

/// A message to the test account's own address: held 10 s, submitted
/// once, found in All Mail by `rfc822msgid:` (one copy, labelled `\Sent`
/// and `\Inbox`: it arrived once), its Message-ID kept, `sent` here; then a
/// reply to it, in the same Gmail conversation. The delays are printed
/// (the catalogue's open questions 5 and 14).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_message_to_itself_arrives_once_and_its_reply_joins_it() {
    let sending = Sending::start(owl_smtp::Server::gmail()).await;

    let first = subject("send");
    let sent = sending
        .envoyer(&Letter {
            to: true,
            subject: first.clone(),
            ..Letter::default()
        })
        .await;
    let accepted = sending
        .until(sent.entry, OutboxState::Accepted, SENT_WITHIN)
        .await;
    let at = Instant::now();
    let copy = sending
        .one_copy(&sent.message_id, &["\\Sent", "\\Inbox"], PATIENCE)
        .await;
    println!(
        "accepted {accepted:?} after Envoyer; its copy in All Mail, \\Sent and \\Inbox, {:?} \
         after the 250",
        at.elapsed()
    );
    assert_eq!(
        header_field(&copy, "Message-ID").as_deref(),
        Some(format!("<{}>", sent.message_id).as_str()),
        "Gmail kept our Message-ID"
    );
    sending
        .until(sent.entry, OutboxState::Sent, SENT_WITHIN)
        .await;
    println!("sent here {:?} after the 250", at.elapsed());
    let seen = sending.seen(sent.entry);
    assert_eq!(seen.first(), Some(&OutboxState::Held), "{seen:?}");
    assert_eq!(seen.last(), Some(&OutboxState::Sent), "{seen:?}");
    assert!(
        seen.contains(&OutboxState::Accepted) && !seen.contains(&OutboxState::Unknown),
        "{seen:?}"
    );
    assert_eq!(sending.smtp_messages(), 1);
    let limits = sending
        .storage
        .run(|s| s.server_limits())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(limits.smtp_size, Some(GMAIL_SIZE), "the SIZE it announced");

    let reply = sending
        .envoyer(&Letter {
            to: true,
            subject: format!("Re: {first}"),
            answers: Some(sent.message_id.clone()),
            ..Letter::default()
        })
        .await;
    sending
        .until(reply.entry, OutboxState::Sent, SENT_WITHIN)
        .await;
    let answer = sending
        .one_copy(&reply.message_id, &["\\Sent"], PATIENCE)
        .await;
    assert_eq!(
        answer.gm_thrid, copy.gm_thrid,
        "the reply joins its conversation"
    );
    assert_eq!(
        header_field(&answer, "In-Reply-To").as_deref(),
        Some(format!("<{}>", sent.message_id).as_str())
    );
    assert_eq!(sending.smtp_messages(), 2);
    sending.assert_clean();
    sending.stop().await;
}

/// A message whose one recipient is in Bcc, the envelope alone (CONT-02):
/// what Gmail's copy holds (the catalogue's open question 14): a `Bcc:`
/// field Gmail wrote, no `To:`; one copy, in the inbox and Sent.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_bcc_in_the_envelope_alone() {
    let sending = Sending::start(owl_smtp::Server::gmail()).await;
    let sent = sending
        .envoyer(&Letter {
            bcc: true,
            subject: subject("bcc"),
            ..Letter::default()
        })
        .await;
    sending
        .until(sent.entry, OutboxState::Sent, SENT_WITHIN)
        .await;
    let copy = sending
        .one_copy(&sent.message_id, &["\\Sent", "\\Inbox"], PATIENCE)
        .await;
    let bcc = header_field(&copy, "Bcc");
    let to = header_field(&copy, "To");
    println!(
        "Gmail's copy: labels {:?}, a Bcc field: {}, a To field: {}",
        copy.gm_labels,
        bcc.is_some(),
        to.is_some()
    );
    // Gmail writes the envelope's Bcc into its own copy (seen on the
    // test account, 2026-11-24): the Sent copy says who was in Bcc, as a
    // plain server's APPENDed copy does (CONT-02); the recipients' copies
    // are the bytes we submitted, without it.
    assert!(
        bcc.as_deref()
            .is_some_and(|b| same_address(b, &sending.address)),
        "Gmail's copy names the Bcc recipient"
    );
    assert!(to.is_none(), "Gmail adds no To field");
    assert_eq!(sending.smtp_messages(), 1);
    sending.assert_clean();
    sending.stop().await;
}

/// The cut after the final dot, on Gmail itself (SYNC-20): the bench's
/// fault proxy, between us and `smtp.gmail.com`, holds every answer back
/// for a while; the dot's comes later than we wait for it, so the session
/// ends `unknown` though Gmail took the message. The check of All Mail
/// finds it: `sent`, submitted once, never again.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_cut_after_the_final_dot_is_settled_by_all_mail() {
    /// Each piece of Gmail's answers waits this long in the proxy…
    const HELD_BACK: Duration = Duration::from_secs(10);
    /// …and the final dot's answer is waited for this long: Gmail has
    /// it, and has answered, before the session gives up.
    const DOT: Duration = Duration::from_secs(6);
    let gmail: SocketAddr = tokio::net::lookup_host(("smtp.gmail.com", 465))
        .await
        .expect("smtp.gmail.com's address")
        .next()
        .expect("an address for smtp.gmail.com");
    let proxy = Proxy::smtp(gmail);
    proxy.delay(Direction::ToClient, HELD_BACK);
    let mut server = owl_smtp::Server::gmail().through(proxy.addr());
    server.timeouts = owl_smtp::Timeouts {
        connect: Duration::from_secs(120),
        answer: Duration::from_secs(60),
        dot: DOT,
    };
    let sending = Sending::start(server).await;
    let sent = sending
        .envoyer(&Letter {
            to: true,
            subject: subject("cut after the dot"),
            ..Letter::default()
        })
        .await;
    // The hold, every answer held back (about ten of them), then All
    // Mail's look: `unknown` turns `checking` at once.
    let took = sending
        .until(sent.entry, OutboxState::Sent, Duration::from_secs(8 * 60))
        .await;
    println!("sent here {took:?} after Envoyer");
    let seen = sending.seen(sent.entry);
    assert!(
        seen.contains(&OutboxState::Checking)
            && !seen.contains(&OutboxState::Accepted)
            && !seen.contains(&OutboxState::NotFound),
        "{seen:?}"
    );
    sending
        .one_copy(&sent.message_id, &["\\Sent"], PATIENCE)
        .await;
    assert_eq!(sending.smtp_messages(), 1, "submitted once");
    // Nothing more goes: the entry has ended.
    sending.post.ring();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(sending.smtp_messages(), 1, "never again");
    sending.assert_clean();
    sending.stop().await;
    drop(proxy);
}

/// An image's type from its first bytes, as the daemon reads it.
fn image_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        panic!("the signature's image is not a PNG, a JPEG nor a GIF")
    }
}

/// A PNG of 8×8, one colour: the logo when Gmail named its own by its
/// `https` address, which the window fetches at "La garder", not here.
fn our_logo() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 8, 8);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let pixels: Vec<u8> = (0..64).flat_map(|_| [142u8, 36, 98]).collect();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    out
}

/// The signature with a logo the maintainer set on the test account and
/// sent once from Gmail's page (2026-11-29), found in its sent mail as
/// "Reprendre ta signature de Gmail" finds it (richer-writing.md section
/// 2.2: a Message-ID of Gmail's, its block outside any quote, cleaned),
/// then sent with its logo, to the test account itself: the copy holds
/// the logo as a part its HTML names by `cid:`.
#[tokio::test(flavor = "current_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_signature_taken_from_gmail_s_sent_mail_goes_with_its_logo() {
    use mail_parser::MessageParser;
    use owl_sanitize::signature as clean;

    let sending = Sending::start(owl_smtp::Server::gmail()).await;
    let mut session = open(&mut opener(&sending.address, &sending.wire)).await;
    let sent_wire = wire_of(&mut session, Role::Sent).await;
    session.examine(&sent_wire).await.expect("EXAMINE");
    let uids = session.uid_search("ALL").await.expect("SEARCH");
    let newest: Vec<String> = uids.iter().rev().take(50).map(u32::to_string).collect();
    let mut fetched = session
        .uid_fetch(&newest.join(","), &[Item::Message], None)
        .await
        .expect("FETCH");
    session.unselect().await.expect("UNSELECT");
    let _ = session.logout().await;
    fetched.sort_by_key(|f| std::cmp::Reverse(f.uid));
    let found = fetched.iter().find_map(|f| {
        let raw = f.message.as_deref()?;
        let message = MessageParser::default().parse(raw)?;
        let by_gmail = message
            .message_id()
            .is_some_and(|id| id.to_ascii_lowercase().ends_with("@mail.gmail.com"));
        let block = owl_sanitize::gmail_block(&message.body_html(0)?).filter(|_| by_gmail)?;
        let cleaned = clean::clean(&block).ok()?;
        (!clean::image_sources(&cleaned.html).is_empty()).then(|| (cleaned, raw.to_vec()))
    });
    let (cleaned, raw) = found.expect("a mail Gmail's page sent with a signature with an image");
    let sources = clean::image_sources(&cleaned.html);
    let hosts: Vec<&str> = cleaned.remote.iter().map(|r| r.host.as_str()).collect();
    println!(
        "the signature's images: {} cid:, remote at {hosts:?}",
        sources.iter().filter(|s| s.starts_with("cid:")).count()
    );
    // A `cid:` logo from the mail's own part; an `https` one is the
    // window's to fetch, our own PNG in its place here.
    let message = MessageParser::default().parse(&raw[..]).unwrap();
    let first = sources[0].clone();
    let bytes = first
        .strip_prefix("cid:")
        .and_then(|cid| {
            message.parts().find(|p| {
                p.content_id()
                    .is_some_and(|id| id.trim_matches(['<', '>']).eq_ignore_ascii_case(cid))
            })
        })
        .map(|p| p.decoded().to_vec())
        .unwrap_or_else(our_logo);
    let reference = "logo.test@hocus-owl";
    let html = clean::keep(&cleaned.html, &|src| {
        (src == first).then(|| format!("cid:{reference}"))
    });
    assert!(html.contains(&format!("cid:{reference}")), "the logo kept");
    let signature = owl_compose::Signature {
        text: clean::plain(&html),
        html: Some(html),
        images: vec![owl_compose::SignatureImage {
            reference: reference.to_owned(),
            name: "logo".to_owned(),
            mime_type: image_type(&bytes).to_owned(),
            bytes: bytes.clone(),
        }],
    };

    let sent = sending
        .envoyer(&Letter {
            to: true,
            subject: subject("signature"),
            signature: Some(signature),
            ..Letter::default()
        })
        .await;
    sending
        .until(sent.entry, OutboxState::Sent, SENT_WITHIN)
        .await;
    let copy = sending
        .one_copy(&sent.message_id, &["\\Sent"], PATIENCE)
        .await;
    let mut session = sending.all_mail().await;
    let whole = session
        .uid_fetch(&copy.uid.to_string(), &[Item::Message], None)
        .await
        .expect("FETCH");
    let _ = session.logout().await;
    let raw = whole[0].message.clone().expect("its bytes");
    let message = MessageParser::default().parse(&raw[..]).unwrap();
    let html = message.body_html(0).expect("an HTML part").into_owned();
    let logo = message
        .parts()
        .find(|p| p.decoded() == &bytes[..])
        .expect("the logo's part");
    let cid = logo.content_id().expect("its Content-ID").to_owned();
    assert!(
        html.contains(&format!("cid:{}", cid.trim_matches(['<', '>']))),
        "the HTML names the logo's part"
    );
    sending.assert_clean();
    sending.stop().await;
}
