//! Every fact against its fixtures (`fixtures/`, French and English): the
//! mail that trips it and its near misses, each fixture's whole facts
//! said here.

use std::collections::BTreeSet;
use std::path::Path;

use owl_facts::{Account, Auth, Deception, Facts, Fold, Server, Unsubscribe};
use owl_mime::Parsed;

/// Ada's account, on her own domain's IMAP server.
fn imap() -> Account {
    Account {
        address: "ada@colibri.example".to_owned(),
        server: Server::Imap {
            host: "imap.colibri.example".to_owned(),
        },
    }
}

/// The same address, hosted by Gmail (a Workspace account).
fn gmail() -> Account {
    Account {
        address: "ada@colibri.example".to_owned(),
        server: Server::Gmail,
    }
}

fn fixtures_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures"))
}

fn parse(raw: &[u8]) -> owl_mime::Message {
    let crlf = String::from_utf8_lossy(raw)
        .replace("\r\n", "\n")
        .replace('\n', "\r\n");
    match owl_mime::parse(crlf.as_bytes(), 1_790_000_000) {
        Parsed::Read(message) => *message,
        Parsed::Failed => panic!("the fixture does not parse"),
    }
}

fn facts_of(file: &str, account: &Account) -> Facts {
    let raw = std::fs::read(fixtures_dir().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    owl_facts::of_message(&parse(&raw), account)
}

fn fold(source: &str, title: &str) -> Option<Fold> {
    Some(Fold {
        source: source.to_owned(),
        title: title.to_owned(),
    })
}

fn deception(text: &str, target: &str) -> Deception {
    Deception {
        text_domain: text.to_owned(),
        target_domain: target.to_owned(),
    }
}

/// Each fixture, the account it is read in, and all it must give.
fn cases() -> Vec<(&'static str, Account, Facts)> {
    let direct = Facts {
        direct: true,
        ..Facts::default()
    };
    let automated = |fold: Option<Fold>| Facts {
        automated: true,
        fold,
        ..Facts::default()
    };
    let auth = |column: &str| Facts {
        direct: true,
        auth: Some(Auth::from_column(column)),
        ..Facts::default()
    };
    vec![
        // Direct: a person, you in To (case aside); near misses: you in Cc
        // only, you the sender.
        ("direct-to.fr.eml", imap(), direct.clone()),
        ("direct-to.en.eml", imap(), direct.clone()),
        ("direct-cc.en.eml", imap(), Facts::default()),
        ("direct-from-me.fr.eml", imap(), Facts::default()),
        // Automated, each by one header, and its fold: a list's id and
        // phrase; a list without a phrase, titled by its sender's name; a
        // sender's address, titled by its name, else itself.
        (
            "automated-newsletter.fr.eml",
            imap(),
            Facts {
                unsubscribe: Unsubscribe::Page {
                    uri: "https://colibri-livraisons.example/desinscription?u=42".to_owned(),
                },
                ..automated(fold(
                    "lettre.colibri-livraisons.example",
                    "Lettre de Colibri",
                ))
            },
        ),
        (
            "fold-list-sender.en.eml",
            imap(),
            automated(fold("compilers.lists.example", "Grace Hopper")),
        ),
        (
            "automated-noreply.en.eml",
            imap(),
            automated(fold("no-reply@billing.acme.example", "Acme Billing")),
        ),
        (
            "automated-noreply.fr.eml",
            imap(),
            automated(fold(
                "ne-pas-repondre@factures.energie.example",
                "ne-pas-repondre@factures.energie.example",
            )),
        ),
        (
            "automated-absence.fr.eml",
            imap(),
            automated(fold("leo.bernard@atelier.example", "Léo Bernard")),
        ),
        (
            "automated-precedence.en.eml",
            imap(),
            automated(fold("club@garden.example", "Garden Club")),
        ),
        // Near misses: a person whose address holds "reply"; Auto-Submitted
        // `no` and another Precedence.
        ("automated-near-reply.en.eml", imap(), direct.clone()),
        ("automated-near-no.fr.eml", imap(), direct.clone()),
        // Authentication: the server's own field, a forged one under it
        // ignored, whichever way it lies; off Gmail, the field naming the
        // IMAP server's domain above every Received, another server's
        // ignored.
        (
            "auth-forged-below.en.eml",
            gmail(),
            auth("spf=softfail dkim=none dmarc=fail"),
        ),
        (
            "auth-forged-below.fr.eml",
            gmail(),
            auth("spf=pass dkim=pass dmarc=pass"),
        ),
        (
            "auth-imap-server.fr.eml",
            imap(),
            auth("spf=fail dkim=none dmarc=fail"),
        ),
        ("auth-another-server.en.eml", imap(), direct.clone()),
        // Off Gmail, a field naming the server's domain under a Received
        // was written before the last hop: the sender's, ignored.
        ("auth-forged-under-received.en.eml", imap(), direct.clone()),
        // On Gmail, a field of the IMAP server's domain is not Gmail's.
        ("auth-imap-server.fr.eml", gmail(), direct.clone()),
        // Deceptive links: a web address, an e-mail address; near misses:
        // a tracking redirector, another host of the same domain.
        (
            "deceptive-url.fr.eml",
            imap(),
            Facts {
                deceptive_links: vec![deception("colibri-livraisons.example", "example.ru")],
                ..direct.clone()
            },
        ),
        (
            "deceptive-address.en.eml",
            imap(),
            Facts {
                deceptive_links: vec![deception("bank.example", "evil.example")],
                ..direct.clone()
            },
        ),
        ("deceptive-near-redirector.en.eml", imap(), direct.clone()),
        ("deceptive-near-same-domain.fr.eml", imap(), direct.clone()),
        // Both checks fail: suspect, never direct though written to you;
        // near misses, one check alone (auth-forged-below, deceptive-url
        // above) stay direct.
        (
            "direct-suspect.fr.eml",
            gmail(),
            Facts {
                direct: false,
                auth: Some(Auth::from_column("spf=fail dkim=fail dmarc=fail")),
                deceptive_links: vec![deception("colibri-livraisons.example", "example.ru")],
                ..Facts::default()
            },
        ),
        (
            "direct-suspect.en.eml",
            gmail(),
            Facts {
                direct: false,
                auth: Some(Auth::from_column("spf=softfail dkim=none dmarc=fail")),
                deceptive_links: vec![deception("bank.example", "evil.example")],
                ..Facts::default()
            },
        ),
    ]
}

#[test]
fn each_fixture_gives_its_facts() {
    for (file, account, expected) in cases() {
        assert_eq!(facts_of(file, &account), expected, "{file}");
    }
}

#[test]
fn every_fixture_is_a_case_and_each_fact_has_both_languages() {
    let cases = cases();
    let named: BTreeSet<&str> = cases.iter().map(|(file, _, _)| *file).collect();
    for entry in std::fs::read_dir(fixtures_dir()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            name == "SOURCE" || named.contains(name.as_str()),
            "fixtures/{name} is no case"
        );
    }
    for fact in ["direct", "automated", "auth", "deceptive"] {
        for lang in ["fr", "en"] {
            assert!(
                named
                    .iter()
                    .any(|f| f.starts_with(fact) && f.ends_with(&format!(".{lang}.eml"))),
                "{fact} has no {lang} fixture"
            );
        }
    }
}

