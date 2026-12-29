//! "Tout couper" and agents' drafts (writing.md section 13, #187), on
//! Dovecot through the proxy's Gmail layer: the agent's draft already in
//! Drafts goes to the Trash, the one just made never stays on the server,
//! the one the user edited stays his and in Drafts; another pass of the
//! drafts' uploads brings none of the agent's back.

use std::time::{Duration, Instant};

use owl_bench::{Dovecot, FakeGoa, Gmail, GoaAccount, Locale, Proxy};
use owl_link::{DoneAnswer, DraftRequest, Request, SettingsRequest};
use owl_types::{AgentsDo, AgentsRead, DraftId, DraftMode, DraftState, Origin};

use crate::common::{Bench, id};
use crate::drafts::{BOB, GOA_ID, IDENTITY, copied, fields};

const PATIENCE: Duration = Duration::from_secs(90);

fn subjects(dovecot: &Dovecot<'_>, mailbox: &str) -> Vec<String> {
    let mut subjects: Vec<String> = dovecot
        .uids(mailbox)
        .into_iter()
        .map(|uid| dovecot.header(mailbox, uid, "Subject"))
        .collect();
    subjects.sort();
    subjects
}

/// A draft's state, as the store has it.
pub(crate) fn draft_state(bench: &Bench, draft: DraftId) -> String {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row("SELECT state FROM drafts WHERE id = ?1", [draft.0], |r| {
        r.get(0)
    })
    .unwrap()
}

fn create(subject: &str) -> Request {
    Request::Draft(DraftRequest::CreateDraft {
        account: id("travail"),
        conversation: None,
        reply_all: false,
        to: vec![BOB.to_owned()],
        cc: Vec::new(),
        subject: Some(subject.to_owned()),
        text: "Bonjour Bob,".to_owned(),
        attachments: Vec::new(),
    })
}

/// "d41" → 41.
fn draft_id(said: &str) -> DraftId {
    DraftId(said.trim_start_matches('d').parse().unwrap())
}

#[tokio::test]
async fn the_kill_switch_discards_an_agent_s_draft_the_user_did_not_edit() {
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
    window
        .call(Request::Settings(SettingsRequest::SetAgentsRights {
            account: "travail".to_owned(),
            read: AgentsRead::All,
        }))
        .await
        .unwrap();
    window
        .call(Request::Settings(SettingsRequest::SetAccount {
            account: account.clone(),
            name: None,
            colour: None,
            presence: None,
            set_apart_secrets: None,
            set_apart_confidential: None,
            agents_do: Some(AgentsDo::Drafts),
            archive_folder: None,
            display_name: None,
            signature: None,
            imap: None,
            smtp: None,
            smtp_tls: None,
            user: None,
            addresses: None,
        }))
        .await
        .unwrap();
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;

    // The agent's two drafts; the user makes the second his.
    let made = agent.agent_draft(create("Le rapport")).await.unwrap();
    let report = draft_id(&made.draft);
    let made = agent.agent_draft(create("Le devis")).await.unwrap();
    let quote = draft_id(&made.draft);
    window
        .draft_open(
            account.clone(),
            DraftMode::New,
            None,
            None,
            Some(quote),
            None,
        )
        .await
        .unwrap();
    window
        .draft_save(
            account.clone(),
            quote,
            fields(BOB, "Le devis, relu", "Bonjour Bob, voici le devis."),
        )
        .await
        .unwrap();
    window.draft_close(account.clone(), quote).await.unwrap();
    let both = ["Le devis, relu".to_owned(), "Le rapport".to_owned()];
    let deadline = Instant::now() + PATIENCE;
    while subjects(&dovecot, "Drafts") != both {
        assert!(
            Instant::now() < deadline,
            "never uploaded: {:?}\n{}",
            subjects(&dovecot, "Drafts"),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // One more, just made: cut off before its upload.
    let made = agent.agent_draft(create("La relance")).await.unwrap();
    let reminder = draft_id(&made.draft);

    let off = Request::Settings(SettingsRequest::SetAgents { on: false });
    let _: DoneAnswer = window.typed(off).await.unwrap();

    let edited = ["Le devis, relu".to_owned()];
    let deadline = Instant::now() + PATIENCE;
    while subjects(&dovecot, "Drafts") != edited
        || !subjects(&dovecot, "Trash").contains(&"Le rapport".to_owned())
    {
        assert!(
            Instant::now() < deadline,
            "Drafts {:?}, Trash {:?}\n{}",
            subjects(&dovecot, "Drafts"),
            subjects(&dovecot, "Trash"),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The drafts' pass again, past the cut: none of the agent's goes back.
    let recorded = |log: String| log.matches("a draft's upload recorded").count();
    let before = recorded(daemon.log());
    daemon
        .passed("the uploads' pass", "travail", bench.seq("travail"))
        .await;
    assert_eq!(recorded(daemon.log()), before, "{}", daemon.log());
    assert_eq!(subjects(&dovecot, "Drafts"), edited);
    assert_eq!(draft_state(&bench, report), DraftState::Discarded.as_str());
    assert_eq!(
        draft_state(&bench, reminder),
        DraftState::Discarded.as_str()
    );
    assert_eq!(draft_state(&bench, quote), DraftState::Closed.as_str());
}
