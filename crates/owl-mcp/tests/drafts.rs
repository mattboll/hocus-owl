//! Agents' drafts through MCP (writing.md, sections 7 and 14; ticket 7.9),
//! through rmcp's child-process client over the bench's background
//! process: `create_draft` (a reply, a reply to all, a new message with
//! files) and `update_draft` act, read back by `read_conversation`; the
//! window's `undo` removes an agent's draft; the agents' attachments (a 9
//! MB file one blob, 11 MB refused, the mail's by id, set apart refused, a
//! draft over 25 MB refused); each refusal in its words; no request names
//! a path on an `mcp` connection.

use base64::Engine;
use owl_bench::attachments::mail_with;
use owl_link::{DraftFieldsLine, DraftRequest, Person, Request};
use owl_types::{DraftId, DraftMode, Origin};
use serde_json::{Value, json};

use crate::common::{Bench, Mcp, Seeder, crlf, id, start_mcp};

const MB: usize = 1024 * 1024;

fn config() -> String {
    "version = 1\n\n[agents]\non = true\n\n\
     [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"travail@example.com\"\n\
     agents-read = \"all-but-set-apart\"\nagents-do = \"drafts\"\n\
     signature = \"Travail SA\"\n\n\
     [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"perso@example.com\"\n\
     agents-read = \"all\"\n"
        .to_owned()
}

fn devis() -> Vec<u8> {
    crlf(
        "From: Hélène Vauquois <helene@ateliers-vauquois.example>\n\
         To: Travail <travail@example.com>\nCc: Paul <paul@example.com>\n\
         Subject: Devis portail v2\nDate: Mon, 21 Sep 2026 10:00:00 +0000\n\
         Message-ID: <devis@ateliers-vauquois.example>\n\
         Content-Type: text/plain; charset=utf-8\n\nBonjour, voici le devis.\n",
    )
}

/// Travail lets agents prepare drafts, but for what is set apart; Perso
/// lets them read only.
fn scene(bench: &Bench) {
    bench.write_config(&config());
    let mut travail = Seeder::open(bench, "travail");
    travail.put(&devis());
    let secret = travail.put(&mail_with(
        "Votre code d'accès Pivoine",
        "Inès <ines@example.com>",
        "codes.txt",
        "text/plain",
        b"Mot de passe : Pivoine-42",
    ));
    travail.put(&mail_with(
        "Planning du chantier",
        "Agence <agence@example.com>",
        "planning.txt",
        "text/plain",
        b"Lundi : pose du portail.",
    ));
    travail.verdicts(bench, "travail", &[secret]);
    let mut perso = Seeder::open(bench, "perso");
    perso.put(&devis());
    perso.verdicts(bench, "perso", &[]);
}

fn store(bench: &Bench) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
}

/// An attachment's id in Travail, by its name, as list_attachments gives
/// it (read from the store for one set apart, which the agent cannot list).
fn attachment(bench: &Bench, name: &str) -> i64 {
    store(bench)
        .query_row("SELECT id FROM attachments WHERE name = ?1", [name], |r| {
            r.get(0)
        })
        .unwrap()
}

async fn conversation(mcp: &Mcp, query: &str) -> String {
    let found = mcp
        .answer("search", json!({"account": "travail", "query": query}))
        .await;
    found["conversations"][0]["conversation"]
        .as_str()
        .unwrap_or_else(|| panic!("{query}: {found}"))
        .to_owned()
}

