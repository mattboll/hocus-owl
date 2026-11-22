//! On the Gmail test account (search-mcp.md section 11, ticket 4.10):
//! `#[ignore]`d, left out of CI's profile, run on purpose only:
//!
//! ```sh
//! OWL_TEST_GMAIL=<the test account's address> cargo nextest run -p owl-mcp --run-ignored only gmail::
//! ```
//!
//! The background process copies the test account into the test's sandbox,
//! signed in by GNOME's accounts on the developer's session bus (the bench's
//! one exception to its private buses), once its label
//! `hocus-owl-test-account` says it is the test account; then rmcp's
//! client reads it through `hocus-owl mcp`, as the secretary would. "The
//! phone" plants the one mail it reads, as copy.md section 13 allows: a
//! small mail appended to INBOX, the test label set on it. Nothing here
//! prints the address or a token.

use std::collections::BTreeSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{GmailPhone, TEST_LABEL};
use owl_config::{Account, Presence, SignInMethod};
use owl_imap::{Item, ReadSession, Role, Server, Wire};
use owl_link::{NOTE, SyncState};
use owl_secrets::{Credentials, GoaSignIn, SignIn, SignInOutcome, Who};
use owl_sync::Opener;
use owl_types::{AgentsRead, Origin};
use serde_json::json;

use crate::common::{Bench, id};

/// The planted mail's sender: ours, in example.com.
const SENDER: &str = "mcp-test@example.com";
/// The whole test account, from Gmail, under load.
const COPY_WITHIN: Duration = Duration::from_secs(30 * 60);

/// GNOME's accounts on the developer's session bus.
fn goa() -> GoaSignIn {
    GoaSignIn::session(Some(owl_bench::developer_session_bus()))
}

/// A read-only session on the test account, once its label says it is the
/// test account: else the test stops before anything else.
async fn open(address: &str) -> ReadSession {
    let account = Account::new(id("test"), "Test", address);
    let mut opener = Opener::new(
        account,
        Server::tls("imap.gmail.com", 993),
        goa(),
        Wire::default(),
    );
    let mut session = opener
        .open()
        .await
        .unwrap_or_else(|stopped| panic!("not signed in: {stopped:?}"))
        .session;
    let mailboxes = session.list().await.expect("LIST");
    if let Err(refused) =
        owl_bench::labelled_test_account(mailboxes.iter().map(|m| m.name.as_str()))
    {
        panic!("{refused}");
    }
    session
}

/// The wire names of the mailboxes of these roles.
async fn wires(session: &mut ReadSession, roles: &[Role]) -> Vec<String> {
    let mailboxes = session.list().await.expect("LIST");
    roles
        .iter()
        .map(|role| {
            mailboxes
                .iter()
                .find(|m| m.role == Some(*role))
                .unwrap_or_else(|| panic!("no {role:?} mailbox"))
                .wire
                .clone()
        })
        .collect()
}

/// The phone, signed in with the token GNOME's accounts give for the test
/// account.
async fn phone(address: &str, all_mail: &str) -> GmailPhone {
    let account = id("test");
    let who = Who {
        account: &account,
        name: "Test",
        address,
        goa_account: None,
    };
    let token = match goa().credentials(&who).await {
        SignInOutcome::Credentials(Credentials::OAuth2 { token, .. }) => token,
        other => panic!("no token from GNOME's accounts: {:?}", other.words()),
    };
    GmailPhone::new(address, token.expose(), all_mail).await
}

/// A word of letters no other mail holds: the search finds the planted
/// mail alone.
fn unique_word() -> String {
    let mut n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tail: String = (0..12)
        .map(|_| {
            let letter = char::from(b'a' + (n % 26) as u8);
            n /= 26;
            letter
        })
        .collect();
    format!("owl{tail}")
}

/// The Gmail ids of the messages the store holds.
fn stored_ids(bench: &Bench) -> BTreeSet<u64> {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("test").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut statement = db
        .prepare("SELECT gm_msgid FROM messages WHERE gm_msgid IS NOT NULL")
        .unwrap();
    statement
        .query_map([], |r| r.get::<_, i64>(0))
        .unwrap()
        .map(|id| id.unwrap() as u64)
        .collect()
}

fn journal(bench: &Bench) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("test").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row("SELECT count(*) FROM journal", [], |r| r.get(0))
        .unwrap()
}

