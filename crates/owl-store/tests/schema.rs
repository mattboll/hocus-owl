//! Opening a store: schema v1, its folders and modes, the account's
//! check, a newer store refused, migrations that keep every row, a reader
//! beside the writer (ticket 2.5).

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use owl_store::schema::{LATEST, MIGRATIONS, migrate};
use owl_store::{Audience, FOLD_VERSION, OpenError, Options, Reader, Store};
use owl_types::AgentsRead;
use rusqlite::OptionalExtension;

use crate::common::{Bench, Mail, account, query, search};

fn tables(sql: &rusqlite::Connection) -> Vec<String> {
    let mut s = sql
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
             AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'fts_%\\_%' ESCAPE '\\'
             ORDER BY name",
        )
        .unwrap();
    s.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_fresh_store_has_every_table() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.put(&Mail::new(1).message()).unwrap();
    drop(store);
    let sql = bench.sql();
    assert_eq!(
        tables(&sql),
        [
            "addresses",
            "apart_by_hand",
            "apart_conversations",
            "attachments",
            "changes",
            "conversation_marks",
            "draft_attachments",
            "draft_versions",
            "drafts",
            "fetches",
            "fts_attachments",
            "fts_messages",
            "invitations",
            "journal",
            "journal_targets",
            "labels",
            "later",
            "locations",
            "mailboxes",
            "messages",
            "meta",
            "outbox",
            "own_labels",
            "refs",
            "sync_state",
            "threads",
            "transfers",
            "unsubscribed",
            "unsubscribes"
        ]
    );
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    let journal: String = sql
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    let (who, folding): (String, i64) = sql
        .query_row("SELECT account, fold_version FROM meta", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((who.as_str(), folding), ("travail", FOLD_VERSION));

    // The user's alone (decision 0004: no encryption beyond the disk's).
    for folder in [&bench.dir, &bench.dir.join("blobs"), &bench.dir.join("tmp")] {
        assert_eq!(mode(folder), 0o700, "{}", folder.display());
    }
    assert_eq!(mode(&bench.dir.join("store.sqlite")), 0o600);
    let blob = std::fs::read_dir(bench.dir.join("blobs"))
        .unwrap()
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(mode(&blob), 0o600);
    assert_eq!(mode(blob.parent().unwrap()), 0o700);
}

