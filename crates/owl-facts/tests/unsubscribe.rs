//! How a mail offers to unsubscribe (gmail-misses.md section 1.5): each
//! way and each near miss, written here as the header fields that decide
//! it (invented senders, `.example`).

use owl_facts::{Account, Server, Unsubscribe};
use owl_mime::Parsed;

fn gmail() -> Account {
    Account {
        address: "ada@colibri.example".to_owned(),
        server: Server::Gmail,
    }
}

fn imap() -> Account {
    Account {
        address: "ada@colibri.example".to_owned(),
        server: Server::Imap {
            host: "imap.colibri.example".to_owned(),
        },
    }
}

const AUTH_PASS: &str = "Authentication-Results: mx.google.com;\n       dkim=pass header.i=@news.example header.s=k1 header.b=abc;\n       spf=pass smtp.mailfrom=news.example;\n       dmarc=pass header.from=news.example\n";
const SIGNED: &str = "DKIM-Signature: v=1; a=rsa-sha256; d=news.example; s=k1;\n h=From:Subject:List-Unsubscribe:List-Unsubscribe-Post; bh=x; b=y\n";
const POST: &str = "List-Unsubscribe-Post: List-Unsubscribe=One-Click\n";
const HTTPS: &str = "List-Unsubscribe: <https://news.example/u?t=a1>\n";
const BOTH: &str =
    "List-Unsubscribe: <mailto:stop@news.example?subject=stop>, <https://news.example/u?t=a1>\n";

/// A newsletter with `fields` above its own.
fn way(fields: &[&str], account: &Account) -> Unsubscribe {
    let mut raw = fields.concat();
    raw.push_str("From: La Lettre <lettre@news.example>\nTo: ada@colibri.example\nSubject: Novembre\nDate: Mon, 23 Nov 2026 08:00:00 +0000\nMessage-ID: <n1@news.example>\nList-Id: La Lettre <lettre.news.example>\n\nBonjour.\n");
    let crlf = raw.replace('\n', "\r\n");
    match owl_mime::parse(crlf.as_bytes(), 1_790_000_000) {
        Parsed::Read(message) => owl_facts::of_message(&message, account).unsubscribe,
        Parsed::Failed => panic!("does not parse"),
    }
}

fn one_click() -> Unsubscribe {
    Unsubscribe::OneClick {
        uri: "https://news.example/u?t=a1".into(),
    }
}

fn page() -> Unsubscribe {
    Unsubscribe::Page {
        uri: "https://news.example/u?t=a1".into(),
    }
}

fn mail() -> Unsubscribe {
    Unsubscribe::Mail {
        to: "stop@news.example".into(),
        subject: Some("stop".into()),
        body: None,
    }
}

#[test]
fn one_click_needs_gmails_word_for_a_signature_covering_both_fields() {
    assert_eq!(
        way(&[AUTH_PASS, SIGNED, POST, HTTPS], &gmail()),
        one_click()
    );
    // Its mailto comes first, one-click still wins: the safest way.
    assert_eq!(way(&[AUTH_PASS, SIGNED, POST, BOTH], &gmail()), one_click());
    // header.d names the domain as well as header.i does.
    let by_d = AUTH_PASS.replace("header.i=@news.example", "header.d=news.example");
    assert_eq!(way(&[&by_d, SIGNED, POST, HTTPS], &gmail()), one_click());
}

#[test]
fn near_misses_of_one_click_fall_to_the_next_way() {
    // The Post field says something else.
    let other = "List-Unsubscribe-Post: List-Unsubscribe=Yes\n";
    assert_eq!(way(&[AUTH_PASS, SIGNED, other, HTTPS], &gmail()), page());
    // The signature leaves one field out.
    let short = SIGNED.replace(":List-Unsubscribe-Post", "");
    assert_eq!(way(&[AUTH_PASS, &short, POST, HTTPS], &gmail()), page());
    // Another domain's signature.
    let theirs = SIGNED.replace("d=news.example", "d=relay.example");
    assert_eq!(way(&[AUTH_PASS, &theirs, POST, BOTH], &gmail()), mail());
    // No DKIM pass in Gmail's own results; a forged field below is ignored.
    let none = AUTH_PASS.replace("dkim=pass", "dkim=none");
    assert_eq!(
        way(&[&none, AUTH_PASS, SIGNED, POST, HTTPS], &gmail()),
        page()
    );
    // A plain server's results are not trusted for it.
    let plain = AUTH_PASS.replace("mx.google.com", "imap.colibri.example");
    assert_eq!(way(&[&plain, SIGNED, POST, HTTPS], &imap()), page());
}

#[test]
fn not_offered_when_failing_unreadable_or_mine() {
    // DKIM failing: the authentication failed.
    let fail = AUTH_PASS.replace("dkim=pass", "dkim=fail");
    assert_eq!(
        way(&[&fail, SIGNED, POST, HTTPS], &gmail()),
        Unsubscribe::None
    );
    // http only, garbage between brackets.
    let http = "List-Unsubscribe: <http://news.example/u?t=a1>, <not a uri>\n";
    assert_eq!(way(&[http], &gmail()), Unsubscribe::None);
    // Sent by the user.
    let me = Account {
        address: "lettre@news.example".to_owned(),
        ..imap()
    };
    assert_eq!(way(&[HTTPS], &me), Unsubscribe::None);
}

#[test]
fn folded_and_encoded_fields_read_as_one() {
    let folded = "List-Unsubscribe: <mailto:stop@news.example?subject=stop>,\n <https://news.example/u?t=a1>\n";
    assert_eq!(way(&[folded], &imap()), mail());
    let encoded = "List-Unsubscribe: =?utf-8?q?=3Chttps=3A=2F=2Fnews=2Eexample=2Fu=3Ft=3Da1=3E?=\n";
    assert_eq!(way(&[encoded], &imap()), page());
}
