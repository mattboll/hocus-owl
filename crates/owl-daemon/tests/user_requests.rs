//! The user's own requests that Sprint 4's developer commands sent and
//! the window sends now (window-reading.md, section 15), against a
//! background process in the sandbox: `set_agents_rights` changes
//! `config.toml` through the background process only; `search` is the
//! user's own view, a bad query in the parser's words; `set_apart` by hand
//! and `set_apart_list`, the user's alone.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use owl_bench::attachments::mail_with;
use owl_link::{CallError, Found, Request, SettingsRequest};
use owl_types::{AgentsRead, Origin};

use crate::common::{Bench, Seeder, crlf, id};

fn config() -> &'static str {
    "version = 1\n\n[agents]\non = true\n\n\
     [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"travail@example.com\"\n\n\
     [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"perso@example.com\"\n"
}

/// Every file under `root` but the stores and the sockets, with what tells
/// a change: size, modification time, inode.
fn files(root: &Path) -> BTreeMap<PathBuf, (u64, i64, i64, u64)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                if path != root.join("data") && path != root.join("run") {
                    folders.push(path);
                }
            } else if path.extension().is_none_or(|e| e != "log") {
                found.insert(
                    path,
                    (meta.len(), meta.mtime(), meta.mtime_nsec(), meta.ino()),
                );
            }
        }
    }
    found
}