fn digest(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

#[test]
fn a_store_under_the_wrong_folder_is_refused() {
    let bench = Bench::new();
    bench.open().put(&Mail::new(1).message()).unwrap();
    // `travail`'s store moved to where `perso`'s belongs.
    let perso = bench.dir.with_file_name("perso");
    std::fs::rename(&bench.dir, &perso).unwrap();
    let before = digest(&perso.join("store.sqlite"));

    let refused = Store::open(&perso, &account("perso"), Options::default()).unwrap_err();
    assert!(
        matches!(refused, OpenError::WrongAccount { .. }),
        "{refused:?}"
    );
    let words = refused.to_string();
    assert!(
        words.contains("belongs to the account \"travail\", not \"perso\"")
            && words.contains("wrong folder")
            && words.contains("left as it is"),
        "{words}"
    );
    let refused = Reader::open(&perso, &account("perso")).unwrap_err();
    assert!(
        matches!(refused, OpenError::WrongAccount { .. }),
        "{refused:?}"
    );
    assert_eq!(
        digest(&perso.join("store.sqlite")),
        before,
        "the store was changed"
    );
}

#[test]
fn a_newer_store_is_refused() {
    let bench = Bench::new();
    bench.open().put(&Mail::new(1).message()).unwrap();
    bench
        .sql()
        .pragma_update(None, "user_version", LATEST + 1)
        .unwrap();
    let before = digest(&bench.dir.join("store.sqlite"));

    let refused = Store::open(&bench.dir, &bench.account, Options::default()).unwrap_err();
    assert!(matches!(refused, OpenError::Newer { .. }), "{refused:?}");
    let words = refused.to_string();
    assert!(
        words.contains("written by a newer version of Hocus Owl")
            && words.contains("Update Hocus Owl"),
        "{words}"
    );
    let refused = Reader::open(&bench.dir, &bench.account).unwrap_err();
    assert!(matches!(refused, OpenError::Newer { .. }), "{refused:?}");
    assert_eq!(
        digest(&bench.dir.join("store.sqlite")),
        before,
        "the store was changed"
    );
}

#[test]
fn migrations_are_numbered_one_by_one() {
    for (i, m) in MIGRATIONS.iter().enumerate() {
        assert_eq!(m.version, i as i64 + 1);
    }
    assert_eq!(LATEST, MIGRATIONS.len() as i64);
}

/// Every row of every table, as text, but the index's (contentless: its
/// rowids only).
fn dump(sql: &rusqlite::Connection) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for table in tables(sql) {
        let query = if table.starts_with("fts_") {
            format!("SELECT rowid FROM {table} ORDER BY rowid")
        } else {
            format!("SELECT * FROM {table} ORDER BY rowid")
        };
        let mut s = sql.prepare(&query).unwrap();
        let columns = s.column_count();
        let rows: Vec<String> = s
            .query_map([], |r| {
                Ok((0..columns)
                    .map(|i| format!("{:?}", r.get::<_, rusqlite::types::Value>(i).unwrap()))
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        out.push((table, rows));
    }
    out
}

/// The pattern each later migration's test copies: a store at the previous
/// version with rows, migrated, every row still there. Here "version 0"
/// holds a table the program does not know: it is kept (SYNC-08).
#[test]
fn a_version_0_store_with_rows_migrates_and_keeps_them() {
    let bench = Bench::new();
    std::fs::create_dir_all(&bench.dir).unwrap();
    {
        let sql = bench.sql();
        sql.execute_batch(
            "CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT);
             INSERT INTO notes (text) VALUES ('kept'), ('kept too');",
        )
        .unwrap();
    }
    let before = dump(&bench.sql());
    let mut store = bench.open();
    store.put(&Mail::new(1).message()).unwrap();
    drop(store);
    let after = dump(&bench.sql());
    let notes = |d: &[(String, Vec<String>)]| d.iter().find(|(t, _)| t == "notes").cloned();
    assert_eq!(notes(&after), notes(&before));
    assert_eq!(notes(&after).unwrap().1.len(), 2);
}

/// A v1 store as Sprint 2's program left it, written row by row: three
/// messages (two in one Gmail conversation, one from elsewhere; ids with a
/// gap), their blobs, places, labels, addresses, an attachment and its
/// text, a fetch, a gesture, the change feed and both indexes.
fn v1_store(bench: &Bench) -> rusqlite::Connection {
    std::fs::create_dir_all(bench.dir.join("blobs")).unwrap();
    let mut sql = bench.sql();
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..1]).unwrap(), 1);
    sql.execute(
        "INSERT INTO meta (id, account, fold_version, created_at) VALUES (1, 'travail', ?1, 1700000000)",
        [FOLD_VERSION],
    )
    .unwrap();
    sql.execute_batch(
        "INSERT INTO mailboxes (id, name, special_use, uidvalidity, highestmodseq, uidnext)
             VALUES (1, '[Gmail]/All Mail', '\\All', 7, 4242, 60),
                    (2, '[Gmail]/Drafts', '\\Drafts', 3, NULL, NULL);
         INSERT INTO journal (at, actor, origin, kind, targets, undo, state)
             VALUES (1700000000, 'agent:secretaire', 'mcp', 'archive', '[1]', '[]', 'done');",
    )
    .unwrap();
    for (id, n, gm) in [(1, 1u64, true), (2, 2, true), (7, 50, false)] {
        let mail = Mail::new(n);
        let hash = owl_store::hash_of(&mail.raw).to_string();
        let path = bench.dir.join("blobs").join(&hash[..2]);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join(format!("{hash}.zst")),
            zstd::encode_all(&mail.raw[..], 3).unwrap(),
        )
        .unwrap();
        let m = mail.message();
        sql.execute(
            "INSERT INTO messages (id, gm_msgid, gm_thrid, blob, size, internal_date, date,
                                   date_source, message_id, subject, sender, state, flags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'header', ?8, ?9, ?10, 'present', '\\Seen')",
            rusqlite::params![
                id,
                gm.then(|| m.gm_msgid.unwrap().0 as i64),
                // The first two in one conversation.
                gm.then_some(1_780_000_000_000_000_001i64),
                hash,
                mail.raw.len() as i64,
                m.internal_date,
                m.date,
                m.message_id,
                m.subject,
                m.sender,
            ],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO locations (message, mailbox, uid) VALUES (?1, 1, ?2)",
            rusqlite::params![id, n as i64],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO labels (message, label) VALUES (?1, '\\Inbox')",
            [id],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO addresses (message, role, name, address, normalised)
             VALUES (?1, 'from', 'Ada Lovelace', ?2, ?2)",
            rusqlite::params![id, format!("ada{n}@example.com")],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO fts_messages (rowid, subject, sender, recipients, body, attachments)
             VALUES (?1, ?2, ?3, '', ?4, '')",
            rusqlite::params![
                id,
                owl_store::fold(&m.subject),
                owl_store::fold(&format!("Ada Lovelace ada{n}@example.com")),
                owl_store::fold(&m.visible_text)
            ],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO changes (what, message) VALUES ('message', ?1)",
            [id],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO fetches (mailbox, uidvalidity, uid, size, blob, day)
             VALUES ('[Gmail]/All Mail', 7, ?1, ?2, ?3, '2026-11-21')",
            rusqlite::params![n as i64, mail.raw.len() as i64, hash],
        )
        .unwrap();
    }
    sql.execute_batch(
        "INSERT INTO attachments (id, message, part, name, type, size, text_status)
             VALUES (1, 7, '2', 'annexe.pdf', 'application/pdf', 100000, 'text');
         INSERT INTO fts_attachments (rowid, text) VALUES (1, 'annexe energetique');",
    )
    .unwrap();
    sql
}