/// After the copy, the MCP client finds the mail the phone planted by a
/// word and by `from:`, and reads it; every flag and label on Gmail is as
/// it was.
#[tokio::test(flavor = "current_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn mcp_reads() {
    let address = owl_bench::gmail_test_account();
    let mut session = open(&address).await;
    let mailboxes = wires(&mut session, &[Role::All, Role::Trash, Role::Junk]).await;
    session.logout().await.expect("LOGOUT");

    // The phone plants the mail the agent will look for.
    let word = unique_word();
    let (mail, message_id, subject) = owl_bench::small_mail(
        "mcp",
        SENDER,
        &format!("A mail of hocus-owl's MCP test on the Gmail test account: {word}."),
    );
    let mut phone = phone(&address, &mailboxes[0]).await;
    phone.append(&mail).await;
    phone.label(&message_id).await;
    phone.logout().await;

    // The background process copies the account, opened to agents but for
    // what is set apart.
    let bench = Bench::new();
    let bus = owl_bench::developer_session_bus();
    let daemon = bench
        .daemon(1, &[("DBUS_SESSION_BUS_ADDRESS", bus.as_str())])
        .await;
    let user = daemon.connect(Origin::Cli).await;
    let added = user
        .add_account("Test", &address, SignInMethod::Goa, Presence::Notify, None)
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    assert_eq!(added.account, id("test"));
    let started = Instant::now();
    user.start_copy(id("test")).await.unwrap();
    let copied = loop {
        let status = user.status().await.unwrap();
        let sync = status.accounts[0].sync.clone().expect("a sync object");
        if sync.state == SyncState::UpToDate {
            break sync;
        }
        assert!(
            started.elapsed() < COPY_WITHIN,
            "the copy is not done: {:?} {}\n{}",
            sync.state,
            sync.words,
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    println!(
        "the copy: {} messages, {} bytes, in {:?}",
        copied.copy.headers[1],
        copied.copy.bytes[1],
        started.elapsed()
    );
    user.set_agents_rights("test", AgentsRead::AllButSetApart)
        .await
        .unwrap();

    // Where the server stands, before the agent reads.
    let mut session = open(&address).await;
    let modseq = session
        .status(&mailboxes[0])
        .await
        .expect("STATUS")
        .highest_modseq
        .expect("Gmail's HIGHESTMODSEQ");
    let known = stored_ids(&bench);

    let mcp = bench.mcp().await;
    let accounts = mcp.answer("list_accounts", json!({})).await;
    let list = accounts["accounts"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], "test");
    assert_eq!(list[0]["agents_read"], "all-but-set-apart");

    // By a word: the planted mail alone, its label among its labels.
    let by_word = mcp
        .answer("search", json!({"account": "test", "query": word}))
        .await;
    assert_eq!(by_word["note"], NOTE);
    assert_eq!(by_word["count"]["conversations"], 1, "{by_word}");
    let planted = &by_word["conversations"][0];
    assert_eq!(planted["subject"], subject.as_str(), "{planted}");
    assert!(
        planted["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == TEST_LABEL),
        "{planted}"
    );
    let read = mcp
        .answer(
            "read_conversation",
            json!({"account": "test", "conversation": planted["conversation"]}),
        )
        .await;
    assert_eq!(read["note"], NOTE);
    let message = &read["messages"][0];
    assert_eq!(message["from"]["address"], SENDER, "{message}");
    assert_eq!(message["subject"], subject.as_str());
    assert!(
        message["visible_text"].as_str().unwrap().contains(&word),
        "{message}"
    );
    assert_eq!(message["provenance"]["account"], "test");
    println!(
        "read: {} / visible_text {:?} / labels {} / provenance {}",
        message["subject"], message["visible_text"], message["labels"], message["provenance"]
    );

    // By its sender: newest first, the planted mail ahead of the earlier
    // runs' own.
    let by_sender = mcp
        .answer(
            "search",
            json!({"account": "test", "query": format!("from:{SENDER}")}),
        )
        .await;
    assert_eq!(
        by_sender["conversations"][0]["conversation"], planted["conversation"],
        "{by_sender}"
    );
    println!(
        "from:{SENDER}: {} conversations; the account's years {}",
        by_sender["count"]["conversations"], by_sender["years"]
    );

    // Nothing the copy had changed on Gmail since: no flag, no label (Gmail's
    // HIGHESTMODSEQ is the account's); the journal is empty.
    for wire in &mailboxes {
        if session.examine(wire).await.expect("EXAMINE").exists == 0 {
            continue;
        }
        let items = [Item::GmMsgId, Item::Flags, Item::GmLabels];
        let since = session
            .uid_fetch("1:*", &items, Some(modseq))
            .await
            .expect("FETCH CHANGEDSINCE");
        let touched: Vec<_> = since
            .iter()
            .filter(|f| f.gm_msgid.is_some_and(|id| known.contains(&id)))
            .collect();
        assert!(touched.is_empty(), "changed on Gmail: {touched:?}");
    }
    session.unselect().await.expect("UNSELECT");
    session.logout().await.expect("LOGOUT");
    assert_eq!(journal(&bench), 0);
    daemon.stop().await;
}