fn file(name: &str, size: usize) -> Value {
    let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    json!({
        "name": name,
        "type": "application/pdf",
        "content": base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

fn draft_number(said: &Value) -> i64 {
    said["draft"].as_str().unwrap()[1..].parse().unwrap()
}

/// What the store keeps of a draft: its state, its text, its files' sizes.
fn kept(bench: &Bench, draft: i64) -> (String, String, Vec<i64>) {
    let db = store(bench);
    let (state, text) = db
        .query_row(
            "SELECT state, text FROM drafts WHERE id = ?1",
            [draft],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let mut s = db
        .prepare("SELECT size FROM draft_attachments WHERE draft = ?1 ORDER BY position")
        .unwrap();
    let sizes = s
        .query_map([draft], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    (state, text, sizes)
}

#[tokio::test(flavor = "current_thread")]
async fn each_tool_acts_and_the_window_s_undo_removes_an_agent_s_draft() {
    let bench = Bench::new();
    scene(&bench);
    let daemon = bench.start_with(&[]).await;
    let window = daemon.connect(Origin::Window, None).await;
    let mcp = start_mcp(&bench).await;
    let accounts = mcp.answer("list_accounts", json!({})).await;
    let travail = accounts["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "travail")
        .unwrap();
    assert_eq!(travail["agents_do"], "drafts", "{accounts}");
    let devis = conversation(&mcp, "devis").await;

    // A reply: to its sender, the copy given added.
    let reply = mcp
        .answer(
            "create_draft",
            json!({"account": "travail", "conversation": devis,
                   "cc": ["Inès <ines@example.com>"], "text": "Merci Hélène, c'est noté."}),
        )
        .await;
    assert!(reply["journal"].as_i64().is_some(), "{reply}");
    assert!(
        reply["state"] == "waiting" || reply["state"] == "done",
        "{reply}"
    );
    assert_eq!(reply["attachments"], 0);
    let read = mcp
        .answer(
            "read_conversation",
            json!({"account": "travail", "conversation": devis}),
        )
        .await;
    let drafts = read["drafts"]
        .as_array()
        .unwrap_or_else(|| panic!("{read}"));
    assert_eq!(drafts.len(), 1, "{read}");
    let shown = &drafts[0];
    assert_eq!(shown["draft"], reply["draft"]);
    assert_eq!(shown["by"], "agent:secretary");
    assert_eq!(shown["edited_by_user"], false);
    assert_eq!(
        shown["to"][0]["address"],
        "helene@ateliers-vauquois.example"
    );
    assert_eq!(shown["cc"][0]["address"], "ines@example.com");
    assert!(
        shown["text"]
            .as_str()
            .unwrap()
            .starts_with("Merci Hélène, c'est noté."),
        "{shown}"
    );

    // To all: Paul too.
    let all = mcp
        .answer(
            "create_draft",
            json!({"account": "travail", "conversation": devis, "reply_all": true,
                   "text": "Merci à vous deux."}),
        )
        .await;
    let read = mcp
        .answer(
            "read_conversation",
            json!({"account": "travail", "conversation": devis}),
        )
        .await;
    let to_all = read["drafts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["draft"] == all["draft"])
        .unwrap_or_else(|| panic!("{read}"));
    let people = to_all["to"].to_string() + &to_all["cc"].to_string();
    assert!(people.contains("paul@example.com"), "{to_all}");

    // A new message, with a file given and one of the account's mail.
    let planning = attachment(&bench, "planning.txt");
    let new = mcp
        .answer(
            "create_draft",
            json!({"account": "travail", "to": ["agence@example.com"],
                   "subject": "Le devis v3", "text": "Ci-joint le devis.",
                   "attachments": [file("devis-v3.pdf", 9 * MB), {"attachment": planning}]}),
        )
        .await;
    assert_eq!(new["attachments"], 2, "{new}");
    let n = draft_number(&new);
    let (state, text, sizes) = kept(&bench, n);
    assert_eq!(state, "closed");
    assert!(text.starts_with("Ci-joint le devis."));
    assert_eq!(sizes, [9 * MB as i64, 24]);
    let blobs: i64 = store(&bench)
        .query_row(
            "SELECT count(DISTINCT blob) FROM draft_attachments WHERE size = ?1",
            [9 * MB as i64],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(blobs, 1);

    // Changed: its text, and its files replaced by none.
    let changed = mcp
        .answer(
            "update_draft",
            json!({"account": "travail", "draft": new["draft"], "text": "Le devis suit.",
                   "attachments": []}),
        )
        .await;
    assert_eq!(changed["draft"], new["draft"]);
    assert_eq!(changed["attachments"], 0);
    assert!(changed["journal"].as_i64() > new["journal"].as_i64());
    let (_, text, sizes) = kept(&bench, n);
    // The signature is a block the message gets when built, not text.
    assert_eq!(text, "Le devis suit.");
    assert!(sizes.is_empty());
    // An agent echoing the signature under its text has it taken out.
    let again = format!("{}\n\n-- \nTravail SA", text.replace("suit", "suivra"));
    mcp.answer(
        "update_draft",
        json!({"account": "travail", "draft": new["draft"], "text": again}),
    )
    .await;
    assert_eq!(kept(&bench, n).1, "Le devis suivra.");

    // Z in the window: the agent's last draft removed, naming it.
    let last = mcp
        .answer(
            "create_draft",
            json!({"account": "travail", "to": ["agence@example.com"], "subject": "Oubli",
                   "text": "À ne pas envoyer."}),
        )
        .await;
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(undone.words, "Undone: a draft prepared by secretary");
    assert_eq!(kept(&bench, draft_number(&last)).0, "discarded");
    assert_eq!(kept(&bench, n).0, "closed");
}

#[tokio::test(flavor = "current_thread")]
async fn agents_attachments_and_each_refusal_in_words() {
    let bench = Bench::new();
    scene(&bench);
    let daemon = bench.start_with(&[]).await;
    let window = daemon.connect(Origin::Window, None).await;
    let mcp = start_mcp(&bench).await;
    let new = |attachments: Value| {
        json!({"account": "travail", "to": ["agence@example.com"], "subject": "Devis",
               "text": "Ci-joint.", "attachments": attachments})
    };
    let before = crate::common::journal(&bench, "travail");

    // 11 MB: the user's to attach.
    let said = mcp
        .refused("create_draft", new(json!([file("gros.pdf", 11 * MB)])))
        .await;
    assert_eq!(
        said,
        "\"gros.pdf\" weighs more than 10 MB: a bigger file is the user's to attach."
    );
    // The mail's, set apart: refused, as the agent cannot read it.
    let secret = attachment(&bench, "codes.txt");
    let said = mcp
        .refused("create_draft", new(json!([{"attachment": secret}])))
        .await;
    assert!(said.contains("not for agents"), "{said}");
    // Over Gmail's 25 MB, as a whole.
    let three: Vec<Value> = (1..=3)
        .map(|i| file(&format!("plan-{i}.pdf"), 9 * MB))
        .collect();
    let said = mcp.refused("create_draft", new(json!(three))).await;
    assert!(
        said.starts_with("This draft would weigh 37 MB;") && said.ends_with("at most 25."),
        "{said}"
    );
    // A path is never a file.
    let said = mcp
        .refused(
            "create_draft",
            new(json!([{"name": "/home/someone/.ssh/id_ed25519"}])),
        )
        .await;
    assert!(said.ends_with("never a path."), "{said}");
    // Without the right.
    let said = mcp
        .refused(
            "create_draft",
            json!({"account": "perso", "to": ["agence@example.com"], "text": "Bonjour"}),
        )
        .await;
    assert_eq!(
        said,
        "In \"Perso\", the user allows agents to read only; drafts need \"Aussi préparer des \
         brouillons\" in the account's settings."
    );
    // A conversation set apart: it cannot read it, so it cannot answer it.
    let pivoine = conversation(&mcp, "from:ines@example.com").await;
    let said = mcp
        .refused(
            "create_draft",
            json!({"account": "travail", "conversation": pivoine, "text": "Le code ?"}),
        )
        .await;
    assert!(said.contains("not for agents"), "{said}");
    assert_eq!(
        crate::common::journal(&bench, "travail"),
        before,
        "nothing refused is recorded"
    );

    // The user edits the agent's draft: his from then on.
    let made = mcp.answer("create_draft", new(json!([]))).await;
    let draft = DraftId(draft_number(&made));
    window
        .draft_open(id("travail"), DraftMode::New, None, None, Some(draft), None)
        .await
        .unwrap();
    window
        .draft_save(
            id("travail"),
            draft,
            DraftFieldsLine {
                to: vec![Person {
                    name: None,
                    address: "agence@example.com".to_owned(),
                }],
                subject: "Devis".to_owned(),
                text: "Ci-joint, relu.".to_owned(),
                ..DraftFieldsLine::default()
            },
        )
        .await
        .unwrap();
    window.draft_close(id("travail"), draft).await.unwrap();
    let said = mcp
        .refused(
            "update_draft",
            json!({"account": "travail", "draft": made["draft"], "text": "Encore"}),
        )
        .await;
    assert_eq!(
        said,
        "The user has taken this draft over; create a new one if needed."
    );
    // The user's own draft is not the agent's.
    let mine = window
        .draft_open(id("travail"), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let said = mcp
        .refused(
            "update_draft",
            json!({"account": "travail", "draft": format!("d{}", mine.draft), "text": "x"}),
        )
        .await;
    assert_eq!(
        said,
        "This draft is not one you prepared: you may change only your own drafts."
    );

    // On the link, an `mcp` connection names no path, and neither sends
    // nor discards.
    let agent = daemon.connect(Origin::Mcp, Some("secretary")).await;
    for request in [
        Request::Draft(DraftRequest::DraftAttach {
            account: id("travail"),
            draft,
            path: "/etc/hostname".into(),
        }),
        Request::Draft(DraftRequest::DraftDiscard {
            account: id("travail"),
            draft,
        }),
        Request::Draft(DraftRequest::Send {
            account: id("travail"),
            draft,
        }),
    ] {
        match agent.call(request).await {
            Err(owl_link::CallError::Answer(problem)) => {
                assert_eq!(problem.code, "not_allowed", "{}", problem.words);
            }
            other => panic!("{other:?}"),
        }
    }
}