/// Every row of the tables `before` lists, by the columns they had then.
fn dump_as(
    sql: &rusqlite::Connection,
    before: &[(String, Vec<String>)],
) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for (table, _) in before {
        let columns = if table.starts_with("fts_") {
            "rowid".to_owned()
        } else {
            let mut s = sql
                .prepare(&format!(
                    "SELECT name FROM pragma_table_info('{table}_v1_columns')"
                ))
                .unwrap();
            let names: Vec<String> = s
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            names.join(", ")
        };
        let mut s = sql
            .prepare(&format!("SELECT {columns} FROM {table} ORDER BY rowid"))
            .unwrap();
        let n = s.column_count();
        let rows: Vec<String> = s
            .query_map([], |r| {
                Ok((0..n)
                    .map(|i| format!("{:?}", r.get::<_, rusqlite::types::Value>(i).unwrap()))
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        out.push((table.clone(), rows));
    }
    out
}

/// Migration 0002 on a v1 store with rows in every table: every row, id
/// and index entry kept; `messages` rebuilt with its new columns, each
/// v1 message `full` and in its Gmail conversation.
#[test]
fn a_v1_store_with_rows_migrates_to_v2_and_keeps_them() {
    let bench = Bench::new();
    let sql = v1_store(&bench);
    let before = dump(&sql);
    for (table, rows) in &before {
        assert!(
            !rows.is_empty(),
            "no row in {table}: the test proves nothing there"
        );
    }
    // The v1 columns, kept aside for the comparison after.
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    // The writer migrates as it opens, then recovers: nothing to sweep.
    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    assert_eq!(store.recovered().orphans_swept, 0);
    assert_eq!(store.recovered().blobs, 3);
    let checked = store.check().unwrap();
    assert_eq!((checked.messages, checked.damaged.len()), (3, 0));
    for (n, id) in [(1, 1), (2, 2), (50, 7)] {
        let found = search(&store, &Mail::new(n).token(), 5);
        assert_eq!(found.messages, 1, "message {n}'s index entry");
        assert_eq!(found.page[0].newest, owl_types::LocalId(id));
        assert_eq!(
            store.read_raw(owl_types::LocalId(id)).unwrap(),
            Mail::new(n).raw
        );
    }
    assert_eq!(search(&store, "energetique", 5).messages, 1);
    assert_eq!(store.visible_version().unwrap(), 1);
    drop(store);

    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    let after = dump_as(&sql, &before);
    assert_eq!(after, before, "a v1 row changed");
    let new: Vec<(i64, String, Option<i64>, String)> = sql
        .prepare("SELECT id, content, thread, parsed FROM messages ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        new,
        [
            (1, "full".to_owned(), Some(1), "ok".to_owned()),
            (2, "full".to_owned(), Some(1), "ok".to_owned()),
            (7, "full".to_owned(), None, "ok".to_owned()),
        ]
    );
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    let broken: i64 = sql
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(broken, 0);
    drop(sql);
    // A reader opens it now.
    Reader::open(&bench.dir, &bench.account).unwrap();
}

/// Migration 0003 on a v2 store with rows in every table: every row kept,
/// no base subject yet, the message from elsewhere still waiting for its
/// conversation.
#[test]
fn a_v2_store_with_rows_migrates_to_v3_and_keeps_them() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..2]).unwrap(), 2);
    sql.execute_batch(
        "INSERT INTO refs (message, position, referenced) VALUES (7, 0, 'parent@example.com');
         INSERT INTO transfers (at, kind, reserved, received) VALUES (1700000000, 'headers', 10, 9);",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, rows) in &before {
        if !["sync_state", "threads", "transfers", "refs"].contains(&table.as_str()) {
            assert!(!rows.is_empty(), "no row in {table}");
        }
    }
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    assert_eq!(store.check().unwrap().damaged.len(), 0);
    assert_eq!(search(&store, "energetique", 5).messages, 1);
    drop(store);

    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v2 row changed");
    let new: Vec<(i64, Option<i64>, Option<String>)> = sql
        .prepare("SELECT id, thread, base_subject FROM messages ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        new,
        [(1, Some(1), None), (2, Some(1), None), (7, None, None)]
    );
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    drop(sql);
    Reader::open(&bench.dir, &bench.account).unwrap();
}

/// Migration 0004 on a v3 store with rows in every table: every row kept;
/// each message never checked (agents see it as set apart until the
/// rescan), without a snippet yet; the new indexes there; and the search
/// finds the old rows.
#[test]
fn a_v3_store_with_rows_migrates_to_v4_and_keeps_them() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..3]).unwrap(), 3);
    sql.execute_batch(
        "INSERT INTO refs (message, position, referenced) VALUES (7, 0, 'parent@example.com');
         INSERT INTO transfers (at, kind, reserved, received) VALUES (1700000000, 'headers', 10, 9);
         INSERT INTO threads (gm_thrid) VALUES (NULL);
         UPDATE messages SET thread = 2, base_subject = 'message 50' WHERE id = 7;
         UPDATE sync_state SET phase = 'done', survey = '{}';",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, rows) in &before {
        assert!(
            !rows.is_empty(),
            "no row in {table}: the test proves nothing there"
        );
    }
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    assert_eq!(store.check().unwrap().damaged.len(), 0);
    let clock = owl_query::Clock::new(owl_query::Day::new(2026, 11, 22).unwrap());
    let query = |q: &str| owl_query::parse(q, clock).unwrap();
    let found = store
        .query(&query("energetique"), &Audience::User, 50, None)
        .unwrap();
    assert_eq!((found.conversations, found.page[0].newest.0), (1, 7));
    let all = store
        .query(&query("after:2000"), &Audience::User, 50, None)
        .unwrap();
    assert_eq!((all.conversations, all.messages), (2, 3));
    // Never checked: an agent sees each as a stub, and no word finds it.
    let agent = Audience::Agent {
        read: AgentsRead::AllButSetApart,
        mask: 0b11,
        senders: Vec::new(),
    };
    let stubs = store.query(&query("after:2000"), &agent, 50, None).unwrap();
    assert_eq!(stubs.conversations, 2);
    assert!(
        stubs
            .page
            .iter()
            .all(|c| c.set_apart && c.subject.is_none())
    );
    let words = store.query(&query("bonjour"), &agent, 50, None).unwrap();
    assert_eq!(words.conversations, 0);
    drop(store);

    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v3 row changed");
    let new: Vec<(i64, i64, i64, Option<String>)> = sql
        .prepare("SELECT id, apart, apart_version, snippet FROM messages ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(new, [(1, 0, 0, None), (2, 0, 0, None), (7, 0, 0, None)]);
    let meta: i64 = sql
        .query_row("SELECT apart_version FROM meta", [], |r| r.get(0))
        .unwrap();
    assert_eq!(meta, 0);
    let indexes: Vec<String> = sql
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'index'
             AND name IN ('messages_thread_date', 'messages_in_reply_to') ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(indexes, ["messages_in_reply_to", "messages_thread_date"]);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    drop(sql);
    Reader::open(&bench.dir, &bench.account).unwrap();
}

