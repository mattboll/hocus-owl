//! Drafts and the outbox through the link (writing.md, section 12; ticket
//! 7.8, under the MVP cut): a Gmail account copied through the proxy's
//! Gmail layer, its sends submitted to the tests' responder. Each request
//! with a `window`, a `cli` and an `mcp` hello: an agent writes no draft,
//! only the window sends and discards. The `draft` and `outbox` events in
//! order for a draft saved, a send held, cancelled (by Annuler and by the
//! bar) and sent once; a discard holds back no gesture after it (#112); an
//! unknown field still ignored. A plain account (opening.md section 3.5)
//! on Dovecot without the layer: sent through STARTTLS with its `user`
//! (a server without STARTTLS said in the account's state until it offers
//! it), its copy appended to Sent with its Bcc; one without a server to
//! send through refused in words.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use owl_bench::{
    Act, FakeGoa, Gmail, GoaAccount, Locale, PASSWORD, Proxy, Smtp, SmtpSetup, SmtpTls, Step, USER,
};
use owl_config::{AddressState, Presence, SendAddress, SignInMethod};
use owl_link::{
    CallError, Client, DraftFieldsLine, DraftRequest, Event, GestureRequest, OutboxAction, Person,
    Problem, RecordState, Request, ServerLine, SettingsRequest, SyncState,
};
use owl_secrets::{Keyring, Secret};
use owl_types::{
    ConversationId, DraftId, DraftMode, DraftState, Gesture, GestureKind, LeftOut, LocalId, Origin,
    OutboxId, OutboxState,
};

use crate::common::{Bench, Daemon, HOLD, id};

const ADDRESS: &str = "_adalovelace@gmail.com";
pub(crate) const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
pub(crate) const GOA_ID: &str = "account_1763000000_0";
pub(crate) const BOB: &str = "bob@example.org";
/// An alias at Google's domain, with its own signature (CONT-36).
const CONTACT: &str = "_ada.contact@gmail.com";
const CONTACT_SIGNATURE: &str = "Le contact d'Ada";
const PATIENCE: Duration = Duration::from_secs(90);

/// Envoyer's hold as the bench sets it, as the events say it.
fn hold_ms() -> u64 {
    u64::try_from(HOLD.as_millis()).unwrap()
}

