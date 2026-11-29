//! Drafts on the Gmail test account (writing.md sections 4 and 14,
//! richer-writing.md section 4; #110, #104, #152), run on purpose only, as
//! the rest of `gmail::`: each version built by `owl-compose` and recorded
//! as the daemon's upload does, then sent by the sender and read back from
//! a second connection. A formatted version read back from Drafts; a
//! version replaced, the one before in the Trash; the test label the phone
//! gave a version carried to the one kept (the bench's Gmail layer could
//! not try it); the phone's own version raising the conflict, answered
//! "Garder la mienne"; Supprimer. Each ends with the wire's counts free of
//! `EXPUNGE` and `CLOSE`, nothing refused.
//!
//! The drafts are addressed to the test account itself and never sent.
//! Nothing here prints the address or a token.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use owl_bench::TEST_LABEL;
use owl_compose::rich::{Formats, Marks, Pos};
use owl_compose::{Mailbox, Stamp};
use owl_imap::{Fetched, Item, Role};
use owl_store::{DraftFields, Keep, NewDraft, Pace, Person, Who};
use owl_sync::Storage;
use owl_types::{DraftId, DraftMode, DraftState};

use super::gestures::Account;
use super::{phone, wire_of};
use crate::sending::user_rights;

/// A subject no other mail of the account has.
fn subject() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("hocus-owl draft test {now}")
}

fn fields(address: &str, subject: &str, text: &str) -> DraftFields {
    DraftFields {
        to: vec![Person {
            name: None,
            address: address.to_owned(),
        }],
        subject: subject.to_owned(),
        text: text.to_owned(),
        ..DraftFields::default()
    }
}

async fn new_draft(account: &Account, subject: &str, text: &str) -> DraftId {
    let me = Person {
        name: None,
        address: account.address.clone(),
    };
    let fields = fields(&account.address, subject, text);
    account
        .storage
        .run(move |s| {
            s.create_draft(
                &Who::user(),
                &NewDraft {
                    mode: DraftMode::New,
                    conversation: None,
                    answered: None,
                    from: me,
                    fields,
                    in_reply_to: None,
                    references: Vec::new(),
                },
                &user_rights(),
                &mut Pace::new(),
                Instant::now(),
            )
        })
        .await
        .unwrap()
        .unwrap()
        .draft
}

async fn save(account: &Account, draft: DraftId, subject: &str, text: &str) {
    let fields = fields(&account.address, subject, text);
    account
        .storage
        .run(move |s| s.save_draft(draft, &fields))
        .await
        .unwrap()
        .unwrap();
}

