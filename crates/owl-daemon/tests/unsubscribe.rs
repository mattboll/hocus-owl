//! "Se désabonner" (gmail-misses.md section 1.5), on a seeded Gmail store
//! and a local HTTPS server standing in for the sender (its own
//! certificate, `OWL_TEST_WEB`): the window's alone; Annuler inside the
//! hold sends nothing; after it, one POST of RFC 8058's body, no cookie,
//! no Referer, and the source remembered. A refusal settles `refused`
//! with its status; Spam and a header-only copy are never unsubscribed.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use owl_types::{LocalId, Origin};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::common::{Bench, HOLD, Seeder, WAIT, account, crlf, id};

const NEWSLETTER: &str = "Authentication-Results: mx.google.com;\n       dkim=pass header.i=@news.example header.s=k1 header.b=abc;\n       spf=pass smtp.mailfrom=news.example\nDKIM-Signature: v=1; a=rsa-sha256; d=news.example; s=k1;\n h=From:Subject:List-Unsubscribe:List-Unsubscribe-Post; bh=x; b=y\nList-Unsubscribe: <https://news.example/u?t=a1>\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\nList-Id: La Lettre <lettre.news.example>\nFrom: La Lettre <lettre@news.example>\nTo: owl@owl.example\nSubject: Novembre\nDate: Mon, 23 Nov 2026 08:00:00 +0000\nMessage-ID: <n1@news.example>\n\nBonjour.\n";

/// The sender's server: every request it was sent, whole, each answered
/// with `status` (`200 OK`).
fn sender(status: &'static str) -> (std::net::SocketAddr, Vec<u8>, Arc<Mutex<Vec<String>>>) {
    let made = rcgen::generate_simple_self_signed(vec!["news.example".to_owned()]).unwrap();
    let der = made.cert.der().to_vec();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![CertificateDer::from(der.clone())], key)
    .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    std::thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let conn = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, tcp);
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            // The head, then its Content-Length's body.
            while let Ok(n) = tls.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&bytes);
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .and_then(|l| l.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= length {
                        break;
                    }
                }
            }
            kept.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&bytes).into_owned());
            let head =
                format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = tls.write_all(head.as_bytes());
            let _ = tls.flush();
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    (addr, der, asked)
}

fn state(bench: &Bench, record: i64) -> String {
    state_and_status(bench, record).0
}

