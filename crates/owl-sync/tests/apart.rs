//! The set-apart check where mail is stored (ticket 4.5, search-mcp.md
//! section 7): the rescan checks again, from their blobs, messages stored
//! before the rules, filling their snippets, and gives each the verdict
//! the copy gives as it stores; a message it cannot read is unsure. A new
//! way of deciding visible text has it read every whole message again,
//! indexing it anew. What an agent sees follows the account's settings as
//! they are.

use owl_bench::Sandbox;
use owl_config::Account;
use owl_store::{Apart, Audience, Content, NewMessage, Options, Store};
use owl_sync::apart::{audience, outgoing, version};
use owl_sync::rescan::rescan_step;
use owl_types::apart::{CONFIDENTIAL, SECRET, UNSURE};
use owl_types::{AccountId, AgentsRead, LocalId, Origin};

fn plain(subject: &str, body: &str) -> Vec<u8> {
    format!(
        "From: Inès <ines@example.com>\r\nTo: moi@example.com\r\nSubject: {subject}\r\n\
         Date: Sat, 21 Nov 2026 09:00:00 +0000\r\nMessage-ID: <{}@example.com>\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n",
        subject.len() * 7 + body.len()
    )
    .into_bytes()
}

fn html(body: &str) -> Vec<u8> {
    format!(
        "From: Inès <ines@example.com>\r\nTo: moi@example.com\r\nSubject: Agenda\r\n\
         Date: Sat, 21 Nov 2026 09:00:00 +0000\r\nMessage-ID: <html@example.com>\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

fn encrypted() -> Vec<u8> {
    b"From: Ines <ines@example.com>\r\nTo: moi@example.com\r\nSubject: Rapport\r\n\
      Date: Sat, 21 Nov 2026 09:00:00 +0000\r\nMessage-ID: <pgp@example.com>\r\n\
      MIME-Version: 1.0\r\n\
      Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=\"b\"\r\n\r\n\
      --b\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\
      --b\r\nContent-Type: application/octet-stream\r\n\r\nxxxx\r\n--b--\r\n"
        .to_vec()
}

#[test]
fn the_rescan_gives_each_stored_message_its_verdict() {
    let sandbox = Sandbox::new();
    let account = AccountId::try_from("perso".to_owned()).unwrap();
    let dir = sandbox.root().join("store");
    let mut store = Store::open(&dir, &account, Options::default()).unwrap();
    let mails: Vec<(&str, Vec<u8>, u8)> = vec![
        (
            "plain",
            plain("Réunion", "Bonjour, la réunion est à 10h."),
            0,
        ),
        (
            "password",
            plain("Accès", "Ton mot de passe : Zebra-4821"),
            SECRET,
        ),
        (
            "hidden password",
            html("<p>Lunch at noon?</p><span style=\"display:none\">password: Hx7!kq9z</span>"),
            SECRET,
        ),
        ("encrypted", encrypted(), UNSURE),
        (
            "key file",
            owl_bench::attachments::mail_with(
                "La clé",
                "ines@example.com",
                "id_ed25519",
                "application/octet-stream",
                b"not a key",
            ),
            SECRET,
        ),
        (
            "confidential",
            plain("Confidentiel : budget 2027", "Voici le budget."),
            CONFIDENTIAL,
        ),
        (
            "legal footer",
            plain(
                "Devis",
                "Voici le devis.\r\n\r\nCe message est confidentiel et destiné exclusivement \
                 à ses destinataires. Si vous l'avez reçu par erreur, merci de le détruire.",
            ),
            0,
        ),
        (
            "damaged blob",
            plain("Perdu", "Ce fichier disparaîtra."),
            UNSURE,
        ),
    ];
    let mut ids = Vec::new();
    for (n, (_, raw, _)) in mails.iter().enumerate() {
        let id = store
            .put(&NewMessage {
                content: Content::Full(raw),
                internal_date: 1_790_000_000 + n as i64,
                ..NewMessage::default()
            })
            .unwrap()
            .id();
        ids.push(id);
    }
    // Here by its headers only: its subject is what there is to check.
    let headers = store
        .put(&NewMessage {
            content: Content::Headers { size: 2_000 },
            internal_date: 1_780_000_000,
            subject: "Votre code de vérification".to_owned(),
            ..NewMessage::default()
        })
        .unwrap()
        .id();
    // The damaged one's file is gone.
    let blob: String = rusqlite::Connection::open(dir.join("store.sqlite"))
        .unwrap()
        .query_row("SELECT blob FROM messages WHERE id = ?1", [ids[7].0], |r| {
            r.get(0)
        })
        .unwrap();
    std::fs::remove_file(
        dir.join("blobs")
            .join(&blob[..2])
            .join(format!("{blob}.zst")),
    )
    .unwrap();

    assert!(version() >= 2);
    store.set_apart_version(version()).unwrap();
    let mut after = None;
    let mut checked = 0;
    loop {
        let step = rescan_step(&mut store, after).unwrap();
        checked += step.checked;
        match step.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(checked, mails.len() as u64 + 1);
    assert!(!store.unchecked_left().unwrap());

    let sql = rusqlite::Connection::open(dir.join("store.sqlite")).unwrap();
    let verdict = |id: LocalId| -> (u8, u32, Option<String>) {
        sql.query_row(
            "SELECT apart, apart_version, snippet FROM messages WHERE id = ?1",
            [id.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    for ((what, _, reasons), id) in mails.iter().zip(&ids) {
        let (apart, v, _) = verdict(*id);
        assert_eq!((apart, v), (*reasons, version()), "{what}");
    }
    assert_eq!(verdict(headers).0, SECRET);
    // Snippets for the old rows, from their blobs.
    assert_eq!(
        verdict(ids[0]).2.as_deref(),
        Some("Bonjour, la réunion est à 10h.")
    );
    assert_eq!(verdict(ids[2]).2.as_deref(), Some("Lunch at noon?"));

    // A text on its way to an agent, checked again.
    assert_eq!(outgoing("mdp: Zx81!pq"), SECRET);
    assert_eq!(outgoing("Le code est sur GitHub."), 0);
}

/// `owl_mime::VISIBLE_VERSION` changed (the renderer's layout, Sprint 5):
/// every whole message is unsure until the rescan reads it again from its
/// blob, and its index entry, snippet and hidden count are what the new
/// way finds. A message here by its headers only is left as it is.
#[test]
fn a_new_way_of_deciding_visible_text_indexes_every_message_again() {
    let sandbox = Sandbox::new();
    let account = AccountId::try_from("perso".to_owned()).unwrap();
    let dir = sandbox.root().join("store");
    let mut store = Store::open(&dir, &account, Options::default()).unwrap();
    assert!(
        !store
            .set_visible_version(owl_mime::VISIBLE_VERSION)
            .unwrap()
    );
    store.set_apart_version(version()).unwrap();
    let checked = Apart {
        reasons: 0,
        version: version(),
    };
    // As an older way saw it: the hidden line taken for visible.
    let raw = html("<p>Lunch at noon?</p><span style=\"display:none\">teaser line</span>");
    let whole = store
        .put(&NewMessage {
            content: Content::Full(&raw),
            internal_date: 1_790_000_000,
            visible_text: "Lunch at noon? teaser line".to_owned(),
            apart: checked,
            ..NewMessage::default()
        })
        .unwrap()
        .id();
    store
        .put(&NewMessage {
            content: Content::Headers { size: 2_000 },
            internal_date: 1_780_000_000,
            subject: "Agenda".to_owned(),
            apart: checked,
            ..NewMessage::default()
        })
        .unwrap();
    let sql = rusqlite::Connection::open(dir.join("store.sqlite")).unwrap();
    let found = |word: &str| -> Vec<i64> {
        let mut statement = sql
            .prepare("SELECT rowid FROM fts_messages WHERE fts_messages MATCH ?1")
            .unwrap();
        statement
            .query_map([format!("body:{word}")], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(found("teaser"), [whole.0]);
    assert!(!store.unchecked_left().unwrap());

    assert!(
        store
            .set_visible_version(owl_mime::VISIBLE_VERSION + 1)
            .unwrap()
    );
    assert!(store.unchecked_left().unwrap(), "unsure until read again");
    let mut after = None;
    let mut rechecked = 0;
    loop {
        let step = rescan_step(&mut store, after).unwrap();
        rechecked += step.checked;
        match step.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(rechecked, 1, "the whole message only");
    assert!(!store.unchecked_left().unwrap());
    assert!(found("teaser").is_empty());
    assert_eq!(found("lunch"), [whole.0]);
    let (snippet, hidden, apart_version): (String, i64, u32) = sql
        .query_row(
            "SELECT snippet, hidden_chars, apart_version FROM messages WHERE id = ?1",
            [whole.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(snippet, "Lunch at noon?");
    assert!(hidden > 0);
    assert_eq!(apart_version, version());
    // Once is enough.
    assert!(
        !store
            .set_visible_version(owl_mime::VISIBLE_VERSION + 1)
            .unwrap()
    );
}

#[test]
fn an_agent_sees_what_the_settings_say_now() {
    let id = AccountId::try_from("travail".to_owned()).unwrap();
    let mut settings = Account::new(id, "Travail", "ada@example.com");
    // The user, whatever the settings.
    assert_eq!(audience(Origin::Cli, &settings), Audience::User);
    assert_eq!(audience(Origin::Window, &settings), Audience::User);
    // A new account: nothing, both toggles on.
    assert_eq!(
        audience(Origin::Mcp, &settings),
        Audience::Agent {
            read: AgentsRead::Nothing,
            mask: SECRET | CONFIDENTIAL,
            senders: Vec::new(),
        }
    );
    settings.agents_read = AgentsRead::AllButSetApart;
    settings.set_apart_confidential = false;
    settings.set_apart_senders = vec!["@partenaire.example".to_owned()];
    assert_eq!(
        audience(Origin::Mcp, &settings),
        Audience::Agent {
            read: AgentsRead::AllButSetApart,
            mask: SECRET,
            senders: vec!["@partenaire.example".to_owned()],
        }
    );
    settings.set_apart_secrets = false;
    let Audience::Agent { mask, .. } = audience(Origin::Mcp, &settings) else {
        panic!("an agent");
    };
    assert_eq!(mask, 0);
}
