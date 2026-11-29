//! Drafts on the server (writing.md sections 4 and 14; #110), on the
//! bench's Dovecot, plain or through the proxy's Gmail layer: each upload
//! leaves one draft of ours in Drafts and the replaced ones in the Trash,
//! with no `\Deleted`, `EXPUNGE` nor `CLOSE` anywhere (SYNC-12, CONT-37);
//! an `APPEND` whose answer was lost is found by its marker, never sent
//! twice (SYNC-14); the phone's version taken, or the conflict raised and
//! answered three ways (SYNC-13, S16); Supprimer and its undo; a server
//! without MOVE keeps drafts here.

use std::time::Instant;

use owl_bench::{Command, Sandbox};
use owl_store::{DraftFields, Keep, NewDraft, Pace, Person, RecordId, RecordState, UndoneHow, Who};
use owl_sync::Storage;
use owl_types::{DraftId, DraftMode, DraftState};

use crate::sending::{Kind, Lot, changing, user_rights};

const ME: &str = "_moi@example.com";

/// No `\Deleted`, no `EXPUNGE` of any kind, no `CLOSE`.
fn nothing_deleted(commands: &[Command]) {
    for c in commands {
        assert!(
            !matches!(c.verb.as_str(), "EXPUNGE" | "UID EXPUNGE" | "CLOSE"),
            "{}",
            c.line
        );
        assert!(
            !c.line.to_ascii_uppercase().contains("\\DELETED"),
            "{}",
            c.line
        );
    }
}

fn fields(text: &str) -> DraftFields {
    DraftFields {
        to: vec![Person {
            name: Some("Jean".to_owned()),
            address: "jean@example.com".to_owned(),
        }],
        subject: "Compte rendu".to_owned(),
        text: text.to_owned(),
        ..DraftFields::default()
    }
}

/// A version's bytes, as `owl-compose` builds them: its own Message-ID,
/// the previous version named by `References`.
fn version(id: &str, previous: Option<&str>, text: &str) -> Vec<u8> {
    let references = previous
        .map(|p| format!("References: <{p}>\r\n"))
        .unwrap_or_default();
    format!(
        "From: Moi <{ME}>\r\nTo: Jean <jean@example.com>\r\nSubject: Compte rendu\r\n\
         Date: Fri, 27 Nov 2026 10:00:00 +0100\r\nMessage-ID: <{id}>\r\n{references}\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n"
    )
    .into_bytes()
}