fn state_and_status(bench: &Bench, record: i64) -> (String, Option<u16>) {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row(
        "SELECT state, status FROM unsubscribes WHERE id = ?1",
        [record],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

/// The newsletter again, its own Message-ID `n`.
fn newsletter(n: u32) -> Vec<u8> {
    crlf(&NEWSLETTER.replace("<n1@news.example>", &format!("<n{n}@news.example>")))
}

/// A daemon whose one-click requests go to `addr`, trusting `der`.
async fn started(bench: &Bench, addr: std::net::SocketAddr, der: &[u8]) -> crate::common::Daemon {
    let cert = bench.store_dir("travail").with_file_name("web.der");
    std::fs::write(&cert, der).unwrap();
    bench
        .start_with(&[
            ("OWL_TEST_WEB", &addr.to_string()),
            ("OWL_TEST_WEB_CERT", cert.to_str().unwrap()),
        ])
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn one_click_is_the_windows_held_then_posted_once() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let message = {
        let mut seeder = Seeder::open(&bench, "travail");
        seeder.put(&crlf(NEWSLETTER))
    };
    let (addr, der, asked) = sender("200 OK");
    let cert = bench.store_dir("travail").with_file_name("web.der");
    std::fs::write(&cert, &der).unwrap();
    let daemon = bench
        .start_with(&[
            ("OWL_TEST_WEB", &addr.to_string()),
            ("OWL_TEST_WEB_CERT", cert.to_str().unwrap()),
        ])
        .await;
    let travail = id("travail");

    // Never an agent's, nor the CLI's.
    for (origin, agent) in [(Origin::Mcp, Some("secretaire")), (Origin::Cli, None)] {
        let client = daemon.connect(origin, agent).await;
        let refused = client.unsubscribe(travail.clone(), message).await;
        assert!(
            format!("{refused:?}").contains("not_allowed"),
            "{refused:?}"
        );
    }

    // Annuler inside the hold: nothing leaves.
    let window = daemon.connect(Origin::Window, None).await;
    let held = window.unsubscribe(travail.clone(), message).await.unwrap();
    assert_eq!(
        (held.way.as_str(), held.title.as_str()),
        ("one_click", "La Lettre")
    );
    window
        .unsubscribe_cancel(travail.clone(), held.record)
        .await
        .unwrap();
    tokio::time::sleep(HOLD + HOLD / 2).await;
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(state(&bench, held.record), "cancelled");

    // Left alone: one POST after the hold, RFC 8058's body and nothing else.
    let held = window.unsubscribe(travail.clone(), message).await.unwrap();
    let deadline = Instant::now() + WAIT;
    while state(&bench, held.record) != "done" {
        assert!(
            Instant::now() < deadline,
            "still {}",
            state(&bench, held.record)
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    let request = &asked[0];
    assert!(
        request.starts_with("POST /u?t=a1 HTTP/1.1\r\n"),
        "{request}"
    );
    assert!(request.contains("\r\nHost: news.example\r\n"), "{request}");
    assert!(
        request.ends_with("\r\n\r\nList-Unsubscribe=One-Click"),
        "{request}"
    );
    let lower = request.to_ascii_lowercase();
    assert!(
        !lower.contains("cookie") && !lower.contains("referer"),
        "{request}"
    );
    // Its URI never reaches the log.
    assert!(!daemon.log().contains("t=a1"));
    let _: LocalId = message;
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_settles_refused_and_spam_or_a_header_only_copy_is_never_unsubscribed() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let (refusing, headers_only, spam) = {
        let mut seeder = Seeder::open(&bench, "travail");
        (
            seeder.put(&newsletter(1)),
            seeder.put(&newsletter(2)),
            seeder.put(&newsletter(3)),
        )
    };
    {
        // As the copy leaves them: one by its header fields only, one in
        // Spam.
        let db = rusqlite::Connection::open(bench.store_dir("travail").join(owl_store::DATABASE))
            .unwrap();
        db.execute(
            "UPDATE messages SET content = 'headers', blob = NULL WHERE id = ?1",
            [headers_only.0],
        )
        .unwrap();
        db.execute(
            "INSERT INTO mailboxes (name, special_use) VALUES ('[Gmail]/Spam', '\\Junk')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO locations (message, mailbox, uid)
             SELECT ?1, id, 1 FROM mailboxes WHERE name = '[Gmail]/Spam'",
            [spam.0],
        )
        .unwrap();
    }
    let (addr, der, asked) = sender("410 Gone");
    let daemon = started(&bench, addr, &der).await;
    let travail = id("travail");
    let window = daemon.connect(Origin::Window, None).await;

    for (message, words) in [(headers_only, "not here whole"), (spam, "Spam")] {
        let refused = window.unsubscribe(travail.clone(), message).await;
        assert!(format!("{refused:?}").contains(words), "{refused:?}");
    }

    // The sender says 410: refused, its status kept, never sent again.
    let held = window.unsubscribe(travail.clone(), refusing).await.unwrap();
    let deadline = Instant::now() + WAIT;
    while state(&bench, held.record) == "held" || state(&bench, held.record) == "sending" {
        assert!(
            Instant::now() < deadline,
            "still {}",
            state(&bench, held.record)
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(
        state_and_status(&bench, held.record),
        ("refused".to_owned(), Some(410))
    );
    tokio::time::sleep(HOLD).await;
    assert_eq!(asked.lock().unwrap().len(), 1);
    daemon.stop().await;
}
