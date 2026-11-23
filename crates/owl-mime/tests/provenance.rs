//! What agents are told of where a mail comes from and where its links go
//! (search-mcp.md section 5): links with their real targets (CONT-13), the
//! account server's own `Authentication-Results`, CONT-15's warnings.

use owl_mime::Link;

use crate::common::{crlf, html, read};

fn link(text: &str, target: &str, flagged: bool) -> Link {
    Link {
        text: text.to_owned(),
        target: target.to_owned(),
        text_names_another_host: flagged,
    }
}

#[test]
fn links_come_with_their_real_targets_and_a_mismatch_is_flagged() {
    let message = read(&html(
        "<p>Voici <a href=\"https://ateliers.example/devis/42\">le devis</a>.</p>\
         <p><a href=\"https://evil.example/login\">https://bank.example</a></p>\
         <p><a href=\"https://www.bank.example/compte\">bank.example</a></p>\
         <p><a href=\"https://bank.example@evil.example/\">www.bank.example</a></p>\
         <p><a href=\"mailto:evil@x.example\">support@bank.example</a></p>\
         <p><a href=\"javascript:alert(1)\">clic</a> <a href=\"file:///etc/passwd\">f</a>\
            <a href=\"/relative\">r</a></p>",
    ));
    assert_eq!(
        message.links,
        [
            link("le devis", "https://ateliers.example/devis/42", false),
            link("https://bank.example", "https://evil.example/login", true),
            link("bank.example", "https://www.bank.example/compte", false),
            link(
                "www.bank.example",
                "https://bank.example@evil.example/",
                true
            ),
            link("support@bank.example", "mailto:evil@x.example", true),
        ]
    );
    assert_eq!(message.links_dropped, 3);
}

/// A link hidden whole is not one the reader sees; its text hidden makes
/// it a link with no text (CONT-13's last test).
#[test]
fn hidden_links_are_not_listed() {
    let message = read(&html(
        "<p>Lunch at noon?</p>\
         <div style=\"display:none\"><a href=\"https://x.example/collect\">here</a></div>\
         <a href=\"https://evil.example/\"><span style=\"font-size:0\">https://bank.example</span></a>",
    ));
    assert_eq!(message.links, [link("", "https://evil.example/", false)]);
}

#[test]
fn plain_text_addresses_are_links() {
    let message = read(&crlf(
        "From: <a@example.com>\nSubject: s\nContent-Type: text/plain; charset=utf-8\n\n\
         Le dossier : https://ateliers.example/d/42. Écrire à <mailto:helene@ateliers.example>,\n\
         pas à ftp://old.example/x.\n",
    ));
    assert_eq!(
        message.links,
        [
            link(
                "https://ateliers.example/d/42",
                "https://ateliers.example/d/42",
                false
            ),
            link(
                "mailto:helene@ateliers.example",
                "mailto:helene@ateliers.example",
                false
            ),
        ]
    );
}

const GMAIL: &str = "Authentication-Results: mx.google.com;\n       \
    dkim=pass header.i=@ateliers.example header.s=s1 header.b=abc;\n       \
    spf=pass (google.com: domain of helene@ateliers.example designates 192.0.2.1 as permitted \
    sender) smtp.mailfrom=helene@ateliers.example;\n       \
    dmarc=pass (p=NONE sp=NONE dis=NONE) header.from=ateliers.example\n";

fn with_headers(headers: &str) -> Vec<u8> {
    crlf(&format!(
        "{headers}From: Hélène <helene@ateliers.example>\nSubject: Devis\n\
         Content-Type: text/plain; charset=utf-8\n\nBonjour\n"
    ))
}

#[test]
fn gmails_authentication_results_are_read() {
    let message = read(&with_headers(GMAIL));
    let auth = message.authentication("mx.google.com").unwrap();
    assert_eq!(auth.by, "mx.google.com");
    assert_eq!(auth.spf.as_deref(), Some("pass"));
    assert_eq!(auth.dkim.as_deref(), Some("pass"));
    assert_eq!(auth.dmarc.as_deref(), Some("pass"));
    assert_eq!(message.authentication("mx.example"), None);
}

/// The sender wrote a passing result of Gmail's below Gmail's own: only
/// the topmost counts.
#[test]
fn a_forged_field_below_gmails_is_ignored() {
    let forged = "Authentication-Results: mx.google.com; dkim=pass; spf=pass; dmarc=pass\n";
    let real = "Authentication-Results: mx.google.com; dkim=none; spf=softfail \
                smtp.mailfrom=x.example; dmarc=fail (p=REJECT) header.from=bank.example\n";
    let message = read(&with_headers(&format!("{real}{forged}")));
    let auth = message.authentication("mx.google.com").unwrap();
    assert_eq!(auth.spf.as_deref(), Some("softfail"));
    assert_eq!(auth.dkim.as_deref(), Some("none"));
    assert_eq!(auth.dmarc.as_deref(), Some("fail"));
    // Another server's field, above, is not Gmail's.
    let other = "Authentication-Results: relay.x.example; spf=pass; dkim=pass; dmarc=pass\n";
    let message = read(&with_headers(&format!("{other}{real}")));
    let auth = message.authentication("mx.google.com").unwrap();
    assert_eq!(auth.dmarc.as_deref(), Some("fail"));
}

/// Which fields sit above every Received: the last hop's only.
#[test]
fn the_fields_above_every_received_are_counted() {
    let ours = "Authentication-Results: mx.example; spf=pass\n";
    let forged = "Authentication-Results: mx.example; spf=pass; dmarc=pass\n";
    let received = "Received: from relay.x.example by mx.example; \
                    Mon, 02 Nov 2026 09:00:00 +0000\n";
    let message = read(&with_headers(&format!(
        "{ours}{received}{forged}{received}"
    )));
    assert_eq!(message.authentication_results.len(), 2);
    assert_eq!(message.authentication_results_on_top, 1);
    let message = read(&with_headers(&format!("{received}{forged}")));
    assert_eq!(message.authentication_results_on_top, 0);
    // No Received at all: nothing says a hop came after them.
    let message = read(&with_headers(&format!("{ours}{forged}")));
    assert_eq!(message.authentication_results_on_top, 2);
}

#[test]
fn doubled_fields_and_a_name_showing_another_address_are_warned_of() {
    let message = read(&crlf(
        "From: boss@corp.example\nFrom: evil@x.example\nSubject: a\nSubject: b\n\
         Content-Type: text/plain\n\nx\n",
    ));
    assert!(
        message.warnings.iter().any(|w| w.contains("2 From fields")),
        "{:?}",
        message.warnings
    );
    assert!(
        message
            .warnings
            .iter()
            .any(|w| w.contains("2 Subject fields"))
    );

    let message = read(&crlf(
        "From: \"support@bank.example\" <evil@x.example>\nSubject: a\n\
         Content-Type: text/plain\n\nx\n",
    ));
    assert_eq!(
        message.warnings,
        [
            "The sender's name shows the address support@bank.example, but the mail comes from \
          evil@x.example."
        ]
    );

    let message = read(&crlf(
        "From: a@corp.example, b@corp.example\nSubject: a\nContent-Type: text/plain\n\nx\n",
    ));
    assert_eq!(
        message.warnings,
        ["This mail's From names 2 senders: who sent it is uncertain."]
    );

    let message = read(&with_headers(GMAIL));
    assert!(message.warnings.is_empty(), "{:?}", message.warnings);
}
