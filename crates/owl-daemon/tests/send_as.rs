//! Gmail's send-as aliases (richer-writing.md section 3, #103): the
//! addresses he types are checked by a mail he sends from each; the
//! responder files Gmail's copy in Sent, its `From:` rewritten as Gmail
//! does for an address it does not send from (SYNC-24). Kept, the alias
//! is offered; rewritten, it stops being offered. The mail leaves from the
//! alias: `From:`, `MAIL FROM` and its Message-ID's domain.

use std::time::{Duration, Instant};

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy, Smtp, SmtpSetup};
use owl_config::{AddressState, Presence, SendAddress, SignInMethod};
use owl_link::{
    CallError, Client, DraftFieldsLine, DraftRequest, Problem, Request, SettingsRequest, SyncState,
};
use owl_types::{DraftId, DraftMode, Origin, OutboxId, OutboxState};

use crate::common::{Bench, id};

const ADDRESS: &str = "_adalovelace@gmail.com";
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
/// Verified in Gmail's settings.
const CONTACT: &str = "_ada.contact@gmail.com";
/// Not, or no longer.
const FACTURES: &str = "_ada.factures@gmail.com";
const PATIENCE: Duration = Duration::from_secs(90);

fn typed(address: &str) -> SendAddress {
    SendAddress {
        address: address.to_owned(),
        name: "Ada, contact".to_owned(),
        signature: String::new(),
        default: false,
        state: AddressState::Checking,
    }
}

/// `set_account` with its `addresses` only.
fn set_addresses(addresses: Vec<SendAddress>) -> Request {
    Request::Settings(SettingsRequest::SetAccount {
        account: id("travail"),
        name: None,
        colour: None,
        presence: None,
        set_apart_secrets: None,
        set_apart_confidential: None,
        agents_do: None,
        archive_folder: None,
        display_name: None,
        signature: None,
        imap: None,
        smtp: None,
        smtp_tls: None,
        user: None,
        addresses: Some(addresses),
    })
}

async fn addresses(client: &Client) -> Vec<SendAddress> {
    let accounts = client.accounts().await.unwrap();
    accounts.accounts[0]
        .settings
        .clone()
        .expect("the window reads the settings")
        .addresses
}

/// "Vérifier en t'envoyant un mail": a new message from `from` to the
/// account's own address, sent.
async fn check_by_mail(window: &Client, from: &str) -> OutboxId {
    send_from(window, from, ADDRESS).await
}

/// A new message from `from` to `to`, sent.
async fn send_from(window: &Client, from: &str, to: &str) -> OutboxId {
    let opened = window
        .draft_open(id("travail"), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let draft = DraftId(opened.draft);
    window
        .call(Request::Draft(DraftRequest::DraftFrom {
            account: id("travail"),
            draft,
            from: from.to_owned(),
        }))
        .await
        .unwrap();
    let fields = DraftFieldsLine {
        to: vec![owl_link::Person {
            name: None,
            address: to.to_owned(),
        }],
        subject: "Vérification".to_owned(),
        text: "Cette adresse part-elle ?".to_owned(),
        ..DraftFieldsLine::default()
    };
    window
        .draft_save(id("travail"), draft, fields)
        .await
        .unwrap();
    OutboxId(window.send(id("travail"), draft).await.unwrap().entry)
}

/// A mail Gmail's page wrote from `from`: its Message-ID is Gmail's own.
fn sent_by_gmail(from: &str, message_id: &str) -> Vec<u8> {
    format!(
        "From: Ada Lovelace <{from}>\r\nTo: Bob <bob@client.example>\r\n\
         Subject: Devis\r\nDate: Sun, 01 Nov 2026 09:00:00 +0000\r\n\
         Message-ID: <{message_id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=UTF-8\r\n\r\nVoici le devis.\r\n"
    )
    .into_bytes()
}

async fn refused(client: &Client, request: Request) -> Problem {
    match client.call(request).await {
        Err(CallError::Answer(problem)) => problem,
        other => panic!("not refused: {other:?}"),
    }
}

/// A Gmail account "Travail" at `$address` (signed in as `$identity`),
/// its mailbox seeded by `$seed`, Gmail sending from `$verified`: added,
/// copied, up to date.
macro_rules! world {
    ($bench:ident, $daemon:ident, $smtp:ident, $window:ident,
     $identity:expr, $address:expr, $verified:expr, |$dovecot:ident| $seed:block) => {
        let $bench = Bench::new();
        let bus = $bench.sandbox.bus();
        let $dovecot = $bench.sandbox.gmail_dovecot();
        $seed
        let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, $identity)]);
        let proxy = Proxy::gmail(
            $dovecot.addr(),
            Gmail::new(Locale::French).tokens(goa.tokens()),
        );
        let $smtp = Smtp::gmail(
            SmtpSetup {
                tokens: goa.tokens().clone(),
                ..SmtpSetup::default()
            },
            &proxy,
            &$dovecot,
        );
        $smtp.send_as($address, $verified);
        let certificate = $bench.sandbox.root().join("smtp.der");
        std::fs::write(&certificate, $smtp.certificate_der()).unwrap();
        let (imap, submission) = (proxy.addr().to_string(), $smtp.addr().to_string());
        let certificate = certificate.to_string_lossy().into_owned();
        let vars = [
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", imap.as_str()),
            ("OWL_TEST_SMTP", submission.as_str()),
            ("OWL_TEST_SMTP_CERT", certificate.as_str()),
        ];
        let $daemon = $bench.start_with(&vars).await;
        let $window = $daemon.connect(Origin::Window, None).await;
        $window
            .add_account(
                "Travail",
                $address,
                SignInMethod::Goa,
                Presence::Notify,
                None,
            )
            .await
            .unwrap_or_else(|e| panic!("not added: {e}\n{}", $daemon.log()));
        $window.start_copy(id("travail")).await.unwrap();
        let deadline = Instant::now() + PATIENCE;
        loop {
            let status = $window.status().await.unwrap();
            if status.accounts[0].sync.as_ref().map(|s| s.state) == Some(SyncState::UpToDate) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "never up to date\n{}",
                $daemon.log()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
}

