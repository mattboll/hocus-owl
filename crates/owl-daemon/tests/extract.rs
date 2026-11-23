//! The attachments' queue (copy.md, section 8; CONT-56): spike 10's files
//! in mail of a store, read by `hocus-owl-extract` while the background
//! process runs. Each gets its status, every mail stays found, the PDF's
//! text is found by `energetique`, and the process outlives them all.

use std::time::{Duration, Instant};

use owl_bench::attachments::{
    bomb_docx, diagnostic_pdf, huge_png, mail_with, rapport_docx, recursive_pdf,
};
use owl_store::{Address, AddressRole, Content, NewAttachment, NewMessage, Options, Reader, Store};
use owl_types::{LocalId, Origin};

use crate::common::{Bench, account, id};

/// Each file, its type, and the status it must end with.
fn files() -> Vec<(&'static str, &'static str, Vec<u8>, &'static str)> {
    vec![
        (
            "diagnostic.pdf",
            "application/pdf",
            diagnostic_pdf(),
            "text",
        ),
        (
            "rapport.docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            rapport_docx(),
            "text",
        ),
        (
            "recursive.pdf",
            "application/pdf",
            recursive_pdf(),
            "worker_died",
        ),
        (
            "bomb.docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            bomb_docx(),
            "bomb",
        ),
        ("huge.png", "image/png", huge_png(), "none"),
    ]
}

fn statuses(bench: &Bench) -> Vec<(i64, String)> {
    let sql = rusqlite::Connection::open_with_flags(
        bench.store_dir("perso").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut statement = sql
        .prepare("SELECT message, text_status FROM attachments ORDER BY message")
        .unwrap();
    statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn spike_10s_files_get_their_statuses_and_the_mail_stays_found() {
    let mut bench = Bench::new();
    bench.configure(&[account("perso", "Perso")]);
    let files = files();
    {
        let mut store = Store::open(&bench.store_dir("perso"), &id("perso"), Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"));
        for (n, (name, mime_type, part, _)) in files.iter().enumerate() {
            let subject = format!("Votre dossier {}, pièce jointe {name}", n + 1);
            let raw = mail_with(&subject, "agence@example.com", name, mime_type, part);
            let id = store
                .put(&NewMessage {
                    content: Content::Full(&raw),
                    internal_date: 1_790_000_000 + n as i64,
                    subject,
                    sender: "agence@example.com".to_owned(),
                    addresses: vec![Address {
                        role: AddressRole::From,
                        name: None,
                        address: "agence@example.com".to_owned(),
                    }],
                    attachments: vec![NewAttachment {
                        part: "2".to_owned(),
                        name: Some((*name).to_owned()),
                        mime_type: (*mime_type).to_owned(),
                        size: part.len() as u64,
                    }],
                    visible_text: "Voici la pièce jointe.".to_owned(),
                    ..NewMessage::default()
                })
                .unwrap()
                .id();
            assert_eq!(id, LocalId(n as i64 + 1));
        }
    }
    let mut daemon = bench.start().await;

    let deadline = Instant::now() + Duration::from_secs(60);
    while statuses(&bench).iter().any(|(_, s)| s == "pending") {
        assert!(
            daemon.helper.ended().is_none(),
            "the daemon ended:\n{}",
            daemon.log()
        );
        assert!(
            Instant::now() < deadline,
            "attachments still pending: {:?}\n{}",
            statuses(&bench),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let expected: Vec<(i64, String)> = files
        .iter()
        .enumerate()
        .map(|(n, (_, _, _, status))| (n as i64 + 1, (*status).to_owned()))
        .collect();
    assert_eq!(statuses(&bench), expected);

    let reader = Reader::open(&bench.store_dir("perso"), &id("perso")).unwrap();
    for n in 1..=files.len() {
        let found = reader.search(&format!("dossier \"{n}\""), 10).unwrap();
        assert_eq!(found.count, 1, "mail {n} not found by its subject");
        assert_eq!(found.hits[0].id, LocalId(n as i64));
    }
    let found = reader.search("energetique", 10).unwrap();
    assert_eq!(
        found.hits.iter().map(|h| h.id).collect::<Vec<_>>(),
        [LocalId(1)]
    );
    let found = reader.search("ete association", 10).unwrap();
    assert_eq!(
        found.hits.iter().map(|h| h.id).collect::<Vec<_>>(),
        [LocalId(2)]
    );

    // The background process outlived every worker, and answers.
    assert!(daemon.helper.ended().is_none(), "{}", daemon.log());
    let client = daemon.connect(Origin::Cli, None).await;
    let status = client
        .status()
        .await
        .unwrap_or_else(|e| panic!("no status: {e}\n{}", daemon.log()));
    assert_eq!(status.accounts.len(), 1);
    assert!(!daemon.log().contains("panicked"), "{}", daemon.log());
}