/// Gmail's dots rule (spike 12): the account typed with dots is you, in
/// To and as the sender. Written here, the rule being Gmail's own domain's.
#[test]
fn yourself_by_the_dots_rule() {
    let account = Account {
        address: "_A.D.A@gmail.com".to_owned(),
        server: Server::Gmail,
    };
    let mail = |from: &str, to: &str| {
        parse(
            format!(
                "From: {from}\nTo: {to}\nSubject: Hello\nMIME-Version: 1.0\n\
                 Content-Type: text/plain\n\nHello\n"
            )
            .as_bytes(),
        )
    };
    let to_you = mail("Grace <grace@navy.example>", "_ada@gmail.com");
    assert!(owl_facts::of_message(&to_you, &account).direct);
    let from_you = mail("Ada <_a.da@gmail.com>", "_ada@gmail.com");
    assert!(!owl_facts::of_message(&from_you, &account).direct);
    // Elsewhere, a dot makes another mailbox.
    let other = Account {
        address: "a.da@colibri.example".to_owned(),
        server: Server::Gmail,
    };
    let to_ada = mail("Grace <grace@navy.example>", "ada@colibri.example");
    assert!(!owl_facts::of_message(&to_ada, &other).direct);
}

/// What a header-only message allows: its headers' facts, no links, no
/// results (phase 1 does not fetch them).
#[test]
fn a_header_only_message_gets_what_its_headers_allow() {
    let raw = std::fs::read(fixtures_dir().join("automated-newsletter.fr.eml")).unwrap();
    let text = String::from_utf8(raw).unwrap();
    let head = &text[..text.find("\n\n").unwrap() + 2];
    let facts = owl_facts::of_message(&parse(head.as_bytes()), &imap());
    assert_eq!(facts, facts_of("automated-newsletter.fr.eml", &imap()));
    let raw = std::fs::read(fixtures_dir().join("deceptive-url.fr.eml")).unwrap();
    let text = String::from_utf8(raw).unwrap();
    let head = &text[..text.find("\n\n").unwrap() + 2];
    let facts = owl_facts::of_message(&parse(head.as_bytes()), &imap());
    assert!(facts.deceptive_links.is_empty());
    assert!(facts.direct);
}

#[test]
fn suspect_needs_both_checks() {
    let failing = facts_of("auth-forged-below.en.eml", &gmail());
    let deceptive = facts_of("deceptive-url.fr.eml", &imap());
    assert!(!failing.suspect());
    assert!(!deceptive.suspect());
    let both = Facts {
        deceptive_links: deceptive.deceptive_links,
        ..failing
    };
    assert!(both.suspect());
}