#[tokio::test]
async fn a_typed_alias_is_offered_when_its_copy_keeps_it_and_dropped_when_rewritten() {
    world!(
        bench,
        daemon,
        smtp,
        window,
        IDENTITY,
        ADDRESS,
        &[CONTACT],
        |dovecot| {
            dovecot.seed(
                "Sent",
                &sent_by_gmail("ada@ondine.example", "CAc1@mail.gmail.com"),
            );
        }
    );

    // Choice 5: an address at another provider is refused, in words, even
    // one Gmail sent from: a gmail.com account has no domain of its own.
    let problem = refused(&window, set_addresses(vec![typed("ada@ondine.example")])).await;
    assert!(problem.words.contains("January 2027"), "{problem:?}");
    // Typed, never offered before its check, whatever the window asks.
    let mut asked = vec![typed(CONTACT), typed(FACTURES)];
    asked[1].state = AddressState::Offered;
    window.call(set_addresses(asked)).await.unwrap();
    let states: Vec<AddressState> = addresses(&window).await.iter().map(|a| a.state).collect();
    assert_eq!(states, [AddressState::Checking, AddressState::Checking]);
    // An address it does not send from is no From.
    let opened = window
        .draft_open(id("travail"), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    assert_eq!(opened.from.address, ADDRESS);
    assert!(
        window
            .call(Request::Draft(DraftRequest::DraftFrom {
                account: id("travail"),
                draft: DraftId(opened.draft),
                from: "_camille@gmail.com".to_owned(),
            }))
            .await
            .is_err()
    );

    let kept = check_by_mail(&window, CONTACT).await;
    let rewritten = check_by_mail(&window, FACTURES).await;
    let deadline = Instant::now() + PATIENCE;
    loop {
        let now = addresses(&window).await;
        if now[0].state == AddressState::Offered && now[1].state == AddressState::Rewritten {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{now:?} ({kept:?}, {rewritten:?})\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    // It left from the alias: From, MAIL FROM, the Message-ID's domain.
    let received = smtp.messages();
    assert_eq!(received.len(), 2, "{received:#?}");
    for (message, alias) in received.iter().zip([CONTACT, FACTURES]) {
        let text = String::from_utf8_lossy(&message.bytes);
        assert!(
            text.contains(&format!("From: Ada, contact <{alias}>"))
                || text.contains(&format!("From: \"Ada, contact\" <{alias}>")),
            "{text}"
        );
        assert!(text.contains("@gmail.com>\r\n"), "{text}");
        assert!(!text.contains("hocus"), "{text}");
    }
    let lines = smtp.lines();
    for alias in [CONTACT, FACTURES] {
        assert!(
            lines
                .iter()
                .any(|l| l.line.starts_with(&format!("MAIL FROM:<{alias}>"))),
            "{lines:#?}"
        );
    }
    // Nothing of an address in the log.
    assert!(!daemon.log().contains(FACTURES), "{}", daemon.log());
    daemon.stop().await;
}

/// A Google Workspace account (#195): its other domains are known only by
/// Gmail sending from them, so one is offered once Envoyés holds a mail
/// Gmail wrote from it, and he ticks it.
#[tokio::test]
async fn a_workspace_s_other_domain_is_offered_once_gmail_sent_from_it() {
    const OWN: &str = "ada@lovelace.example";
    /// At the Workspace's alias domain, Gmail already sent from it.
    const ANALYTIQUE: &str = "ada@analytique.example";
    world!(
        bench,
        daemon,
        smtp,
        window,
        OWN,
        OWN,
        &[ANALYTIQUE],
        |dovecot| {
            dovecot.seed("Sent", &sent_by_gmail(ANALYTIQUE, "CAw1@mail.gmail.com"));
        }
    );

    // Listed in the settings, for him to tick.
    let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    let found: Vec<String> = reader
        .found_aliases(OWN)
        .unwrap()
        .into_iter()
        .map(|f| f.address)
        .collect();
    assert_eq!(found, [ANALYTIQUE]);
    // Another domain Gmail never sent from: refused, in words.
    let problem = refused(&window, set_addresses(vec![typed("ada@moteur.example")])).await;
    assert!(problem.words.contains("already sent"), "{problem:?}");
    // "Proposer": offered at once, then in De.
    let mut proposed = typed(ANALYTIQUE);
    proposed.state = AddressState::Offered;
    window.call(set_addresses(vec![proposed])).await.unwrap();
    let now: Vec<(String, AddressState)> = addresses(&window)
        .await
        .into_iter()
        .map(|a| (a.address, a.state))
        .collect();
    assert_eq!(now, [(ANALYTIQUE.to_owned(), AddressState::Offered)]);
    let sent = send_from(&window, ANALYTIQUE, "bob@client.example").await;

    // It left with that From, and Gmail's copy kept it: still offered.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let copied = crate::outbox::state_of(&bench, sent) == OutboxState::Sent;
        if copied
            && smtp.messages().len() == 1
            && addresses(&window).await[0].state == AddressState::Offered
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{sent:?} not sent\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let text = String::from_utf8_lossy(&smtp.messages()[0].bytes).into_owned();
    assert!(
        text.contains(&format!("From: Ada, contact <{ANALYTIQUE}>"))
            || text.contains(&format!("From: \"Ada, contact\" <{ANALYTIQUE}>")),
        "{text}"
    );
    assert!(
        smtp.lines()
            .iter()
            .any(|l| l.line.starts_with(&format!("MAIL FROM:<{ANALYTIQUE}>"))),
        "{:#?}",
        smtp.lines()
    );
    assert!(!daemon.log().contains(ANALYTIQUE), "{}", daemon.log());
    daemon.stop().await;
}

/// A newsletter written to the alias, offering to unsubscribe by mail only.
fn newsletter_to(alias: &str) -> Vec<u8> {
    format!(
        "From: La Lettre <lettre@news.example>\r\nTo: <{alias}>\r\n\
         List-Id: La Lettre <lettre.news.example>\r\n\
         List-Unsubscribe: <mailto:desinscription@news.example?subject=Stop%20la%20lettre&cc=x@news.example>\r\n\
         Subject: Novembre\r\nDate: Mon, 23 Nov 2026 08:00:00 +0000\r\n\
         Message-ID: <lettre1@news.example>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=UTF-8\r\n\r\nBonjour.\r\n"
    )
    .into_bytes()
}

/// Unsubscribing by mail (gmail-misses.md section 1.2): a real send
/// through the outbox, to the list's address with the URI's subject only,
/// from the alias the newsletter was written to, as a reply would be.
#[tokio::test]
async fn unsubscribing_by_mail_sends_from_the_alias_the_newsletter_came_to() {
    world!(
        bench,
        daemon,
        smtp,
        window,
        IDENTITY,
        ADDRESS,
        &[CONTACT],
        |dovecot| {
            dovecot.seed("INBOX", &newsletter_to(CONTACT));
        }
    );
    window
        .call(set_addresses(vec![typed(CONTACT)]))
        .await
        .unwrap();
    check_by_mail(&window, CONTACT).await;
    let deadline = Instant::now() + PATIENCE;
    while addresses(&window).await[0].state != AddressState::Offered {
        assert!(Instant::now() < deadline, "never offered\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let message = {
        let db = rusqlite::Connection::open_with_flags(
            bench.store_dir("travail").join(owl_store::DATABASE),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let found: i64 = db
            .query_row(
                "SELECT id FROM messages WHERE message_id = 'lettre1@news.example'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        owl_types::LocalId(found)
    };

    let held = window.unsubscribe(id("travail"), message).await.unwrap();
    assert_eq!(held.way, "mail");
    assert_eq!(held.to.as_deref(), Some("desinscription@news.example"));
    let entry = OutboxId(held.entry.expect("its outbox entry"));
    let deadline = Instant::now() + PATIENCE;
    while crate::outbox::state_of(&bench, entry) != OutboxState::Sent {
        assert!(
            Instant::now() < deadline,
            "not sent: {}\n{}",
            crate::outbox::state_of(&bench, entry),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let received = smtp.messages();
    let sent = received
        .iter()
        .map(|m| String::from_utf8_lossy(&m.bytes).into_owned())
        .find(|text| text.contains("desinscription@news.example"))
        .unwrap_or_else(|| panic!("{received:#?}"));
    assert!(sent.contains("Subject: Stop la lettre\r\n"), "{sent}");
    assert!(sent.contains(&format!("<{CONTACT}>")), "{sent}");
    // The URI's other fields are dropped (RFC 6068's cc).
    assert!(!sent.contains("x@news.example"), "{sent}");
    let lines = smtp.lines();
    assert!(
        lines
            .iter()
            .filter(|l| l.line.starts_with(&format!("MAIL FROM:<{CONTACT}>")))
            .count()
            == 2,
        "{lines:#?}"
    );
    daemon.stop().await;
}
