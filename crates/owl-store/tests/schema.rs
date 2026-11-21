//! Opening a store: schema v1, its folders and modes, the account's
//! check, a newer store refused, migrations that keep every row, a reader
//! beside the writer (ticket 2.5).

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use owl_store::schema::{LATEST, MIGRATIONS, Migration, migrate};
use owl_store::{FOLD_VERSION, OpenError, Options, Reader, Store, TextStatus};

use crate::common::{Bench, Mail, account};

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
            "attachments",
            "changes",
            "fetches",
            "fts_attachments",
            "fts_messages",
            "journal",
            "labels",
            "locations",
            "mailboxes",
            "messages",
            "meta"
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
        words.contains("written by a newer version of hocus-owl")
            && words.contains("Update hocus-owl"),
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

/// The same pattern one version up, with a migration of the test's own: a
/// v1 store with rows in every table, then a column and a table added.
#[test]
fn a_v1_store_with_rows_migrates_and_keeps_them() {
    let bench = Bench::new();
    let mut store = bench.open();
    for n in [1, 50] {
        store.put(&Mail::new(n).with_fetch().message()).unwrap();
    }
    let attachment = store.attachments_of(owl_types::LocalId(2)).unwrap()[0].0;
    store
        .set_attachment_text(attachment, TextStatus::Text, Some("Annexe"))
        .unwrap();
    drop(store);
    let mut sql = bench.sql();
    sql.execute_batch(
        "INSERT INTO mailboxes (name, special_use) VALUES ('[Gmail]/Drafts', '\\Drafts');
         INSERT INTO journal (at, actor, origin, kind, targets, undo, state)
             VALUES (1700000000, 'agent:secretaire', 'mcp', 'archive', '[1]', '[]', 'done');",
    )
    .unwrap();
    let before = dump(&sql);
    for (table, rows) in &before {
        assert!(
            !rows.is_empty(),
            "no row in {table}: the test proves nothing there"
        );
    }

    const V2: Migration = Migration {
        version: 2,
        sql: "ALTER TABLE messages ADD COLUMN snoozed_until INTEGER;
              CREATE TABLE conversations (id INTEGER PRIMARY KEY, gm_thrid INTEGER);",
    };
    let list = [MIGRATIONS, &[V2]].concat();
    assert_eq!(migrate(&mut sql, &list).unwrap(), 2);
    let after = dump(&sql);
    for (table, rows) in &before {
        let (_, now) = after.iter().find(|(t, _)| t == table).unwrap();
        let now: Vec<String> = if table == "messages" {
            // The new column, empty, at the end of each row.
            now.iter()
                .map(|r| r.strip_suffix("|Null").unwrap().to_owned())
                .collect()
        } else {
            now.clone()
        };
        assert_eq!(&now, rows, "{table} changed");
    }
    // The program refuses it now: it is newer than it knows.
    drop(sql);
    let refused = Store::open(&bench.dir, &bench.account, Options::default()).unwrap_err();
    assert!(
        matches!(refused, OpenError::Newer { found: 2, known: 1 }),
        "{refused:?}"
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
            let found = reader.search(&Mail::new(1).token(), 5).unwrap();
            assert_eq!(found.count, 1);
            reader.read_raw(found.hits[0].id).unwrap();
        }
        if done {
            break;
        }
    }
    writer.join().unwrap();
    assert_eq!(seen, 300);
    assert!(opened > 1, "the reader never opened during the writes");
}