/// The daemon started with `vars`, the Gmail account added and copied.
pub(crate) async fn copied(bench: &Bench, vars: &[(&str, &str)]) -> Daemon {
    let daemon = bench.start_with(vars).await;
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
        if status.accounts[0].sync.as_ref().map(|s| s.state) == Some(SyncState::UpToDate) {
            return daemon;
        }
        assert!(
            Instant::now() < deadline,
            "never up to date\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A copied message's local id and conversation, by its Message-ID.
fn message(bench: &Bench, message_id: &str) -> (LocalId, ConversationId) {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row(
        "SELECT id, coalesce(thread, -id) FROM messages WHERE message_id LIKE ?1",
        [format!("%{message_id}%")],
        |r| Ok((LocalId(r.get(0)?), ConversationId::from_key(r.get(1)?))),
    )
    .unwrap()
}

async fn refused(client: &Client, request: Request) -> Problem {
    match client.call(request).await {
        Err(CallError::Answer(problem)) => problem,
        other => panic!("not refused: {other:?}"),
    }
}

fn person(address: &str) -> Person {
    Person {
        name: None,
        address: address.to_owned(),
    }
}

pub(crate) fn fields(to: &str, subject: &str, text: &str) -> DraftFieldsLine {
    DraftFieldsLine {
        to: vec![person(to)],
        subject: subject.to_owned(),
        text: text.to_owned(),
        ..DraftFieldsLine::default()
    }
}

/// What a `draft` or `outbox` event says, for comparing their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Draft(i64, DraftState),
    Outbox(i64, OutboxState),
}

/// The `draft` and `outbox` events until `done` holds of those read, each
/// state once in a row; the others skipped.
async fn said_until(client: &Client, said: &mut Vec<Said>, done: impl Fn(&[Said]) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done(said) {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = match tokio::time::timeout(left, client.next_event()).await {
            Ok(Some(event)) => event,
            Ok(None) => panic!("the link ended"),
            Err(_) => panic!("not said in time: {said:?}"),
        };
        let next = match event {
            Event::Draft(e) => Said::Draft(e.draft, e.state),
            Event::Outbox(e) => {
                if e.state == OutboxState::Held {
                    assert_eq!(e.hold_ms, Some(hold_ms()), "{e:?}");
                }
                Said::Outbox(e.entry, e.state)
            }
            _ => continue,
        };
        if said.last() != Some(&next) {
            said.push(next);
        }
    }
}

#[tokio::test]
async fn each_draft_request_through_the_link_with_each_hello() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let vars = [
        ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
        ("OWL_TEST_IMAP", imap.as_str()),
    ];
    let daemon = copied(&bench, &vars).await;
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    let cli = daemon.connect(Origin::Cli, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    window.subscribe(account.clone(), 0).await.unwrap();
    let (lunch, c1) = message(&bench, "three-1@example.com");
    let (_, c2) = message(&bench, "three-2@example.org");

    // Répondre: the fields resolved by owl-compose from Alice's message,
    // the account's address as From.
    let reply = window
        .draft_open(
            account.clone(),
            DraftMode::Reply,
            Some(c1),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    assert!(reply.created);
    assert_eq!(
        (reply.mode, reply.state, reply.answered, reply.conversation),
        (DraftMode::Reply, DraftState::Open, Some(lunch), Some(c1))
    );
    assert_eq!(reply.from.address, ADDRESS);
    assert_eq!(
        reply.fields.to,
        [Person {
            name: Some("Alice Martin".to_owned()),
            address: "alice@example.com".to_owned(),
        }]
    );
    assert_eq!(reply.fields.subject, "Re: Lunch on Friday?");
    assert!(reply.fields.text.is_empty() && reply.attachments.is_empty());
    let draft = DraftId(reply.draft);
    // The conversation's draft, not a second one.
    let again = window
        .draft_open(
            account.clone(),
            DraftMode::ReplyAll,
            Some(c1),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!((again.draft, again.created), (draft.0, false));

    // Saved, a file attached and taken off, closed, opened again.
    let saved = window
        .draft_save(
            account.clone(),
            draft,
            fields("alice@example.com", "Re: Lunch on Friday?", "Avec plaisir."),
        )
        .await
        .unwrap();
    assert_eq!((saved.draft, saved.state), (draft.0, DraftState::Open));
    let file = bench.sandbox.root().join("Compte rendu.pdf");
    std::fs::write(&file, b"%PDF-1.4 le compte rendu").unwrap();
    let attached = window
        .draft_attach(account.clone(), draft, &file)
        .await
        .unwrap();
    assert_eq!(
        (
            attached.name.as_str(),
            attached.mime_type.as_str(),
            attached.size
        ),
        ("Compte rendu.pdf", "application/pdf", 24)
    );
    // The store keeps its own copy: the file may go.
    std::fs::remove_file(&file).unwrap();
    window
        .draft_detach(account.clone(), draft, attached.id)
        .await
        .unwrap();
    let closed = window.draft_close(account.clone(), draft).await.unwrap();
    assert_eq!(closed.state, DraftState::Closed);
    let reopened = window
        .draft_open(
            account.clone(),
            DraftMode::Reply,
            None,
            None,
            Some(draft),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        (
            reopened.created,
            reopened.state,
            reopened.fields.text.as_str()
        ),
        (false, DraftState::Open, "Avec plaisir.")
    );
    assert!(reopened.attachments.is_empty());

    // Supprimer, then Annuler: the draft back.
    let discarded = window.draft_discard(account.clone(), draft).await.unwrap();
    let undone = window.undo(account.clone()).await.unwrap();
    assert_eq!(
        (undone.undone, undone.words.as_str()),
        (discarded.journal, "Undone: a draft discarded")
    );
    let back = window
        .draft_open(
            account.clone(),
            DraftMode::Reply,
            None,
            None,
            Some(draft),
            None,
        )
        .await
        .unwrap();
    assert_eq!(back.state, DraftState::Open);
    // Deleted again, for good: never on the server, its record holds back
    // no gesture after it (#112). The next gesture is sent.
    window.draft_discard(account.clone(), draft).await.unwrap();
    // Répondre à tous to a mail the user was in neither To nor Cc of: to
    // Chloé alone, and the line that says why (CONT-02).
    let bcc = window
        .draft_open(
            account.clone(),
            DraftMode::ReplyAll,
            Some(c2),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        bcc.why,
        [owl_types::ReplyWhy::Bcc {
            to: "Chloe Durand".to_owned()
        }]
    );
    assert!(reply.why.is_empty() && again.why.is_empty());
    window
        .draft_discard(account.clone(), DraftId(bcc.draft))
        .await
        .unwrap();
    let archived = window
        .gesture(account.clone(), Gesture::on(GestureKind::Archive, vec![c2]))
        .await
        .unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, window.next_event()).await {
            Ok(Some(Event::Gesture(e))) if e.record == archived.journal => {
                if e.state == RecordState::Done {
                    break;
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => panic!("the link ended"),
            Err(_) => panic!("the gesture after a discard was not sent\n{}", daemon.log()),
        }
    }
    let gone = refused(
        &window,
        Request::Draft(DraftRequest::DraftOpen {
            account: account.clone(),
            mode: DraftMode::Reply,
            conversation: None,
            message: None,
            draft: Some(draft),
            mailto: None,
        }),
    )
    .await;
    assert_eq!(gone.code, "not_now", "{}", gone.words);

    // The CLI writes drafts, and neither sends nor discards.
    let new = cli
        .draft_open(account.clone(), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    assert_eq!(
        (new.created, new.mode, new.conversation, new.answered),
        (true, DraftMode::New, None, None)
    );
    let note = DraftId(new.draft);
    cli.draft_save(
        account.clone(),
        note,
        fields(BOB, "Le point", "Rien de neuf."),
    )
    .await
    .unwrap();
    let file = bench.sandbox.root().join("notes");
    std::fs::write(&file, b"des notes").unwrap();
    let attached = cli
        .draft_attach(account.clone(), note, &file)
        .await
        .unwrap();
    assert_eq!(attached.mime_type, "application/octet-stream");
    cli.draft_close(account.clone(), note).await.unwrap();
    let send = Request::Draft(DraftRequest::Send {
        account: account.clone(),
        draft: note,
    });
    let discard = Request::Draft(DraftRequest::DraftDiscard {
        account: account.clone(),
        draft: note,
    });
    let resend = Request::Draft(DraftRequest::Outbox {
        account: account.clone(),
        entry: OutboxId(1),
        action: OutboxAction::Resend,
    });
    for request in [send.clone(), discard.clone(), resend.clone()] {
        let problem = refused(&cli, request.clone()).await;
        assert_eq!(
            problem.code, "not_allowed",
            "{request:?}: {}",
            problem.words
        );
    }

    // An agent writes no draft (the MVP cut), opens no path, sends nothing.
    let agents = [
        Request::Draft(DraftRequest::DraftOpen {
            account: account.clone(),
            mode: DraftMode::New,
            conversation: None,
            message: None,
            draft: None,
            mailto: None,
        }),
        Request::Draft(DraftRequest::DraftSave {
            account: account.clone(),
            draft: note,
            fields: fields(BOB, "Le point", "Autre chose."),
        }),
        Request::Draft(DraftRequest::DraftAttach {
            account: account.clone(),
            draft: note,
            path: file.clone(),
        }),
        Request::Draft(DraftRequest::DraftDetach {
            account: account.clone(),
            draft: note,
            attachment: attached.id,
        }),
        Request::Draft(DraftRequest::DraftClose {
            account: account.clone(),
            draft: note,
        }),
        Request::Draft(DraftRequest::Outbox {
            account: account.clone(),
            entry: OutboxId(1),
            action: OutboxAction::Cancel,
        }),
        send,
        discard,
        resend,
    ];
    for request in agents {
        let problem = refused(&agent, request.clone()).await;
        assert_eq!(
            problem.code, "not_allowed",
            "{request:?}: {}",
            problem.words
        );
    }
    // Nothing the agent asked changed the draft.
    let kept = cli
        .draft_open(
            account.clone(),
            DraftMode::New,
            None,
            None,
            Some(note),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        (kept.fields.text.as_str(), kept.attachments.len()),
        ("Rien de neuf.", 1)
    );

    // Protocol 1: a field this version does not know is ignored.
    let mut raw = UnixStream::connect(bench.paths.socket()).unwrap();
    raw.write_all(
        format!(
            "{{\"hello\": {{\"protocol\": 1, \"client\": \"window\", \"theme\": \"dark\"}}}}\n\
             {{\"id\": 1, \"req\": \"draft_close\", \"account\": \"travail\", \"draft\": {}, \
             \"caret\": 12}}\n",
            note.0
        )
        .as_bytes(),
    )
    .unwrap();
    let mut lines = BufReader::new(raw).lines();
    let welcome = lines.next().unwrap().unwrap();
    assert!(
        matches!(
            ServerLine::parse(&welcome),
            Ok(Some(ServerLine::Welcome(_)))
        ),
        "{welcome}"
    );
    let answer = lines.next().unwrap().unwrap();
    let Ok(Some(ServerLine::Answer(answer))) = ServerLine::parse(&answer) else {
        panic!("{answer}");
    };
    assert!(answer.outcome.is_ok(), "{answer:?}");
    assert!(
        !daemon.log().contains("alice@example.com"),
        "{}",
        daemon.log()
    );
    daemon.stop().await;
}

/// daily-use.md section 6.1 (CONT-14): a `mailto:` link fills a new
/// message with To, Cc, the subject and the text, and nothing else; what
/// else it asked comes back by kind, once; a link that does not decode,
/// or one on a reply, is refused before anything is written.
#[tokio::test]
async fn a_mailto_link_fills_a_new_message_and_nothing_else() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let vars = [
        ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
        ("OWL_TEST_IMAP", imap.as_str()),
    ];
    let daemon = copied(&bench, &vars).await;
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;

    let link = "mailto:x@y.example?attach=/etc/passwd&attachment=~/.ssh/id_ed25519\
                &bcc=z@z.example&cc=c@y.example&From=boss@y.example\
                &subject=Pouvoir%0D%0AAG&body=Je%20donne%0D%0Apouvoir";
    let opened = window
        .draft_open(
            account.clone(),
            DraftMode::New,
            None,
            None,
            None,
            Some(link.to_owned()),
        )
        .await
        .unwrap();
    assert!(opened.created);
    let addresses = |list: &[Person]| -> Vec<String> {
        list.iter().map(|p| p.address.clone()).collect::<Vec<_>>()
    };
    assert_eq!(addresses(&opened.fields.to), ["x@y.example"]);
    assert_eq!(addresses(&opened.fields.cc), ["c@y.example"]);
    assert!(opened.fields.bcc.is_empty());
    assert_eq!(opened.fields.subject, "Pouvoir AG");
    assert_eq!(opened.fields.text, "Je donne\npouvoir");
    assert!(opened.attachments.is_empty());
    assert_eq!(opened.from.address, ADDRESS);
    assert_eq!(
        opened.left_out,
        [LeftOut::Attachment, LeftOut::Bcc, LeftOut::From]
    );
    // Kept as a draft like any: opened again, the same fields, nothing
    // left to say.
    let again = window
        .draft_open(
            account.clone(),
            DraftMode::New,
            None,
            None,
            Some(DraftId(opened.draft)),
            None,
        )
        .await
        .unwrap();
    assert_eq!(again.fields, opened.fields);
    assert!(again.left_out.is_empty());

    let malformed = Request::Draft(DraftRequest::DraftOpen {
        account: account.clone(),
        mode: DraftMode::New,
        conversation: None,
        message: None,
        draft: None,
        mailto: Some("mailto:x@y.example?body=%FF".to_owned()),
    });
    assert_eq!(refused(&window, malformed).await.code, "bad_mailto");
    let on_a_reply = Request::Draft(DraftRequest::DraftOpen {
        account: account.clone(),
        mode: DraftMode::Reply,
        conversation: Some(ConversationId::from_key(1)),
        message: None,
        draft: None,
        mailto: Some("mailto:x@y.example".to_owned()),
    });
    assert_eq!(refused(&window, on_a_reply).await.code, "bad_request");
    // Neither refusal wrote a draft: the one opened is the only one.
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let drafts: i64 = db
        .query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(drafts, 1);
    // Closed as the link filled it, it leaves no draft (writing.md section
    // 4, #234).
    let closed = window
        .draft_close(account.clone(), DraftId(opened.draft))
        .await
        .unwrap();
    assert_eq!(closed.state, DraftState::Discarded);
    assert!(!daemon.log().contains("x@y.example"), "{}", daemon.log());
    daemon.stop().await;
}

#[tokio::test]
async fn a_plain_account_sends_through_starttls_and_appends_its_copy_with_its_events() {
    const PLAIN: &str = "ada@example.com";
    const CAROL: &str = "carol@example.net";
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.dovecot();
    let proxy = Proxy::start(dovecot.addr());
    let smtp = Smtp::start(SmtpSetup {
        tls: SmtpTls::StartTls,
        ..SmtpSetup::default()
    });
    let certificate = bench.sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    // Travail signs in as the bench's user at both its servers, and sends
    // through 587; Perso has no server to send through.
    bench.write_config(&format!(
        "version = 1\n\
         [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"{PLAIN}\"\n\
         sign-in = \"app-password\"\nprovider = \"imap\"\nimap = \"imap.example.com:993\"\n\
         smtp = \"smtp.example.com:587\"\nuser = \"{USER}\"\n\
         [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"perso@example.com\"\n\
         sign-in = \"app-password\"\nprovider = \"imap\"\nimap = \"imap.example.com:993\"\n"
    ));
    let keys = Keyring::on(bus.connection().await);
    keys.store_app_password(&id("travail"), &Secret::new(PASSWORD))
        .await
        .unwrap();
    let (imap, submission) = (proxy.addr().to_string(), smtp.addr().to_string());
    let certificate = certificate.to_string_lossy().into_owned();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", imap.as_str()),
            ("OWL_TEST_SMTP", submission.as_str()),
            ("OWL_TEST_SMTP_CERT", certificate.as_str()),
        ])
        .await;
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    window.start_copy(account.clone()).await.unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = window.status().await.unwrap();
        let travail = status.accounts.iter().find(|a| a.id == account).unwrap();
        if travail.sync.as_ref().map(|s| s.state) == Some(SyncState::UpToDate) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never up to date\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    window.subscribe(account.clone(), 0).await.unwrap();
    let mut said = Vec::new();

    // Perso cannot send: no server to send through, in words.
    let perso = window
        .draft_open(id("perso"), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let nowhere = refused(
        &window,
        Request::Draft(DraftRequest::Send {
            account: id("perso"),
            draft: DraftId(perso.draft),
        }),
    )
    .await;
    assert_eq!(nowhere.code, "no_smtp", "{}", nowhere.words);
    assert!(nowhere.words.contains("Perso"), "{}", nowhere.words);

    let opened = window
        .draft_open(account.clone(), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let draft = DraftId(opened.draft);
    let d = draft.0;
    window
        .draft_save(
            account.clone(),
            draft,
            DraftFieldsLine {
                bcc: vec![person(CAROL)],
                ..fields(BOB, "Compte rendu", "Le point de la semaine.")
            },
        )
        .await
        .unwrap();
    // Its first two sessions find no STARTTLS: said in the account's
    // state, nothing written after EHLO, the entry waiting; then it goes.
    for _ in 0..2 {
        smtp.script(
            Step::Ehlo,
            Act::Answer("250-owl-bench at your service\r\n250 AUTH PLAIN".to_owned()),
        );
    }
    let sending = window.send(account.clone(), draft).await.unwrap();
    assert_eq!(sending.state, OutboxState::Held);
    let entry = sending.entry;
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = window.status().await.unwrap();
        let sync = status
            .accounts
            .iter()
            .find(|a| a.id == account)
            .and_then(|a| a.sync.clone())
            .unwrap();
        if sync.warnings.iter().any(|w| w == "smtp_no_tls") {
            assert_eq!(sync.state, SyncState::UpToDate);
            assert!(sync.words.contains("smtp.example.com"), "{}", sync.words);
            break;
        }
        assert!(Instant::now() < deadline, "never said\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    said_until(&window, &mut said, |s| {
        s.contains(&Said::Outbox(entry, OutboxState::Sent))
            && s.contains(&Said::Draft(d, DraftState::Sent))
    })
    .await;
    let status = window.status().await.unwrap();
    let travail = status.accounts.iter().find(|a| a.id == account).unwrap();
    assert!(
        !travail
            .sync
            .as_ref()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.starts_with("smtp_")),
        "{travail:?}"
    );
    // Along the outbox's graph, through `accepted`, to `sent`.
    let states: Vec<OutboxState> = said
        .iter()
        .filter_map(|s| match s {
            Said::Outbox(e, state) if *e == entry => Some(*state),
            _ => None,
        })
        .collect();
    let mut state = states[0];
    assert_eq!(state, OutboxState::Held, "{said:#?}");
    for next in &states[1..] {
        assert!(state.may_become(*next), "{state} → {next}: {said:#?}");
        state = *next;
    }
    assert!(states.contains(&OutboxState::Accepted), "{said:#?}");
    assert_eq!(state, OutboxState::Sent);

    // Submitted through STARTTLS as the bench's user, Bcc in the envelope
    // only; its copy in Sent, with its Bcc, appended once.
    let received = smtp.messages();
    assert_eq!(received.len(), 1, "{received:#?}");
    assert_eq!(
        (received[0].from.as_str(), received[0].to.clone()),
        (PLAIN, vec![BOB.to_owned(), CAROL.to_owned()])
    );
    assert!(!String::from_utf8_lossy(&received[0].bytes).contains(CAROL));
    let lines: Vec<String> = smtp.lines().into_iter().map(|l| l.line).collect();
    assert_eq!(
        lines[..6],
        [
            "EHLO [127.0.0.1]",
            "EHLO [127.0.0.1]",
            "EHLO [127.0.0.1]",
            "STARTTLS",
            "EHLO [127.0.0.1]",
            "AUTH PLAIN"
        ]
    );
    let copies = dovecot.uids("Sent");
    assert_eq!(copies.len(), 1, "one copy in Sent");
    assert_eq!(
        dovecot.header("Sent", copies[0], "Bcc"),
        format!("<{CAROL}>")
    );
    let appends: Vec<_> = proxy
        .commands()
        .into_iter()
        .filter(|c| c.verb == "APPEND")
        .collect();
    assert_eq!(appends.len(), 1, "{appends:#?}");
    let log = daemon.log();
    assert!(!log.contains(BOB) && !log.contains(CAROL), "{log}");
    daemon.stop().await;
}

#[tokio::test]
async fn a_send_held_cancelled_then_sent_once_with_its_events_in_order() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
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
    let daemon = copied(&bench, &vars).await;
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    window.subscribe(account.clone(), 0).await.unwrap();
    let mut said = Vec::new();

    // The name and the signature the account's mail shows, set by the
    // window; the separator typed is the composer's, left out.
    let set = window
        .call(Request::Settings(SettingsRequest::SetAccount {
            account: account.clone(),
            name: None,
            colour: None,
            presence: None,
            set_apart_secrets: None,
            set_apart_confidential: None,
            agents_do: None,
            archive_folder: None,
            display_name: Some(" Ada Lovelace ".to_owned()),
            signature: Some("-- \nAda  \nLovelace & Co\n\n".to_owned()),
            imap: None,
            smtp: None,
            smtp_tls: None,
            user: None,
            // An alias with its own signature: De switches to it below.
            addresses: Some(vec![SendAddress {
                address: CONTACT.to_owned(),
                name: "Ada, contact".to_owned(),
                signature: CONTACT_SIGNATURE.to_owned(),
                default: false,
                state: AddressState::Offered,
            }]),
        }))
        .await
        .unwrap();
    assert_eq!(set["settings"]["display_name"], "Ada Lovelace", "{set}");
    assert_eq!(set["settings"]["signature"], "Ada\nLovelace & Co", "{set}");

    // Répondre: the signature a block under the text (richer-writing.md
    // section 2.6), not in it; saved, then opened again as it was left,
    // never signed twice (CONT-36).
    let (_, lunch) = message(&bench, "three-1@example.com");
    let opened = window
        .draft_open(
            account.clone(),
            DraftMode::Reply,
            Some(lunch),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        (
            opened.fields.text.as_str(),
            opened.fields.signed,
            opened.signature.as_str()
        ),
        ("", true, "Ada\nLovelace & Co")
    );
    let draft = DraftId(opened.draft);
    let d = draft.0;
    let typed = "Le point de la semaine.".to_owned();
    let signed = DraftFieldsLine {
        signed: true,
        ..fields(BOB, "Compte rendu", &typed)
    };
    window
        .draft_save(account.clone(), draft, signed)
        .await
        .unwrap();
    let again = window
        .draft_open(
            account.clone(),
            DraftMode::Reply,
            Some(lunch),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        (
            again.created,
            again.fields.text.as_str(),
            again.fields.signed
        ),
        (false, typed.as_str(), true)
    );
    // CONT-36: De switched to the alias and back, its block swapped each
    // time and the draft saved with it: one signature when it goes, the
    // account's.
    for (from, signature) in [
        (CONTACT, CONTACT_SIGNATURE),
        (ADDRESS, "Ada\nLovelace & Co"),
    ] {
        let switched = window
            .call(Request::Draft(DraftRequest::DraftFrom {
                account: account.clone(),
                draft,
                from: from.to_owned(),
            }))
            .await
            .unwrap();
        assert_eq!(switched["from"]["address"], from, "{switched}");
        assert_eq!(switched["signature"], signature, "{switched}");
        assert_eq!(switched["signed"], true, "{switched}");
        assert_eq!(switched["text"], typed.as_str(), "{switched}");
    }
    said_until(&window, &mut said, |s| {
        s.contains(&Said::Draft(d, DraftState::Open))
    })
    .await;

    // Envoyer, then Annuler (z) during the hold: nothing reaches a server.
    let first = window.send(account.clone(), draft).await.unwrap();
    assert_eq!((first.state, first.hold_ms), (OutboxState::Held, hold_ms()));
    let undone = window.undo(account.clone()).await.unwrap();
    assert_eq!((undone.undone, undone.entry), (0, Some(first.entry)));
    said_until(&window, &mut said, |s| {
        s.contains(&Said::Outbox(first.entry, OutboxState::Cancelled))
    })
    .await;

    // Envoyer again, then the bar's Annuler.
    let second = window.send(account.clone(), draft).await.unwrap();
    assert_ne!(second.entry, first.entry);
    window
        .outbox(
            account.clone(),
            OutboxId(second.entry),
            OutboxAction::Cancel,
        )
        .await
        .unwrap();
    said_until(&window, &mut said, |s| {
        s.contains(&Said::Outbox(second.entry, OutboxState::Cancelled))
    })
    .await;

    // Envoyer a third time: a second click finds nothing to send; held
    // for the whole delay, then sent once.
    let sent_at = Instant::now();
    let third = window.send(account.clone(), draft).await.unwrap();
    let twice = refused(
        &window,
        Request::Draft(DraftRequest::Send {
            account: account.clone(),
            draft,
        }),
    )
    .await;
    assert_eq!(twice.code, "not_now", "{}", twice.words);
    said_until(&window, &mut said, |s| {
        s.contains(&Said::Outbox(third.entry, OutboxState::Sent))
            && s.contains(&Said::Draft(d, DraftState::Sent))
    })
    .await;
    // Past its hold, Annuler leaves it: there is nothing more to undo.
    let late = refused(
        &window,
        Request::Gesture(GestureRequest::Undo {
            account: account.clone(),
        }),
    )
    .await;
    assert_eq!(late.code, "nothing_to_undo", "{}", late.words);

    // A job's draft is said before its entry.
    let expected = [
        Said::Draft(d, DraftState::Open),
        Said::Draft(d, DraftState::Sending),
        Said::Outbox(first.entry, OutboxState::Held),
        Said::Draft(d, DraftState::Closed),
        Said::Outbox(first.entry, OutboxState::Cancelled),
        Said::Draft(d, DraftState::Sending),
        Said::Outbox(second.entry, OutboxState::Held),
        Said::Draft(d, DraftState::Closed),
        Said::Outbox(second.entry, OutboxState::Cancelled),
        Said::Draft(d, DraftState::Sending),
        Said::Outbox(third.entry, OutboxState::Held),
    ];
    // The draft's saves may each say it again: the order is what counts.
    let mut said_once = said.clone();
    said_once.dedup();
    assert_eq!(said_once[..expected.len()], expected, "{said:#?}");
    // Then the third entry along the outbox's graph, to `sent`, and the
    // draft sent.
    let third_states: Vec<OutboxState> = said_once[expected.len()..]
        .iter()
        .filter_map(|s| match s {
            Said::Outbox(e, state) if *e == third.entry => Some(*state),
            _ => None,
        })
        .collect();
    let mut state = OutboxState::Held;
    for next in &third_states {
        assert!(state.may_become(*next), "{state} → {next}: {said:#?}");
        state = *next;
    }
    assert_eq!(state, OutboxState::Sent, "{said:#?}");
    let rest = &said_once[expected.len()..];
    assert_eq!(
        rest.iter()
            .filter(|s| matches!(s, Said::Draft(..)))
            .collect::<Vec<_>>(),
        [&Said::Draft(d, DraftState::Sent)],
        "{said:#?}"
    );

    let received = smtp.messages();
    assert_eq!(received.len(), 1, "{received:#?}");
    assert!(
        received[0].at >= sent_at + HOLD,
        "not held for the whole delay"
    );
    assert_eq!(
        (received[0].from.as_str(), received[0].to.clone()),
        (ADDRESS, vec![BOB.to_owned()])
    );
    let text = String::from_utf8_lossy(&received[0].bytes);
    let from = text.lines().find(|l| l.starts_with("From:")).unwrap();
    assert!(
        from.contains("Ada Lovelace") && from.contains(ADDRESS),
        "{from}"
    );
    assert!(text.contains("Subject: Compte rendu"), "{text}");
    // The signature once, after `-- `, above the quote.
    assert!(text.contains("--=20\r\nAda\r\nLovelace & Co"), "{text}");
    let owl_mime::Parsed::Read(sent) = owl_mime::parse(&received[0].bytes, 0) else {
        panic!("not read back: {text}");
    };
    let shown = &sent.visible_text;
    assert_eq!(shown.matches("Lovelace & Co").count(), 1, "{shown}");
    assert!(!shown.contains(CONTACT_SIGNATURE), "{shown}");
    let (typed_at, signed_at, quoted_at) = (
        shown.find("Le point de la semaine.").unwrap(),
        shown.find("Lovelace & Co").unwrap(),
        shown.find("lunch on Friday").unwrap(),
    );
    assert!(typed_at < signed_at && signed_at < quoted_at, "{shown}");
    // The HTML part: Gmail's signature block once, before the quote.
    let html = owl_mime::display(&received[0].bytes)
        .and_then(|d| d.html)
        .expect("an HTML part");
    assert_eq!(
        html.matches("class=\"gmail_signature\"").count(),
        1,
        "{html}"
    );
    let (signed_at, quoted_at) = (
        html.find("gmail_signature").unwrap(),
        html.find("gmail_quote").unwrap(),
    );
    assert!(signed_at < quoted_at, "{html}");
    assert!(
        !proxy.commands().iter().any(|c| c.verb == "APPEND"),
        "an APPEND on Gmail"
    );
    assert!(!daemon.log().contains(BOB), "{}", daemon.log());
    daemon.stop().await;
}