/// Migration 0005 on a v4 store whose messages have verdicts: every row
/// kept, and each conversation's state is what its messages give (a
/// secret; one never checked; one checked under older rules; one clear).
#[test]
fn a_v4_store_with_verdicts_migrates_to_v5_and_keeps_them() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..4]).unwrap(), 4);
    sql.execute_batch(
        "INSERT INTO threads (gm_thrid) VALUES (NULL);
         UPDATE messages SET thread = 2 WHERE id = 7;
         UPDATE meta SET apart_version = 2;
         UPDATE messages SET apart = 1, apart_version = 2 WHERE id = 1;
         UPDATE messages SET apart_version = 1 WHERE id = 2;
         UPDATE messages SET apart_version = 2 WHERE id = 7;",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }
    let one: i64 = sql
        .query_row("SELECT thread FROM messages WHERE id = 1", [], |r| r.get(0))
        .unwrap();

    let store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    let clock = owl_query::Clock::new(owl_query::Day::new(2026, 11, 22).unwrap());
    let query = |q: &str| owl_query::parse(q, clock).unwrap();
    let agent = Audience::Agent {
        read: AgentsRead::AllButSetApart,
        mask: 0b11,
        senders: Vec::new(),
    };
    // The plain one alone is found by a word.
    let found = store.query(&query("bonjour"), &agent, 50, None).unwrap();
    assert_eq!(
        found
            .page
            .iter()
            .map(|c| (c.newest.0, c.set_apart))
            .collect::<Vec<_>>(),
        [(7, false)]
    );
    drop(store);

    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v4 row changed");
    let carried: Vec<(i64, i64)> = sql
        .prepare("SELECT id, conversation_apart FROM messages ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(carried, [(1, 1 | 8), (2, 1 | 8), (7, 0)]);
    let kept: Vec<(i64, i64)> = sql
        .prepare("SELECT conversation, reasons FROM apart_conversations ORDER BY conversation")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    // 1's secret and 2's older rules, in their one conversation.
    assert_eq!(kept, [(one, 1 | 8)]);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0006 on a v5 store with rows in every table: every row
/// kept, each message's facts not worked out (version 0) and the store's
/// rescan due; a message stored after has its facts at once.
#[test]
fn a_v5_store_with_rows_migrates_to_v6_and_keeps_them() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..5]).unwrap(), 5);
    sql.execute_batch(
        "UPDATE meta SET apart_version = 2;
         UPDATE messages SET apart = 1, apart_version = 2 WHERE id = 1;",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    assert!(store.facts_left().unwrap());
    let mail = Mail::new(60);
    let mut message = mail.message();
    message.facts = Some(owl_facts::Facts {
        automated: true,
        ..owl_facts::Facts::default()
    });
    let new = store.put(&message).unwrap().id();
    drop(store);

    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    let after = dump_as(&sql, &before);
    for ((table, rows), (_, was)) in after.iter().zip(&before) {
        // The new message's own rows aside.
        assert_eq!(&rows[..was.len()], &was[..], "a v5 row of {table} changed");
    }
    let facts: Vec<(i64, i64, i64)> = sql
        .prepare("SELECT id, automated, facts_version FROM messages ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        facts,
        [
            (1, 0, 0),
            (2, 0, 0),
            (7, 0, 0),
            (new.0, 1, i64::from(owl_facts::VERSION))
        ]
    );
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0007 on a v6 store with rows in every table and Sprint 2's
/// records as its program wrote them (a done agent's "Non lu", a waiting
/// record cancelled, an archive waiting): every row kept, each record's
/// targets as rows, the one never sent cancelled (nothing old reaches a
/// server without a fresh gesture), and the old records still undone by
/// Annuler.
#[test]
fn a_v6_store_with_sprint_2_records_migrates_to_v7_and_keeps_them() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..6]).unwrap(), 6);
    let gm = |n: u64| Mail::new(n).message().gm_msgid.unwrap().0;
    sql.execute_batch(&format!(
        r#"UPDATE messages SET flags = '' WHERE id = 7;
           INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state)
           VALUES (1700000100, 'agent:secretaire', 'mcp', 'mark_unread', '{{}}',
                   '[{{"message":7}}]',
                   '{{"attribute":"seen","before":[{{"message":7,"was":true}}]}}', 'done'),
                  (1700000200, 'user', 'window', 'archive', '{{}}',
                   '[{{"message":7}}]',
                   '{{"attribute":"inbox","before":[{{"message":7,"was":true}}]}}', 'undone'),
                  (1700000300, 'user', 'window', 'archive', '{{}}',
                   '[{{"message":1,"gm_msgid":{one}}},{{"message":2,"gm_msgid":{two}}}]',
                   '{{"attribute":"inbox","before":[{{"message":1,"was":true}},
                                                   {{"message":2,"was":false}}]}}',
                   'waiting');"#,
        one = gm(1),
        two = gm(2),
    ))
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    let after = dump_as(&sql, &before);
    let mut expected = before.clone();
    let journal = &mut expected.iter_mut().find(|(t, _)| t == "journal").unwrap().1;
    assert!(journal[3].contains("Text(\"waiting\")"), "{}", journal[3]);
    journal[3] = journal[3].replace("Text(\"waiting\")", "Text(\"cancelled\")");
    assert_eq!(
        after, expected,
        "a v6 row changed, but the record never sent"
    );
    let targets: Vec<(i64, i64, Option<i64>, String, String)> = sql
        .prepare(
            "SELECT record, message, gm_msgid, before, state FROM journal_targets
             ORDER BY record, message",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let gm1 = gm(1) as i64;
    let gm2 = gm(2) as i64;
    assert_eq!(
        targets,
        [
            // v1's record named its target by a bare number: kept, no row.
            (2, 7, None, r#"{"seen":true}"#.to_owned(), "done".to_owned()),
            (
                3,
                7,
                None,
                r#"{"inbox":true}"#.to_owned(),
                "waiting".to_owned()
            ),
            (
                4,
                1,
                Some(gm1),
                r#"{"inbox":true}"#.to_owned(),
                "waiting".to_owned()
            ),
            // Out of the inbox already: the archive changed nothing of it.
            (4, 2, Some(gm2), "{}".to_owned(), "waiting".to_owned()),
        ]
    );
    // Neither the archive never sent nor the record cancelled by Sprint 2
    // shows, nor waits to be sent.
    let inbox = |store: &Store, id| store.view(owl_types::LocalId(id)).unwrap().unwrap().inbox;
    assert!(inbox(&store, 1));
    assert!(inbox(&store, 7));
    assert!(store.waiting().unwrap().is_empty());

    // Annuler: the agent's done "Non lu" reversed.
    let rights = owl_store::Rights {
        account: "Travail",
        agents_on: true,
        agents_do: owl_types::AgentsDo::Tidy,
        agents_read: &Audience::User,
    };
    let undone = store.undo(&owl_store::Who::user(), &rights).unwrap();
    assert_eq!(undone.record, owl_store::RecordId(2));
    assert_eq!(
        undone.to_string(),
        "Undone: 1 conversation marked as unread by secretaire"
    );
    let owl_store::UndoneHow::Reversed(back) = undone.how else {
        panic!("{:?}", undone.how);
    };
    let back = store.record_of(back).unwrap().unwrap();
    assert_eq!(back.kind, owl_types::GestureKind::MarkRead);
    assert_eq!(back.messages, [owl_types::LocalId(7)]);
    assert!(store.view(owl_types::LocalId(7)).unwrap().unwrap().seen);

    // A message stored after takes an id past every record's.
    let new = store.put(&Mail::new(60).message()).unwrap().id();
    assert_eq!(new, owl_types::LocalId(8));
    drop(store);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0008 on a v7 store with rows in every table: every row kept,
/// no place's MODSEQ known yet.
#[test]
fn a_v7_store_with_rows_migrates_to_v8_and_keeps_them() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..7]).unwrap(), 7);
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    drop(Store::open(&bench.dir, &bench.account, Options::default()).unwrap());
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v7 row changed");
    let (places, known): (i64, i64) = sql
        .query_row("SELECT count(*), count(modseq) FROM locations", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert!(places > 0);
    assert_eq!(known, 0);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0009 on a v8 store with rows and Sprint 6's records (a
/// gesture's targets, a Plus tard, a conversation's marks, a label of
/// ours): every row kept, a `\Draft` known as one and kept out of its
/// conversation, the records still read, and a send's origin taken.
#[test]
fn a_v8_store_with_sprint_6_records_migrates_to_v9_and_keeps_them() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..8]).unwrap(), 8);
    sql.execute_batch(
        r#"UPDATE messages SET flags = '\Seen \Draft' WHERE id = 2;
           INSERT INTO journal (id, at, actor, origin, kind, args, targets, undo, state,
                                undoable, words)
           VALUES (10, 1700000400, 'user', 'window', 'later',
                   '{"until":1800000000,"label":"Plus tard/2027-01-15","conversations":1}',
                   '[]', '{}', 'done', 1, NULL),
                  (11, 1700000500, 'agent:secretaire', 'mcp', 'archive',
                   '{"conversations":1}', '[]', '{}', 'refused', 1, 'Mailbox is read-only');
           INSERT INTO journal_targets (record, message, gm_msgid, before, state, mailbox,
                                        uidvalidity, uid, modseq, words)
           VALUES (10, 1, NULL, '{"inbox":true,"label:Plus tard/2027-01-15":false}', 'done',
                   '[Gmail]/All Mail', 7, 1, 4300, NULL),
                  (11, 7, NULL, '{"inbox":true}', 'refused', NULL, NULL, NULL, NULL,
                   'Mailbox is read-only');
           INSERT INTO later (gm_thrid, due, label, record)
           VALUES (1780000000000000001, 1800000000, 'Plus tard/2027-01-15', 10);
           INSERT INTO conversation_marks (root, on_top_since) VALUES ('<50@owl.example>', 1700000600);
           INSERT INTO own_labels (name, kind, created_at)
           VALUES ('Plus tard/2027-01-15', 'later', 1700000400);
           UPDATE locations SET modseq = 4300 WHERE message = 1;"#,
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v8 row changed");
    let drafts: Vec<i64> = sql
        .prepare("SELECT id FROM messages WHERE draft = 1")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(drafts, [2], "the `\\Draft` known as one");
    for table in ["drafts", "draft_versions", "draft_attachments", "outbox"] {
        let rows: i64 = sql
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }

    // Sprint 6's records read as they were; the refused one still shown.
    let later = store.record_of(owl_store::RecordId(10)).unwrap().unwrap();
    assert_eq!(later.kind, owl_types::GestureKind::Later);
    assert_eq!(later.targets.len(), 1);
    let refused = store.record_of(owl_store::RecordId(11)).unwrap().unwrap();
    assert_eq!(refused.state, owl_store::RecordState::Refused);
    assert_eq!(refused.words.as_deref(), Some("Mailbox is read-only"));
    assert_eq!(store.later().unwrap().len(), 1);
    // The conversation of 1 and 2 has one message now: its draft is out.
    let conversation = store
        .query(&query("jeton1"), &Audience::User, 1, None)
        .unwrap()
        .page[0]
        .clone();
    assert_eq!(conversation.messages, 1);
    assert_eq!(search(&store, "jeton2", 10).conversations, 0);
    assert_eq!(search(&store, "jeton2 in:drafts", 10).conversations, 1);
    // A send's end has its origin.
    sql.execute(
        "INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state, undoable)
         VALUES (1700000700, 'user', 'send', 'discard_draft', '{\"draft\":1}', '[]', '{}',
                 'done', 0)",
        [],
    )
    .unwrap();
    let id: i64 = sql
        .query_row("SELECT max(id) FROM journal", [], |r| r.get(0))
        .unwrap();
    let sent = store.record_of(owl_store::RecordId(id)).unwrap().unwrap();
    assert_eq!(sent.who.origin, owl_types::Origin::Send);
    assert_eq!(sent.draft, Some(owl_types::DraftId(1)));
    let new = store.put(&Mail::new(60).message()).unwrap().id();
    assert_eq!(new, owl_types::LocalId(8));
    drop(store);
    for check in ["integrity_check", "foreign_key_check"] {
        let found: Option<String> = sql
            .query_row(&format!("PRAGMA {check}"), [], |r| r.get(0))
            .optional()
            .unwrap();
        assert!(
            matches!(found.as_deref(), None | Some("ok")),
            "{check}: {found:?}"
        );
    }
}