async fn new_draft(lot: &Lot<'_>, text: &str) -> DraftId {
    let fields = fields(text);
    lot.storage
        .run(move |s| {
            s.create_draft(
                &Who::user(),
                &NewDraft {
                    mode: DraftMode::New,
                    conversation: None,
                    answered: None,
                    from: Person {
                        name: Some("Moi".to_owned()),
                        address: ME.to_owned(),
                    },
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

async fn save(lot: &Lot<'_>, draft: DraftId, text: &str) {
    let fields = fields(text);
    lot.storage
        .run(move |s| s.save_draft(draft, &fields))
        .await
        .unwrap()
        .unwrap();
}

/// The daemon's upload: a version built, recorded with its marker.
async fn upload(lot: &Lot<'_>, draft: DraftId, id: &str, previous: Option<&str>) -> RecordId {
    let bytes = version(id, previous, "texte");
    let id = id.to_owned();
    lot.storage
        .run(move |s| s.record_version(&Who::user(), draft, &id, &bytes, 1))
        .await
        .unwrap()
        .unwrap()
        .0
        .record
}

async fn state_of(lot: &Lot<'_>, draft: DraftId) -> owl_store::Draft {
    lot.storage
        .run(move |s| s.draft(draft))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

fn appends(commands: &[Command]) -> usize {
    changing(commands)
        .iter()
        .filter(|c| c.starts_with("APPEND "))
        .count()
}

/// SYNC-12, CONT-37: ten saves, each uploaded: at every point Drafts
/// holds one of ours, the Trash the replaced ones; after the send's end,
/// none in Drafts.
async fn ten_saves(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    let mut previous: Option<String> = None;
    for n in 1..=10 {
        save(&lot, draft, &format!("version {n}")).await;
        let id = format!("v{n}.draft@example.com");
        let record = upload(&lot, draft, &id, previous.as_deref()).await;
        lot.sent().await;
        assert_eq!(lot.record_of(record).await.state, RecordState::Done);
        assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1, "after {n}");
        assert_eq!(lot.bench.dovecot.uids("Trash").len(), n - 1, "after {n}");
        previous = Some(id);
    }
    let kept = state_of(&lot, draft).await;
    assert!(
        kept.base.is_some() && kept.uploaded_at.is_some(),
        "{kept:?}"
    );
    // The send's end: every version still there to the Trash.
    let end = lot
        .storage
        .run(move |s| s.record_sent_draft(draft))
        .await
        .unwrap()
        .unwrap();
    assert!(end.is_some());
    lot.sent().await;
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 10);
    nothing_deleted(&lot.bench.proxy.commands());
}

#[tokio::test]
async fn sync_12_ten_saves_leave_one_draft_on_gmail() {
    ten_saves(Kind::Gmail).await;
}

#[tokio::test]
async fn sync_12_ten_saves_leave_one_draft_on_a_plain_server() {
    ten_saves(Kind::Plain).await;
}

/// SYNC-14: the APPEND done, its answer lost: `checking`, found by its
/// marker, no second APPEND, one draft.
#[tokio::test]
async fn sync_14_an_append_whose_answer_was_lost_is_found_by_its_marker() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    let record = upload(&lot, draft, "v1.cut@example.com", None).await;
    lot.bench.proxy.cut_after_answer("APPEND");
    assert!(lot.send().await.is_err());
    assert_eq!(lot.record_of(record).await.state, RecordState::Checking);
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    let after = lot.commands_since(from);
    assert_eq!(appends(&after), 0, "{:?}", changing(&after));
    assert!(
        after
            .iter()
            .any(|c| c.line.contains("rfc822msgid:<v1.cut@example.com>")),
        "searched by its marker"
    );
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert!(state_of(&lot, draft).await.base.is_some());
}

/// SYNC-14: the APPEND never taken: exactly one more APPEND.
#[tokio::test]
async fn sync_14_an_append_not_taken_goes_once_more() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    let record = upload(&lot, draft, "v1.lost@example.com", None).await;
    lot.bench.proxy.drop_command("APPEND");
    assert!(lot.send().await.is_err());
    assert_eq!(lot.record_of(record).await.state, RecordState::Checking);
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 1);
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
}

/// A draft uploaded once, then replaced by "the phone" (Gmail's web page's
/// way: a new message in its conversation, the old one gone).
async fn replaced_by_the_phone(lot: &Lot<'_>, changed_here: bool) -> DraftId {
    lot.copy().await;
    let draft = new_draft(lot, "début").await;
    upload(lot, draft, "v1.phone@example.com", None).await;
    lot.sent().await;
    let uids = lot.bench.dovecot.uids("Drafts");
    assert_eq!(uids.len(), 1);
    let phone = version(
        "web.phone@example.com",
        Some("v1.phone@example.com"),
        "Écrit sur le téléphone",
    );
    lot.bench
        .proxy
        .gmail_layer()
        .replace_draft(&lot.bench.dovecot, uids[0], &phone);
    if changed_here {
        save(lot, draft, "Écrit ici, hors ligne").await;
    }
    draft
}

/// SYNC-13, S16: unchanged here, the phone's version is taken silently:
/// nothing appended, its text the draft's, the base its own.
#[tokio::test]
async fn sync_13_the_phone_s_version_is_taken_when_nothing_changed_here() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let draft = replaced_by_the_phone(&lot, false).await;
    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v2.phone@example.com",
        Some("v1.phone@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 0);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.fields.text, "Écrit sur le téléphone");
    assert!(!kept.changed_since_base);
    assert_eq!(kept.state, DraftState::Open);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    // The composer says "Repris tel que modifié ailleurs".
    let shown = elsewhere(&lot, draft).await.expect("the version taken");
    assert!(shown.taken);
    assert_eq!(shown.fields.text, "Écrit sur le téléphone");
}

/// The version written elsewhere the composer shows, as the store says.
async fn elsewhere(lot: &Lot<'_>, draft: DraftId) -> Option<owl_store::OtherVersion> {
    lot.storage
        .run(move |s| s.draft_server(draft))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .elsewhere
}

/// SYNC-13, S16: changed here and on the phone: nothing uploaded, the
/// conflict raised with both texts; each answer leaves the right drafts.
async fn conflict(keep: Keep) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let draft = replaced_by_the_phone(&lot, true).await;
    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v2.both@example.com",
        Some("v1.phone@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 0);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.state, DraftState::Conflict);
    assert_eq!(kept.fields.text, "Écrit ici, hors ligne");
    let other = lot
        .storage
        .run(move |s| s.other_version(draft))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(other.1.text, "Écrit sur le téléphone");
    // The conflict sheet's other side.
    let shown = elsewhere(&lot, draft).await.expect("the other side");
    assert!(!shown.taken);
    assert_eq!(shown.fields.text, "Écrit sur le téléphone");

    lot.storage
        .run(move |s| s.resolve_conflict(draft, keep))
        .await
        .unwrap()
        .unwrap();
    let due = lot
        .storage
        .run(|s| s.drafts_due(i64::MAX / 2))
        .await
        .unwrap()
        .unwrap();
    let from = lot.bench.proxy.commands().len();
    if keep != Keep::Theirs {
        assert_eq!(due, [draft]);
        upload(
            &lot,
            draft,
            "v3.both@example.com",
            Some("v1.phone@example.com"),
        )
        .await;
        lot.sent().await;
    } else {
        assert!(due.is_empty(), "{due:?}");
    }
    let after = lot.commands_since(from);
    let drafts = lot.bench.dovecot.uids("Drafts").len();
    let trash = lot.bench.dovecot.uids("Trash").len();
    let kept = state_of(&lot, draft).await;
    match keep {
        // Ours uploaded, the other moved to the Trash.
        Keep::Mine => {
            assert_eq!((appends(&after), drafts, trash), (1, 1, 1));
            assert_eq!(kept.fields.text, "Écrit ici, hors ligne");
            assert_eq!(elsewhere(&lot, draft).await, None);
        }
        // It becomes the draft; nothing sent.
        Keep::Theirs => {
            assert_eq!((appends(&after), drafts, trash), (0, 1, 0));
            assert_eq!(kept.fields.text, "Écrit sur le téléphone");
            assert!(!kept.changed_since_base);
            assert!(elsewhere(&lot, draft).await.is_some_and(|o| o.taken));
        }
        // Ours as a second draft, the other kept.
        Keep::Both => assert_eq!((appends(&after), drafts, trash), (1, 2, 0)),
    }
    nothing_deleted(&lot.bench.proxy.commands());
}

#[tokio::test]
async fn sync_13_a_conflict_answered_keep_mine() {
    conflict(Keep::Mine).await;
}

#[tokio::test]
async fn sync_13_a_conflict_answered_keep_theirs() {
    conflict(Keep::Theirs).await;
}

#[tokio::test]
async fn sync_13_a_conflict_answered_keep_both() {
    conflict(Keep::Both).await;
}

/// Supprimer: the versions to the Trash; Annuler after: the draft back
/// here and uploaded once, as a new draft.
#[tokio::test]
async fn discard_moves_the_draft_to_the_trash_and_its_undo_uploads_it_again() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    upload(&lot, draft, "v1.discard@example.com", None).await;
    lot.sent().await;
    let record = lot
        .storage
        .run(move |s| s.discard_draft(&Who::user(), draft, &user_rights()))
        .await
        .unwrap()
        .unwrap()
        .record;
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);

    let UndoneHow::Reversed(again) = lot.undo().await else {
        panic!("not reversed");
    };
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Closed);
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 1);
    assert_eq!(lot.record_of(again).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    nothing_deleted(&lot.bench.proxy.commands());
}

/// A server without MOVE keeps drafts here: the record ends at once,
/// nothing appended, and no upload is due again.
#[tokio::test]
async fn a_server_without_move_keeps_drafts_here() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::NoMove);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    let record = upload(&lot, draft, "v1.here@example.com", None).await;
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert_eq!(appends(&lot.bench.proxy.commands()), 0);
    let (go, due) = lot
        .storage
        .run(|s| Ok::<_, owl_store::StoreError>((s.server_drafts()?, s.drafts_due(i64::MAX / 2)?)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(go, Some(false));
    assert!(due.is_empty());
}