/// The refusal's words, or what came instead.
fn refused<T: std::fmt::Debug>(result: Result<T, CallError>) -> String {
    match result {
        Err(CallError::Answer(problem)) => problem.words,
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn agents_rights_are_written_by_the_background_process_alone() {
    let bench = Bench::new();
    bench.write_config(config());
    let daemon = bench.start_with(&[]).await;
    let window = daemon.connect(Origin::Window, None).await;
    let untouched = files(bench.sandbox.root());

    let set = Request::Settings(SettingsRequest::SetAgentsRights {
        account: "travail".to_owned(),
        read: AgentsRead::AllButSetApart,
    });
    let answer: owl_link::AgentsRightsAnswer = window.typed(set).await.unwrap();
    assert_eq!(
        answer.words,
        "Agents may now read Travail, but what is not for agents: of that, only senders and dates."
    );

    // The background process wrote config.toml, and nothing else changed.
    let now = files(bench.sandbox.root());
    let changed: Vec<&PathBuf> = now
        .keys()
        .chain(untouched.keys())
        .filter(|p| now.get(*p) != untouched.get(*p))
        .collect();
    let config = bench.paths.config_file();
    assert!(
        changed.iter().all(|p| **p == config) && !changed.is_empty(),
        "{changed:?}"
    );
    let rights = window.accounts().await.unwrap();
    let travail = rights
        .accounts
        .iter()
        .find(|a| a.id == id("travail"))
        .unwrap();
    assert_eq!(travail.agents_read, AgentsRead::AllButSetApart);
    let text = fs::read_to_string(&config).unwrap();
    assert!(
        text.contains("agents-read = \"all-but-set-apart\""),
        "{text}"
    );

    // An unknown account is named; an agent never sets its own rights.
    let unknown = window
        .typed::<owl_link::AgentsRightsAnswer>(Request::Settings(
            SettingsRequest::SetAgentsRights {
                account: "x".to_owned(),
                read: AgentsRead::All,
            },
        ))
        .await;
    assert_eq!(
        refused(unknown),
        "There is no account \"x\". Accounts: Travail (travail), Perso (perso)."
    );
    let agent = daemon.connect(Origin::Mcp, Some("secretary")).await;
    let asked = agent
        .call(Request::Settings(SettingsRequest::SetAgentsRights {
            account: "perso".to_owned(),
            read: AgentsRead::All,
        }))
        .await;
    assert!(matches!(asked, Err(CallError::Answer(_))), "{asked:?}");
    assert_eq!(fs::read_to_string(&config).unwrap(), text);
}

#[tokio::test(flavor = "current_thread")]
async fn search_is_the_users_own_view_and_a_bad_query_says_why() {
    let bench = Bench::new();
    bench.write_config(config());
    let mut travail = Seeder::open(&bench, "travail");
    travail.put(&crlf(
        "From: =?utf-8?q?H=C3=A9l=C3=A8ne_Vauquois?= <helene@ateliers-vauquois.example>\n\
         To: Travail <travail@example.com>\nSubject: Devis portail v2\n\
         Date: Mon, 21 Sep 2026 10:00:00 +0000\nMessage-ID: <devis@ateliers-vauquois.example>\n\
         Content-Type: text/plain; charset=utf-8\n\nBonjour, voici le devis.\n",
    ));
    let secret = travail.put(&mail_with(
        "Votre code d'accès Pivoine",
        "Inès <ines@example.com>",
        "codes.txt",
        "text/plain",
        b"Mot de passe : Pivoine-42",
    ));
    travail.verdicts(&bench, "travail", &[secret]);
    let mut perso = Seeder::open(&bench, "perso");
    perso.put(&crlf(
        "From: Agence <agence@example.com>\nTo: <perso@example.com>\nSubject: Devis cuisine\n\
         Date: Tue, 22 Sep 2026 10:00:00 +0000\nMessage-ID: <cuisine@example.com>\n\
         Content-Type: text/plain; charset=utf-8\n\nLe devis de la cuisine.\n",
    ));
    perso.verdicts(&bench, "perso", &[]);
    let daemon = bench.start_with(&[]).await;
    let user = daemon.connect(Origin::Cli, None).await;

    // What agents never see, the user does, whole.
    let found = user.search("travail", "pivoine", None, None).await.unwrap();
    assert_eq!(found.count.conversations, 1, "{found:?}");
    let Found::Whole(conversation) = &found.conversations[0] else {
        panic!("the user's own search gave a stub: {found:?}");
    };
    assert_eq!(conversation.subject, "Votre code d'accès Pivoine");
    assert_eq!(conversation.attachments, ["codes.txt"]);
    // Every account, each result named by its account.
    let found = user.search("all", "devis", None, None).await.unwrap();
    assert_eq!(found.count.conversations, 2, "{found:?}");
    let mut accounts: Vec<String> = found
        .conversations
        .iter()
        .map(|f| match f {
            Found::Whole(c) => format!("{}/{}", c.account, c.subject),
            Found::Apart(_) => "a stub".to_owned(),
        })
        .collect();
    accounts.sort();
    assert_eq!(
        accounts,
        ["perso/Devis cuisine", "travail/Devis portail v2"]
    );
    // A bad query, in the parser's words.
    assert_eq!(
        refused(user.search("travail", "devis OR facture", None, None).await),
        "OR is not supported yet: every word must match."
    );
    assert!(
        refused(
            user.search("travail", "before:31/02/2024", None, None)
                .await
        )
        .contains("31/02/2024 is not a date."),
    );
}

#[tokio::test(flavor = "current_thread")]
async fn set_apart_by_hand_and_its_list_are_the_users_alone() {
    let bench = Bench::new();
    bench.write_config(
        "version = 1\n\n[[account]]\nid = \"travail\"\nname = \"Travail\"\n\
         address = \"travail@example.com\"\nagents-read = \"all-but-set-apart\"\n\
         set-apart-senders = [\"@rh.example\"]\n",
    );
    let mut travail = Seeder::open(&bench, "travail");
    let mail = |from: &str, subject: &str, n: u32| {
        crlf(&format!(
            "From: {from}\nTo: <travail@example.com>\nSubject: {subject}\n\
             Message-ID: <set-apart{n}@example.com>\nContent-Type: text/plain; charset=utf-8\n\n\
             Bonjour.\n"
        ))
    };
    travail.put(&mail("Agence <agence@example.com>", "Planning", 1));
    let secret = travail.put(&mail("Inès <ines@example.com>", "Votre code", 2));
    travail.put(&mail("Paie <paie@rh.example>", "Bulletin de novembre", 3));
    travail.put(&mail("Agence <agence@example.com>", "Clôture", 4));
    travail.verdicts(&bench, "travail", &[secret]);
    let daemon = bench.start_with(&[]).await;
    let window = daemon.connect(Origin::Window, None).await;

    let set = window.set_apart(id("travail"), "t4", true).await.unwrap();
    assert_eq!(
        set.words,
        "This conversation is not for agents in Travail, its new messages too: they see only \
         its senders and dates."
    );
    let list = window.set_apart_list(id("travail"), None).await.unwrap();
    assert_eq!(list.counts.conversations, 3);
    assert_eq!(
        (list.counts.secret, list.counts.sender, list.counts.by_hand),
        (1, 1, 1)
    );
    let listed: Vec<(&str, &str, Vec<String>)> = list
        .conversations
        .iter()
        .map(|c| {
            (
                c.conversation.as_str(),
                c.subject.as_str(),
                c.reasons.clone(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("t4", "Clôture", vec!["by_hand".to_owned()]),
            ("t3", "Bulletin de novembre", vec!["sender".to_owned()]),
            ("t2", "Votre code", vec!["secret".to_owned()]),
        ]
    );
    // Brought back; an agent never reads the list.
    let off = window.set_apart(id("travail"), "t4", false).await.unwrap();
    assert_eq!(
        off.words,
        "This conversation is no longer marked by hand as not for agents in Travail."
    );
    let list = window.set_apart_list(id("travail"), None).await.unwrap();
    assert_eq!(list.counts.conversations, 2);
    let agent = daemon.connect(Origin::Mcp, Some("secretary")).await;
    assert_eq!(
        refused(agent.set_apart_list(id("travail"), None).await),
        "Only the user reviews what is not for agents."
    );
}