/// Migration 0010 (#139) on a v9 store with rows: every row kept, and
/// every message done with as far as notifications go, so the first start
/// after the update tells nothing old.
#[test]
fn a_v9_store_migrates_to_v10_and_notifies_nothing_old() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..9]).unwrap(), 9);
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    drop(Store::open(&bench.dir, &bench.account, Options::default()).unwrap());
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v9 row changed");
    let (messages, done): (i64, i64) = sql
        .query_row(
            "SELECT count(*), count(notified_at) FROM messages",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(messages > 0);
    assert_eq!(done, messages);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0011 (#142) on a v10 store with rows: every row kept, and
/// the outbox knows when an entry was told, cleared when it moves.
#[test]
fn a_v10_store_migrates_to_v11_and_keeps_its_rows() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..10]).unwrap(), 10);
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    drop(Store::open(&bench.dir, &bench.account, Options::default()).unwrap());
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v10 row changed");
    let told: i64 = sql
        .query_row("SELECT count(told_at) FROM outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(told, 0);
    let trigger: i64 = sql
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'trigger'
             AND name = 'outbox_told_cleared'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(trigger, 1);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0012 (#132) on a v11 store with rows: every row kept, and
/// nothing old is new to the tray's dot, nor was ever looked at.
#[test]
fn a_v11_store_migrates_to_v12_and_nothing_old_is_new() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..11]).unwrap(), 11);
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    drop(Store::open(&bench.dir, &bench.account, Options::default()).unwrap());
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v11 row changed");
    let (messages, arrived): (i64, i64) = sql
        .query_row(
            "SELECT count(*), count(arrived_at) FROM messages",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(messages > 0);
    assert_eq!(arrived, 0);
    let looked: Option<i64> = sql
        .query_row("SELECT looked_at FROM meta", [], |r| r.get(0))
        .unwrap();
    assert_eq!(looked, None);
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    assert_eq!(
        reader.inbox_new(None).unwrap(),
        owl_store::InboxNew::default()
    );
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0013 (#144) on a v12 store with rows, an outbox entry among
/// them: every row and id kept; the change feed gains `at`, its counter
/// carried over (no seq given twice, past a row removed); `outbox.blob`
/// may be NULL; the triggers on and naming the outbox made again.
#[test]
fn a_v12_store_migrates_to_v13_and_keeps_its_rows_and_seqs() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..12]).unwrap(), 12);
    sql.execute_batch(
        "INSERT INTO drafts (id, origin, mode, from_address, created_at, saved_at, state)
             VALUES (4, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'sent');
         INSERT INTO outbox (id, draft, message_id, blob, size, envelope_from, recipients, state,
                             held_at, sent_at, told_at)
             VALUES (9, 4, 'sent-1@example.org', 'ab', 10, 'bob@example.org', '[]', 'sent',
                     1700000000, 1700000010, NULL);",
    )
    .unwrap();
    // The newest entry removed (as an erase does): the counter is above
    // the feed's last seq.
    let counter: i64 = sql
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name = 'changes'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    sql.execute("DELETE FROM changes WHERE seq = ?1", [counter])
        .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    drop(Store::open(&bench.dir, &bench.account, Options::default()).unwrap());
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v12 row changed");
    let (changes, stamped): (i64, i64) = sql
        .query_row("SELECT count(*), count(at) FROM changes", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert!(changes > 0);
    assert_eq!(stamped, changes);
    let floor: i64 = sql
        .query_row("SELECT feed_floor FROM meta", [], |r| r.get(0))
        .unwrap();
    assert_eq!(floor, 0);
    sql.execute("INSERT INTO changes (what) VALUES ('facts')", [])
        .unwrap();
    assert_eq!(sql.last_insert_rowid(), counter + 1, "a seq given twice");
    let blob_required: bool = sql
        .query_row(
            "SELECT \"notnull\" FROM pragma_table_info('outbox') WHERE name = 'blob'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!blob_required);
    let triggers: Vec<String> = sql
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'trigger'
             AND name IN ('outbox_told_cleared', 'drafts_sent_copy_stored') ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(triggers, ["drafts_sent_copy_stored", "outbox_told_cleared"]);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0014 (#148) on a v13 store with outbox entries, one sent and
/// one whose copy waits: every row and id kept; a copy may now be
/// `appending`, and nothing else new; the triggers on and naming the
/// outbox made again, and still at work.
#[test]
fn a_v13_store_migrates_to_v14_and_a_copy_may_be_appending() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..13]).unwrap(), 13);
    sql.execute_batch(
        "INSERT INTO drafts (id, origin, mode, from_address, created_at, saved_at, state)
             VALUES (4, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'sent'),
                    (5, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'sending');
         INSERT INTO outbox (id, draft, message_id, blob, size, envelope_from, recipients, state,
                             held_at, sent_at, sent_copy, told_at)
             VALUES (9, 4, 'sent-1@example.org', NULL, 10, 'bob@example.org', '[]', 'sent',
                     1700000000, 1700000010, 'appended', NULL),
                    (10, 5, 'sent-2@example.org', 'cd', 12, 'bob@example.org',
                     '[\"ann@example.org\"]', 'accepted', 1700000020, NULL, 'pending',
                     1700000030);",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    drop(Store::open(&bench.dir, &bench.account, Options::default()).unwrap());
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v13 row changed");
    sql.execute(
        "UPDATE outbox SET sent_copy = 'appending' WHERE id = 10",
        [],
    )
    .unwrap();
    assert!(
        sql.execute("UPDATE outbox SET sent_copy = 'sending' WHERE id = 10", [])
            .is_err(),
        "a copy state not in the graph"
    );
    // The outbox's trigger: a move clears when it was told.
    sql.execute("UPDATE outbox SET state = 'sent' WHERE id = 10", [])
        .unwrap();
    let told: Option<i64> = sql
        .query_row("SELECT told_at FROM outbox WHERE id = 10", [], |r| r.get(0))
        .unwrap();
    assert_eq!(told, None);
    let triggers: Vec<String> = sql
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'trigger'
             AND name IN ('outbox_told_cleared', 'drafts_sent_copy_stored') ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(triggers, ["drafts_sent_copy_stored", "outbox_told_cleared"]);
    let check: String = sql
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Migration 0019 (#234) on a v18 store with drafts, one open and one
/// closed: every row kept, and none of them untouched: a draft written
/// before, with something in it (0022), is kept and uploaded as it was.
/// The column is read here as 0019 left it; since 0022 nothing reads nor
/// writes it (`drafts.at_close` and the opening's fields say it).
#[test]
fn a_v18_store_migrates_to_v19_and_its_drafts_are_not_untouched() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..18]).unwrap(), 18);
    sql.execute_batch(
        "INSERT INTO drafts (id, origin, mode, from_address, created_at, saved_at, state, text)
             VALUES (4, 'user', 'reply', 'bob@example.org', 1700000000, 1700000000, 'open',
                     'Bonjour'),
                    (5, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'closed',
                     '');",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v18 row changed");
    let untouched: i64 = sql
        .query_row("SELECT sum(untouched) FROM drafts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(untouched, 0);
    // The open one, closed: kept.
    store.set_draft_open(owl_types::DraftId(4), false).unwrap();
    let states: Vec<String> = sql
        .prepare("SELECT state FROM drafts ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(states, ["closed", "closed"]);
}

/// Migration 0020 (#235) on a v19 store with a draft on the server: every
/// row kept, and no draft written elsewhere read for it yet.
#[test]
fn a_v19_store_migrates_to_v20_and_no_draft_beside_was_read() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..19]).unwrap(), 19);
    sql.execute_batch(
        "INSERT INTO drafts (id, origin, mode, from_address, created_at, saved_at, state,
                             base_gm_msgid, changed_since_base)
             VALUES (4, 'user', 'reply', 'bob@example.org', 1700000000, 1700000000, 'closed',
                     77, 0);",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v19 row changed");
    let read: i64 = sql
        .query_row("SELECT sum(beside_read) FROM drafts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(read, 0);
    // In step and alone in its conversation: not due.
    store.set_server_drafts(true).unwrap();
    assert!(store.drafts_due(i64::MAX / 2).unwrap().is_empty());
}

