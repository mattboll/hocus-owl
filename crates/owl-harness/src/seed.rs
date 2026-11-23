//! Invented mail, stored before the background process runs: written by
//! us, addresses in `example.com` and `.example`.

use std::num::NonZeroU32;

use owl_store::{Address, AddressRole, Content, DateSource, Fetch, NewMessage, Options, Store};
use owl_types::{GmMsgId, LocalId, Uid, UidValidity};

use crate::{Bench, id};

/// Where the seeded mail is, as on Gmail.
const ALL_MAIL: &str = "[Gmail]/All Mail";

/// Who the seeded mail is for, as its facts need it.
fn mail_for() -> owl_facts::Account {
    owl_facts::Account {
        address: "owl@owl.example".to_owned(),
        server: owl_facts::Server::Gmail,
    }
}

/// Invented message `n` of an account.
pub(crate) struct Mail {
    raw: Vec<u8>,
    n: u64,
    /// As its header says it: an account's own.
    message_id: String,
    subject: String,
    sender: String,
}

const SUBJECTS: [&str; 6] = [
    "Réunion de lundi",
    "Devis pour la cuisine",
    "Votre colis arrive demain",
    "Ordre du jour du conseil",
    "Photos du week-end",
    "Facture de novembre",
];
const SENDERS: [&str; 4] = [
    "Ada Lovelace",
    "Grace Hopper",
    "Alan Turing",
    "Katherine Johnson",
];

impl Mail {
    pub(crate) fn new(account: &str, n: u64) -> Mail {
        let subject = format!("{} ({n})", SUBJECTS[n as usize % SUBJECTS.len()]);
        let sender = SENDERS[n as usize % SENDERS.len()].to_owned();
        let message_id = format!("<{account}.{n}@owl.example>");
        let raw = format!(
            "From: {sender} <sender{n}@example.com>\r\nTo: <{account}@example.com>\r\n\
             Subject: {subject}\r\nMessage-ID: {message_id}\r\n\
             Date: Tue, 14 Nov 2023 22:13:20 +0000\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\nBonjour,\r\n\r\n{}\r\n",
            "Un message inventé pour les tests de hocus-owl. ".repeat(40)
        );
        Mail {
            raw: raw.into_bytes(),
            n,
            message_id,
            subject,
            sender,
        }
    }

    pub(crate) fn message(&self) -> NewMessage<'_> {
        NewMessage {
            content: Content::Full(&self.raw),
            gm_msgid: Some(GmMsgId(1_780_000_000_000_000_000 + self.n)),
            gm_thrid: Some(1_780_000_000_000_000_000 + self.n),
            internal_date: 1_700_000_000 + self.n as i64 * 60,
            date: Some(1_700_000_000),
            date_source: DateSource::Header,
            message_id: Some(self.message_id.clone()),
            subject: self.subject.clone(),
            sender: self.sender.clone(),
            flags: Vec::new(),
            locations: vec![Uid {
                mailbox: ALL_MAIL.to_owned(),
                validity: UidValidity(NonZeroU32::new(7).unwrap()),
                uid: NonZeroU32::new(self.n as u32).unwrap(),
            }],
            labels: vec!["\\Inbox".to_owned()],
            addresses: vec![Address {
                role: AddressRole::From,
                name: Some(self.sender.clone()),
                address: format!("sender{}@example.com", self.n),
            }],
            attachments: Vec::new(),
            visible_text: "Bonjour, un message inventé.".to_owned(),
            fetch: None,
            ..NewMessage::default()
        }
    }
}

/// Mail stored as the copy would, before the background process runs.
pub struct Seeder {
    store: Store,
    n: u32,
}

impl Seeder {
    pub fn open(bench: &Bench, account: &str) -> Seeder {
        let store = Store::open(&bench.store_dir(account), &id(account), Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"));
        Seeder { store, n: 0 }
    }

    /// `raw` stored as the copy would, alone in its Gmail conversation,
    /// in the inbox and labelled Clients.
    pub fn put(&mut self, raw: &[u8]) -> LocalId {
        self.n += 1;
        let n = self.n;
        let date = 1_790_000_000 + i64::from(n) * 3_600;
        let fetch = Fetch {
            mailbox: ALL_MAIL.to_owned(),
            uidvalidity: 7,
            uid: n,
            day: "2026-09-21".to_owned(),
        };
        let mut message = owl_sync::whole(raw, date, fetch, &mail_for());
        message.gm_msgid = Some(GmMsgId(1_790_000_000_000_000_000 + u64::from(n)));
        message.gm_thrid = Some(1_790_000_000_000_000_000 + u64::from(n));
        message.locations = vec![Uid {
            mailbox: ALL_MAIL.to_owned(),
            validity: UidValidity(NonZeroU32::new(7).unwrap()),
            uid: NonZeroU32::new(n).unwrap(),
        }];
        message.labels = vec!["\\Inbox".to_owned(), "Clients".to_owned()];
        self.store.put(&message).unwrap().id()
    }

    /// Every message checked under the rules of today, `apart` set apart
    /// as a secret (what the writer's check decides as it stores).
    pub fn verdicts(self, bench: &Bench, account: &str, apart: &[LocalId]) {
        drop(self.store);
        let version = owl_apart::Rules::builtin().unwrap().version();
        let db = rusqlite::Connection::open(bench.store_dir(account).join("store.sqlite")).unwrap();
        db.execute_batch(&format!(
            "UPDATE meta SET apart_version = {version};
             UPDATE messages SET apart_version = {version}, apart = 0;"
        ))
        .unwrap();
        for id in apart {
            db.execute("UPDATE messages SET apart = 1 WHERE id = ?1", [id.0])
                .unwrap();
        }
    }
}

/// `text` with CRLF line ends, as mail is.
pub fn crlf(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .into_bytes()
}
