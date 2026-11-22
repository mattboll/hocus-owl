//! The temporary developer commands of Sprint 4 (search-mcp.md section 9),
//! `hocus-owl dev agents` and `dev search`, run against a background process
//! in the sandbox: each says it goes in Sprint 5; `dev agents` changes
//! `config.toml` through the background process only, prints the line that
//! plugs the secretary in and never runs it; `dev search` is the user's own
//! view, a bad query in the parser's words.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use owl_bench::attachments::mail_with;
use owl_types::{AgentsRead, Origin};

use crate::common::{Bench, Seeder, crlf, hocus_owl, hocus_owl_with, id};

const AGENTS_TEMPORARY: &str = "This developer command is temporary: it is removed in Sprint 5, \
                                replaced by the agents' rights in the window's account settings.";
const SEARCH_TEMPORARY: &str = "This developer command is temporary: it is removed in Sprint 5, \
                                replaced by the window's search field.";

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

#[tokio::test(flavor = "current_thread")]
async fn agents_sets_the_right_through_the_background_process_and_prints_the_line() {
    let bench = Bench::new();
    bench.write_config(config());
    let (help, ok) = hocus_owl(&bench, &["dev", "agents", "--help"], "");
    assert!(ok && help.contains(AGENTS_TEMPORARY), "{help}");

    // No background process: nothing is written.
    let before = fs::read_to_string(bench.paths.config_file()).unwrap();
    let args = ["dev", "agents", "travail", "--read", "all-but-set-apart"];
    let (out, ok) = hocus_owl(&bench, &args, "");
    assert!(!ok, "{out}");
    assert!(out.contains("No background process runs"), "{out}");
    assert_eq!(
        fs::read_to_string(bench.paths.config_file()).unwrap(),
        before
    );

    // A `claude` on the PATH that would leave a mark if it ran.
    let bin = bench.sandbox.root().join("bin");
    fs::create_dir(&bin).unwrap();
    let mark = bench.sandbox.root().join("claude-ran");
    let claude = bin.join("claude");
    fs::write(&claude, format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());

    let daemon = bench.start_with(&[]).await;
    let untouched = files(bench.sandbox.root());
    let (out, ok) = hocus_owl_with(&bench, &args, "", &[("PATH", path.as_ref())]);
    assert!(ok, "{out}\n{}", daemon.log());
    let program = owl_bench::ours("hocus-owl");
    let expected = format!(
        "{AGENTS_TEMPORARY}\n\n\
         Agents may now read Travail, but what is set apart: of that, only senders and dates.\n\n\
         Travail (travail):\n  \
         Agents read: everything but what is set apart (of that, senders and dates only).\n  \
         Agents do:   read only (this sprint offers nothing else; agents-do = \"read\" is kept \
         for later).\n  \
         Agents:      on.\n\n\
         To give secretary hocus-owl's reading tools, run this line yourself, in its own folder \
         (project scope: no other Claude Code session gets them). hocus-owl never runs it, and \
         never writes Claude Code's files:\n\n  \
         claude mcp add hocus-owl --scope project -- {} mcp --agent secretary\n",
        program.display()
    );
    assert_eq!(out, expected);
    assert!(program.is_absolute());
    assert!(!mark.exists(), "claude ran");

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
    let user = daemon.connect(Origin::Cli, None).await;
    let rights = user.accounts().await.unwrap();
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

    // Without --read it only says; an unknown account is named.
    let (out, ok) = hocus_owl(&bench, &["dev", "agents", "perso"], "");
    assert!(ok, "{out}");
    assert!(
        out.contains("Perso (perso):\n  Agents read: nothing.\n"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), text);
    let (out, ok) = hocus_owl(&bench, &["dev", "agents", "x", "--read", "all"], "");
    assert!(!ok);
    assert!(
        out.ends_with("There is no account \"x\". Accounts: Travail (travail), Perso (perso).\n"),
        "{out}"
    );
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

    let (help, ok) = hocus_owl(&bench, &["dev", "search", "--help"], "");
    assert!(ok && help.contains(SEARCH_TEMPORARY), "{help}");

    // What agents never see, the user does, whole.
    let (out, ok) = hocus_owl(&bench, &["dev", "search", "travail", "pivoine"], "");
    assert!(ok, "{out}\n{}", daemon.log());
    assert!(out.starts_with(SEARCH_TEMPORARY), "{out}");
    assert!(
        out.contains(
            "1 conversations, 1 messages. By year: 2026: 1.\n\n\
             2026-09-21 16:13  t2  Votre code d'accès Pivoine\n    \
             Inès <ines@example.com>; 1 messages, 1 matching; attachments: codes.txt\n"
        ),
        "{out}"
    );
    // Every account, each result named by its account.
    let (out, ok) = hocus_owl(&bench, &["dev", "search", "all", "devis"], "");
    assert!(ok, "{out}");
    assert!(out.contains("2 conversations, 2 messages."), "{out}");
    assert!(out.contains("  perso/t1  Devis cuisine\n"), "{out}");
    assert!(out.contains("  travail/t1  Devis portail v2\n"), "{out}");
    // A bad query, in the parser's words.
    let (out, ok) = hocus_owl(
        &bench,
        &["dev", "search", "travail", "devis OR facture"],
        "",
    );
    assert!(!ok);
    assert!(
        out.ends_with("OR is not supported yet: every word must match.\n"),
        "{out}"
    );
    let (out, ok) = hocus_owl(
        &bench,
        &["dev", "search", "travail", "before:31/02/2024"],
        "",
    );
    assert!(!ok);
    assert!(out.contains("31/02/2024 is not a date."), "{out}");
}

