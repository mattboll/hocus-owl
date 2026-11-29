//! Gmail's send-as aliases (richer-writing.md section 3, #103): the
//! addresses he types are checked by a mail he sends from each; the
//! responder files Gmail's copy in Sent, its `From:` rewritten as Gmail
//! does for an address it does not send from (SYNC-24). Kept, the alias
//! is offered; rewritten, it stops being offered. The mail leaves from the
//! alias: `From:`, `MAIL FROM` and its Message-ID's domain.

use std::time::{Duration, Instant};

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy, Smtp, SmtpSetup};
use owl_config::{AddressState, Presence, SendAddress, SignInMethod};
use owl_link::{CallError, Client, DraftFieldsLine, Request, SyncState};
use owl_types::{DraftId, DraftMode, Origin, OutboxId};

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
    Request::SetAccount {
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
    }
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
    let opened = window
        .draft_open(id("travail"), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let draft = DraftId(opened.draft);
    window
        .call(Request::DraftFrom {
            account: id("travail"),
            draft,
            from: from.to_owned(),
        })
        .await
        .unwrap();
    let fields = DraftFieldsLine {
        to: vec![owl_link::Person {
            name: None,
            address: ADDRESS.to_owned(),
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

#[tokio::test]
async fn a_typed_alias_is_offered_when_its_copy_keeps_it_and_dropped_when_rewritten() {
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
    smtp.send_as(ADDRESS, &[CONTACT]);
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
    let window = daemon.connect(Origin::Window, None).await;
    window
        .add_account(
            "Travail",
            ADDRESS,
            SignInMethod::Goa,
            Presence::Notify,
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    window.start_copy(id("travail")).await.unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = window.status().await.unwrap();
        if status.accounts[0].sync.as_ref().map(|s| s.state) == Some(SyncState::UpToDate) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never up to date\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Choice 5: an address at another provider is refused, in words.
    let refused = window
        .call(set_addresses(vec![typed("ada@ondine.example")]))
        .await;
    match refused {
        Err(CallError::Answer(problem)) => {
            assert!(problem.words.contains("January 2027"), "{problem:?}")
        }
        other => panic!("not refused: {other:?}"),
    }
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
            .call(Request::DraftFrom {
                account: id("travail"),
                draft: DraftId(opened.draft),
                from: "_camille@gmail.com".to_owned(),
            })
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
