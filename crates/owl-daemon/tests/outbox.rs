//! The background process sends its accounts' outboxes (writing.md
//! sections 6 and 12; ticket 7.7): a Gmail account, copied through the
//! proxy's Gmail layer, submits to the tests' responder (`OWL_TEST_SMTP`,
//! trusted by `OWL_TEST_SMTP_CERT` alone), which files the message into
//! Sent as Gmail does. An entry written while the daemon was stopped is
//! held again for the whole delay once it runs, given once, found in All
//! Mail, and its SMTP verbs are counted by `hocus-owl status --wire`.

use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy, Smtp, SmtpSetup};
use owl_config::{Presence, SignInMethod};
use owl_link::SyncState;
use owl_store::{
    Audience, DraftFields, NewDraft, NewSend, Options, Pace, Person, Rights, Store, Who,
};
use owl_types::{AgentsDo, DraftMode, Origin, OutboxState, SentCopy};

use crate::common::{Bench, id};

const ADDRESS: &str = "adalovelace@gmail.com";
const IDENTITY: &str = "Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
const BOB: &str = "bob@example.org";
/// Envoyer's undo delay, which the background process does not shorten.
const HOLD: Duration = Duration::from_secs(10);
const PATIENCE: Duration = Duration::from_secs(90);

fn message(message_id: &str) -> Vec<u8> {
    format!(
        "From: Ada Lovelace <{ADDRESS}>\r\nTo: {BOB}\r\nSubject: Compte rendu\r\n\
         Message-ID: <{message_id}>\r\nDate: Mon, 23 Nov 2026 09:00:00 +0100\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nLe point.\r\n"
    )
    .into_bytes()
}

/// Envoyer, written into the stopped daemon's store as the window's
/// `send` writes it: the draft, its bytes, the entry held.
fn envoyer(bench: &Bench, message_id: &str) -> owl_types::OutboxId {
    let mut store = Store::open(
        &bench.store_dir("travail"),
        &id("travail"),
        Options::default(),
    )
    .expect("the store opens");
    let person = |address: &str| Person {
        name: None,
        address: address.to_owned(),
    };
    let fields = DraftFields {
        to: vec![person(BOB)],
        subject: "Compte rendu".to_owned(),
        text: "Le point.".to_owned(),
        ..DraftFields::default()
    };
    let draft = store
        .create_draft(
            &Who::user(),
            &NewDraft {
                mode: DraftMode::New,
                conversation: None,
                answered: None,
                from: person(ADDRESS),
                fields: fields.clone(),
                in_reply_to: None,
                references: Vec::new(),
            },
            &Rights {
                account: "Travail",
                agents_on: false,
                agents_do: AgentsDo::Read,
                agents_read: &Audience::User,
            },
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .draft;
    let bytes = message(message_id);
    store
        .enqueue(
            draft,
            &NewSend {
                fields: &fields,
                message_id,
                bytes: &bytes,
                with_bcc: None,
                from: ADDRESS,
                recipients: &[BOB.to_owned()],
                sent_copy: SentCopy::ServerSaves,
            },
        )
        .unwrap()
        .0
}

fn state_of(bench: &Bench, entry: owl_types::OutboxId) -> OutboxState {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let state: String = db
        .query_row("SELECT state FROM outbox WHERE id = ?1", [entry.0], |r| {
            r.get(0)
        })
        .unwrap();
    OutboxState::parse(&state).unwrap()
}

#[tokio::test]
async fn a_send_left_held_goes_once_after_the_whole_hold_and_status_counts_its_verbs() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let smtp = Smtp::gmail(
        SmtpSetup {
            tokens: goa.tokens().clone(),
            ..SmtpSetup::default()
        },
        &proxy,
        &dovecot,
    );
    let certificate = bench.sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    let (imap, submission) = (proxy.addr().to_string(), smtp.addr().to_string());
    let certificate = certificate.to_string_lossy().into_owned();
    let vars = [
        ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
        ("OWL_TEST_IMAP", imap.as_str()),
        ("OWL_TEST_SMTP", submission.as_str()),
        ("OWL_TEST_SMTP_CERT", certificate.as_str()),
    ];
    let daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    client
        .add_account(
            "Travail",
            ADDRESS,
            SignInMethod::Goa,
            Presence::Notify,
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    client.start_copy(id("travail")).await.unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = client.status().await.unwrap();
        let sync = status.accounts[0].sync.clone().unwrap();
        if sync.state == SyncState::UpToDate {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never up to date\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(client);
    daemon.stop().await;

    let message_id = "4f1c2a@gmail.com";
    let entry = envoyer(&bench, message_id);
    let started = Instant::now();
    let daemon = bench.start_with(&vars).await;
    let deadline = Instant::now() + PATIENCE;
    while state_of(&bench, entry) != OutboxState::Sent {
        assert!(
            Instant::now() < deadline,
            "not sent: {}\n{}",
            state_of(&bench, entry),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let received = smtp.messages();
    assert_eq!(received.len(), 1, "{received:#?}");
    assert_eq!(received[0].bytes, message(message_id));
    assert!(
        received[0].at >= started + HOLD,
        "not held again for the whole delay"
    );
    assert!(
        !proxy.commands().iter().any(|c| c.verb == "APPEND"),
        "an APPEND on Gmail"
    );

    let out = bench
        .sandbox
        .ours("hocus-owl")
        .args(["status", "--wire"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    println!("$ hocus-owl status --wire\n{said}");
    assert!(out.status.success(), "{said}");
    for verb in [
        "SMTP MAIL 1",
        "SMTP RCPT 1",
        "SMTP DATA 1",
        "SMTP MESSAGE 1",
    ] {
        assert!(said.contains(verb), "{verb}: {said}");
    }
    assert!(said.contains("  Refused: none.\n"), "{said}");
    assert!(!daemon.log().contains(BOB), "{}", daemon.log());
    daemon.stop().await;
}