/// Migration 0021 (#237) on a v20 store with a draft's versions, one built
/// and one on the server: every row kept, none marked taken, and the one
/// on the server still in the day's count.
#[test]
fn a_v20_store_migrates_to_v21_and_its_uploads_count_as_before() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..20]).unwrap(), 20);
    sql.execute_batch(
        "INSERT INTO drafts (id, origin, mode, from_address, created_at, saved_at, state)
             VALUES (4, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'closed');
         INSERT INTO draft_versions (draft, number, message_id, blob, size, saved_at, words,
                                     written, gm_msgid, state)
             VALUES (4, 1, 'v1@example.org', 'b1', 300, 1700000000, 1, 'here', 77, 'on_server'),
                    (4, 2, 'v2@example.org', 'b2', 500, 1700000010, 1, 'here', NULL, 'local');",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v20 row changed");
    let taken: i64 = sql
        .query_row("SELECT sum(appended) FROM draft_versions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(taken, 0);
    assert_eq!(store.uploaded_since(1_700_000_000).unwrap(), 300);
}

/// Migration 0022 (#274) on a v21 store with drafts: every row kept. One
/// never changed (0019's `untouched`) is as its opening made it, its file
/// the opening's, and ended, it comes back for its composer; one the user
/// had changed follows the rule from now on, only a blank field of it
/// empty; one he discarded, and an agent's, stay.
#[test]
fn a_v21_store_migrates_to_v22_and_its_drafts_follow_the_empty_rule() {
    let bench = Bench::new();
    let mut sql = v1_store(&bench);
    assert_eq!(migrate(&mut sql, &MIGRATIONS[..21]).unwrap(), 21);
    sql.execute_batch(
        "INSERT INTO drafts (id, origin, mode, from_address, created_at, saved_at, state,
                             to_list, subject, text, untouched)
             VALUES (4, 'user', 'reply', 'bob@example.org', 1700000000, 1700000000, 'open',
                     '[{\"name\":null,\"address\":\"ada2@example.com\"}]', 'Re: Bug', '> lu', 1),
                    (5, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'discarded',
                     '[]', '', '', 1),
                    (6, 'user', 'reply', 'bob@example.org', 1700000000, 1700000000, 'open',
                     '[]', 'Re: Bug', '', 0),
                    (7, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'open',
                     '[]', '', ' ', 0),
                    (8, 'user', 'new', 'bob@example.org', 1700000000, 1700000000, 'discarded',
                     '[]', '', '', 0),
                    (9, 'agent:secretary', 'new', 'bob@example.org', 1700000000, 1700000000,
                     'open', '[]', '', '', 0);
         INSERT INTO draft_attachments (id, draft, blob, name, type, size, position)
             VALUES (1, 4, 'b1', 'joint.txt', 'text/plain', 9, 0),
                    (2, 9, 'b2', 'plan.txt', 'text/plain', 7, 0);",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, _) in &before {
        if !table.starts_with("fts_") {
            sql.execute_batch(&format!(
                "CREATE TEMP TABLE {table}_v1_columns AS SELECT * FROM {table} WHERE 0"
            ))
            .unwrap();
        }
    }

    let mut store = Store::open(&bench.dir, &bench.account, Options::default()).unwrap();
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, LATEST);
    assert_eq!(dump_as(&sql, &before), before, "a v21 row changed");
    let column = |sql: &rusqlite::Connection, query: &str| -> Vec<String> {
        sql.prepare(query)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        column(&sql, "SELECT at_close FROM drafts ORDER BY id"),
        [
            "ends_empty",
            "ended",
            "ends_empty",
            "ends_empty",
            "stays",
            "stays"
        ]
    );
    assert_eq!(
        column(
            &sql,
            "SELECT coalesce(opening_to || opening_cc || opening_bcc || opening_subject
                             || opening_text, 'unknown')
             FROM drafts ORDER BY id"
        ),
        [
            "[{\"name\":null,\"address\":\"ada2@example.com\"}][][]Re: Bug> lu",
            "[][][]",
            "unknown",
            "unknown",
            "unknown",
            "unknown"
        ]
    );
    assert_eq!(
        column(
            &sql,
            "SELECT CAST(opening AS TEXT) FROM draft_attachments ORDER BY id"
        ),
        ["1", "0"]
    );

    // The one that ended never changed comes back for its composer.
    store.set_draft_open(owl_types::DraftId(5), true).unwrap();
    assert_eq!(store.close_open_drafts().unwrap(), 5);
    assert_eq!(
        column(&sql, "SELECT state FROM drafts ORDER BY id"),
        [
            "discarded",
            "discarded",
            "closed",
            "discarded",
            "discarded",
            "closed"
        ],
        "a subject whose opening is not known is the user's"
    );
}

#[test]
fn a_reader_opens_while_the_writer_writes() {
    let bench = Bench::new();
    let mut store = bench.open();
    let writer = std::thread::spawn(move || {
        for n in 1..=300 {
            store.put(&Mail::new(n).message()).unwrap();
        }
    });
    let mut seen = 0;
    let mut opened = 0;
    loop {
        let done = writer.is_finished();
        let reader = Reader::open(&bench.dir, &bench.account).unwrap();
        opened += 1;
        let count = reader.count().unwrap();
        assert!(count >= seen, "the count went back from {seen} to {count}");
        seen = count;
        if count > 0 {
            let found = reader
                .query(&query(&Mail::new(1).token()), &Audience::User, 5, None)
                .unwrap();
            assert_eq!(found.messages, 1);
            reader.read_raw(found.page[0].newest).unwrap();
        }
        if done {
            break;
        }
    }
    writer.join().unwrap();
    assert_eq!(seen, 300);
    assert!(opened > 1, "the reader never opened during the writes");
}