const SET_APART_TEMPORARY: &str = "This developer command is temporary: it is removed in Sprint \
                                   5, replaced by the window's account settings and \"Pas pour \
                                   les agents\" on a conversation.";

#[tokio::test(flavor = "current_thread")]
async fn set_apart_lists_for_the_user_only_and_sets_apart_by_hand() {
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

    let (help, ok) = hocus_owl(&bench, &["dev", "set-apart", "--help"], "");
    assert!(ok && help.contains(SET_APART_TEMPORARY), "{help}");

    let (out, ok) = hocus_owl(&bench, &["dev", "set-apart", "travail", "t4"], "");
    assert!(ok, "{out}\n{}", daemon.log());
    assert_eq!(
        out,
        format!(
            "{SET_APART_TEMPORARY}\n\nThis conversation is set apart for agents in Travail, its \
             new messages too: they see only its senders and dates.\n"
        )
    );
    let (out, ok) = hocus_owl(&bench, &["dev", "set-apart", "travail", "--list"], "");
    assert!(ok, "{out}\n{}", daemon.log());
    assert_eq!(
        out,
        format!(
            "{SET_APART_TEMPORARY}\n\n\
             3 conversations set apart: agents see only their senders and dates.\n        \
             1  a password, a code or a key\n        \
             1  from a sender you named\n        \
             1  set apart by you\n\n\
             2026-09-21 18:13  t4  Agence <agence@example.com>  [by_hand]\n    Clôture\n\
             2026-09-21 17:13  t3  Paie <paie@rh.example>  [sender]\n    Bulletin de novembre\n\
             2026-09-21 16:13  t2  Inès <ines@example.com>  [secret]\n    Votre code\n"
        )
    );
    // Brought back; an agent never reads the list.
    let (out, ok) = hocus_owl(&bench, &["dev", "set-apart", "travail", "t4", "--off"], "");
    assert!(ok, "{out}");
    assert!(
        out.ends_with("This conversation is no longer set apart by hand in Travail.\n"),
        "{out}"
    );
    let (out, _) = hocus_owl(&bench, &["dev", "set-apart", "travail", "--list"], "");
    assert!(out.contains("\n2 conversations set apart"), "{out}");
    let agent = daemon.connect(Origin::Mcp, Some("secretary")).await;
    match agent.set_apart_list(id("travail"), None).await {
        Err(owl_link::CallError::Answer(problem)) => assert_eq!(
            problem.words,
            "Only the user reviews what is set apart from agents."
        ),
        other => panic!("an agent read the list: {other:?}"),
    }
}