/// The daemon's upload: a version built by `owl-compose` (its first word
/// bold when `bold`), recorded with its marker; its Message-ID.
async fn upload(
    account: &Account,
    draft: DraftId,
    subject: &str,
    text: &str,
    bold: bool,
    previous: Option<&str>,
) -> String {
    let me = Mailbox::new(None, &account.address);
    let formats = bold.then(|| {
        let mut f = Formats::plain(1);
        let end = text.find(' ').unwrap_or(text.len());
        f.apply(
            Pos { line: 0, col: 0 },
            Pos { line: 0, col: end },
            &[text.len()],
            |m| Marks { bold: true, ..m },
        );
        f
    });
    let composed = owl_compose::Draft {
        from: me.clone(),
        to: vec![me.clone()],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: subject.to_owned(),
        text: text.to_owned(),
        formats,
        signature: None,
        quote: None,
        in_reply_to: None,
        references: previous.iter().map(|p| (*p).to_owned()).collect(),
        attachments: Vec::new(),
        inline: Vec::new(),
        lang: owl_words::Lang::French,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let stamp = Stamp {
        message_id: owl_compose::new_message_id(&me).unwrap(),
        date: owl_compose::local_date(now).unwrap(),
    };
    let bytes = owl_compose::build_draft(&composed, &stamp).unwrap();
    let id = stamp.message_id.clone();
    account
        .storage
        .run(move |s| s.record_version(&Who::user(), draft, &id, &bytes, 1))
        .await
        .unwrap()
        .unwrap();
    stamp.message_id
}

async fn state_of(account: &Account, draft: DraftId) -> owl_store::Draft {
    account
        .storage
        .run(move |s| s.draft(draft))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

/// Where `message_id` is on Gmail: the copies found in `role`'s mailbox
/// by `rfc822msgid:`, with their labels, flags and, with `whole`, bytes.
async fn found_in(account: &Account, role: Role, message_id: &str, whole: bool) -> Vec<Fetched> {
    let mut session = account.reading().await;
    let wire = wire_of(&mut session, role).await;
    session.examine(&wire).await.expect("EXAMINE");
    let uids = session
        .uid_search(&format!("X-GM-RAW \"rfc822msgid:{message_id}\""))
        .await
        .expect("X-GM-RAW");
    let mut fetched = Vec::new();
    if !uids.is_empty() {
        let set = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let mut items = vec![Item::GmLabels, Item::Flags];
        if whole {
            items.push(Item::Message);
        }
        fetched = session.uid_fetch(&set, &items, None).await.expect("FETCH");
    }
    session.unselect().await.expect("UNSELECT");
    let _ = session.logout().await;
    fetched
}

/// What `status --wire` says of the product's sessions: no `EXPUNGE` in
/// any form, no `CLOSE`, nothing the guards refused.
fn assert_clean(account: &Account) {
    let counts = account.wire.counts();
    println!("the wire: {:?}", counts.sent);
    assert!(
        counts
            .sent
            .keys()
            .all(|verb| !verb.contains("EXPUNGE") && verb != "CLOSE"),
        "{:?}",
        counts.sent
    );
    assert!(counts.refused.is_empty(), "{:?}", counts.refused);
}

/// A formatted version uploaded and read back with its bold; replaced, the
/// one before in the Trash and its test label carried to the new one;
/// Supprimer: Drafts left without it.
#[tokio::test(flavor = "current_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_formatted_draft_replaced_keeps_its_label_then_is_discarded() {
    let account = Account::copied().await;
    let subject = subject();
    let text = "Bonjour, un brouillon de test.";
    let draft = new_draft(&account, &subject, text).await;
    let v1 = upload(&account, draft, &subject, text, true, None).await;
    account.send(None).await;

    // The formatted round trip: the version as Gmail keeps it.
    let in_drafts = found_in(&account, Role::Drafts, &v1, true).await;
    assert_eq!(in_drafts.len(), 1, "v1 in Drafts");
    let bytes = in_drafts[0].message.clone().expect("its bytes");
    let message = mail_parser::MessageParser::default()
        .parse(&bytes[..])
        .expect("a message");
    let html = message.body_html(0).expect("an HTML part").into_owned();
    assert!(
        html.contains("<b>Bonjour,</b>") || html.contains("<strong>Bonjour,</strong>"),
        "{html}"
    );
    let plain = message.body_text(0).expect("a plain part").into_owned();
    assert!(plain.contains(text), "{plain}");

    // The phone labels v1; a new version replaces it.
    let mut phone = phone(&account.address, &account.all_mail).await;
    phone.label(&v1).await;
    phone.logout().await;
    let text2 = "Bonjour, la suite du brouillon.";
    save(&account, draft, &subject, text2).await;
    let v2 = upload(&account, draft, &subject, text2, false, Some(&v1)).await;
    account.send(None).await;
    assert!(
        found_in(&account, Role::Drafts, &v1, false)
            .await
            .is_empty()
    );
    assert_eq!(found_in(&account, Role::Trash, &v1, false).await.len(), 1);
    let kept = found_in(&account, Role::Drafts, &v2, false).await;
    assert_eq!(kept.len(), 1, "v2 in Drafts");
    let labels = kept[0].gm_labels.clone().unwrap_or_default();
    println!("the kept version's labels: {labels:?}");
    assert!(labels.iter().any(|l| l == TEST_LABEL), "{labels:?}");

    // Supprimer.
    account
        .storage
        .run(move |s| s.discard_draft(&Who::user(), draft, &user_rights()))
        .await
        .unwrap()
        .unwrap();
    account.send(None).await;
    assert!(
        found_in(&account, Role::Drafts, &v2, false)
            .await
            .is_empty()
    );
    assert_eq!(found_in(&account, Role::Trash, &v2, false).await.len(), 1);
    assert_clean(&account);
}

/// SYNC-13, S16: the phone replaces the version while it changed here: the
/// next upload raises the conflict and appends nothing; "Garder la mienne"
/// uploads ours and moves the phone's to the Trash.
#[tokio::test(flavor = "current_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn the_phone_s_version_raises_the_conflict_and_mine_is_kept() {
    let account = Account::copied().await;
    let subject = subject();
    let draft = new_draft(&account, &subject, "début").await;
    let v1 = upload(&account, draft, &subject, "début", false, None).await;
    account.send(None).await;

    // The phone's version, in the same conversation, the first to the
    // Trash, as Gmail's app does.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let theirs = format!("phone.{now}@example.com");
    let date = chrono::Utc::now().to_rfc2822();
    let phone_version = format!(
        "From: <{a}>\r\nTo: <{a}>\r\nSubject: {subject}\r\nDate: {date}\r\n\
         Message-ID: <{theirs}>\r\nReferences: <{v1}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nÉcrit sur le téléphone\r\n",
        a = account.address
    );
    let mut session = account.reading().await;
    let drafts = wire_of(&mut session, Role::Drafts).await;
    let trash = wire_of(&mut session, Role::Trash).await;
    let _ = session.logout().await;
    let mut phone = phone(&account.address, &account.all_mail).await;
    phone
        .append_to(&drafts, "(\\Draft) ", phone_version.as_bytes())
        .await;
    phone.move_to(&drafts, &v1, &trash).await;
    phone.logout().await;
    save(&account, draft, &subject, "Écrit ici, hors ligne").await;

    let v2 = upload(
        &account,
        draft,
        &subject,
        "Écrit ici, hors ligne",
        false,
        Some(&v1),
    )
    .await;
    account.send(None).await;
    assert!(
        found_in(&account, Role::Drafts, &v2, false)
            .await
            .is_empty()
    );
    let raised = state_of(&account, draft).await;
    assert_eq!(raised.state, DraftState::Conflict);

    account
        .storage
        .run(move |s| s.resolve_conflict(draft, Keep::Mine))
        .await
        .unwrap()
        .unwrap();
    let v3 = upload(
        &account,
        draft,
        &subject,
        "Écrit ici, hors ligne",
        false,
        Some(&theirs),
    )
    .await;
    account.send(None).await;
    assert_eq!(found_in(&account, Role::Drafts, &v3, false).await.len(), 1);
    assert!(
        found_in(&account, Role::Drafts, &theirs, false)
            .await
            .is_empty()
    );
    assert_eq!(
        found_in(&account, Role::Trash, &theirs, false).await.len(),
        1
    );

    // Left as the other tests leave theirs: in the Trash.
    account
        .storage
        .run(move |s| s.discard_draft(&Who::user(), draft, &user_rights()))
        .await
        .unwrap()
        .unwrap();
    account.send(None).await;
    assert!(
        found_in(&account, Role::Drafts, &v3, false)
            .await
            .is_empty()
    );
    assert_clean(&account);
}
