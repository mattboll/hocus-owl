//! Drafts on the server (writing.md sections 4 and 14; #110), on the
//! bench's Dovecot, plain or through the proxy's Gmail layer: each upload
//! leaves one draft of ours in Drafts and the replaced ones in the Trash,
//! with no `\Deleted`, `EXPUNGE` nor `CLOSE` anywhere (SYNC-12, CONT-37);
//! an `APPEND` whose answer was lost is found by its marker, never sent
//! twice (SYNC-14), and its copy leaves Drafts though its draft was sent or
//! discarded meanwhile (#236), while a message rewritten elsewhere under its
//! Message-ID is never taken for it nor moved (#279); one answered without
//! Gmail's id is found the
//! same way, its bytes counted at once (#237); the phone's version taken, or the conflict raised and
//! answered three ways (SYNC-13, S16); Supprimer and its undo; a server
//! without MOVE keeps drafts here; Drafts rebuilt on a plain server (a new
//! UIDVALIDITY, SYNC-02): the message that took a version's UID is never
//! moved (#273).

use std::time::Instant;

use owl_bench::{Command, Sandbox};
use owl_store::{DraftFields, Keep, NewDraft, Pace, Person, RecordId, RecordState, UndoneHow, Who};
use owl_sync::Storage;
use owl_types::{DraftId, DraftMode, DraftState};

use crate::sending::{Kind, Lot, changing, killed_after, user_rights};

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

/// #237: the APPEND answered, and Gmail does not say its id for the
/// version: "to verify", not refused (its draft would be due again, and
/// appended again), and its bytes in the day's count at once. The next
/// connection finds it by its Message-ID: no second APPEND, one draft.
#[tokio::test]
async fn an_append_whose_id_gmail_did_not_say_is_verified_never_sent_again() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    let record = upload(&lot, draft, "v1.noid@example.com", None).await;
    let size = version("v1.noid@example.com", None, "texte").len() as u64;
    let uploaded = || async {
        lot.storage
            .run(|s| s.uploaded_since(0))
            .await
            .unwrap()
            .unwrap()
    };
    assert_eq!(uploaded().await, 0);
    lot.bench.proxy.hide_in_answers("UID FETCH", "X-GM-MSGID");
    assert!(lot.send().await.is_err());
    assert_eq!(appends(&lot.bench.proxy.commands()), 1);
    assert_eq!(lot.record_of(record).await.state, RecordState::Checking);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert!(state_of(&lot, draft).await.base.is_none());
    assert_eq!(uploaded().await, size, "counted from the APPEND's answer");
    assert!(
        due(&lot).await.is_empty(),
        "no upload beside the one to verify"
    );

    lot.bench.proxy.show_all();
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    let after = lot.commands_since(from);
    assert_eq!(appends(&after), 0, "{:?}", changing(&after));
    assert!(
        after
            .iter()
            .any(|c| c.line.contains("rfc822msgid:<v1.noid@example.com>")),
        "searched by its marker"
    );
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert!(state_of(&lot, draft).await.base.is_some());
    assert_eq!(uploaded().await, size, "once");
    assert!(due(&lot).await.is_empty());
    nothing_deleted(&lot.bench.proxy.commands());
}

/// A draft's first upload left "to verify": the APPEND done, its answer
/// lost. The store knows no version on the server; Drafts holds one.
async fn left_to_verify(lot: &Lot<'_>, id: &str) -> (DraftId, RecordId) {
    lot.copy().await;
    let draft = new_draft(lot, "début").await;
    let record = upload(lot, draft, id, None).await;
    lot.bench.proxy.cut_after_answer("APPEND");
    assert!(lot.send().await.is_err());
    assert_eq!(lot.record_of(record).await.state, RecordState::Checking);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert!(state_of(lot, draft).await.base.is_none());
    (draft, record)
}

/// Envoyer: the draft's entry queued, the draft `sending`.
async fn queued(lot: &Lot<'_>, draft: DraftId, id: &'static str) -> owl_types::OutboxId {
    let entry = lot
        .storage
        .run(move |s| {
            let bytes = version(id, None, "début");
            s.enqueue(
                draft,
                &owl_store::NewSend {
                    fields: &fields("début"),
                    message_id: id,
                    bytes: &bytes,
                    with_bcc: None,
                    from: ME,
                    recipients: &["jean@example.com".to_owned()],
                    sent_copy: owl_types::SentCopy::ServerSaves,
                },
            )
        })
        .await
        .unwrap()
        .unwrap()
        .0;
    outbox(lot, entry, &[owl_types::OutboxState::Queued]).await;
    assert_eq!(state_of(lot, draft).await.state, DraftState::Sending);
    entry
}

async fn outbox(lot: &Lot<'_>, entry: owl_types::OutboxId, through: &[owl_types::OutboxState]) {
    for &to in through {
        lot.storage
            .run(move |s| s.outbox_move(entry, to, None))
            .await
            .unwrap()
            .unwrap();
    }
}

/// #236: an upload "to verify", then Envoyer. The record finds its draft
/// sent and still looks for its copy, which goes to the Trash; or, looked
/// at while the send could still be cancelled, it moves nothing, and the
/// send's end finds the copy by its Message-ID. Nothing appended again,
/// nothing left in Drafts.
async fn verify_then_send(kind: Kind, looked_while_sending: bool) {
    use owl_types::OutboxState::{Accepted, Sent, Submitting};
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let (draft, record) = left_to_verify(&lot, "v1.sent@example.com").await;
    let from = lot.bench.proxy.commands().len();
    let entry = queued(&lot, draft, "sent.sent@example.com").await;
    if looked_while_sending {
        lot.sent().await;
        assert_eq!(lot.record_of(record).await.state, RecordState::Done);
        assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    }
    outbox(&lot, entry, &[Submitting, Accepted, Sent]).await;
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Sent);
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    assert_eq!(appends(&lot.commands_since(from)), 0);
    nothing_deleted(&lot.bench.proxy.commands());
}

#[tokio::test]
async fn an_upload_to_verify_then_a_send_leaves_no_copy_on_gmail() {
    verify_then_send(Kind::Gmail, false).await;
}

#[tokio::test]
async fn an_upload_to_verify_then_a_send_leaves_no_copy_on_a_plain_server() {
    verify_then_send(Kind::Plain, false).await;
}

#[tokio::test]
async fn an_upload_verified_while_its_draft_is_sent_leaves_no_copy() {
    verify_then_send(Kind::Gmail, true).await;
}

/// #236: an upload "to verify", then Supprimer: the discard waits behind
/// it; the record finds its draft discarded and still looks for its copy,
/// which goes to the Trash.
async fn verify_then_discard(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let (draft, record) = left_to_verify(&lot, "v1.dropped@example.com").await;
    let from = lot.bench.proxy.commands().len();
    let discard = lot
        .storage
        .run(move |s| s.discard_draft(&Who::user(), draft, &user_rights()))
        .await
        .unwrap()
        .unwrap()
        .record;
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert_eq!(lot.record_of(discard).await.state, RecordState::Done);
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    assert_eq!(appends(&lot.commands_since(from)), 0);
    nothing_deleted(&lot.bench.proxy.commands());
}

#[tokio::test]
async fn an_upload_to_verify_then_a_discard_leaves_no_copy_on_gmail() {
    verify_then_discard(Kind::Gmail).await;
}

#[tokio::test]
async fn an_upload_to_verify_then_a_discard_leaves_no_copy_on_a_plain_server() {
    verify_then_discard(Kind::Plain).await;
}

/// #236: a draft ended with no record after it ("Le laisser", of a draft
/// said gone elsewhere) while its upload was "to verify": the upload's own
/// record still looks for its copy, and moves it.
#[tokio::test]
async fn an_upload_to_verify_of_a_draft_left_moves_its_own_copy() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (draft, record) = left_to_verify(&lot, "v1.left@example.com").await;
    let from = lot.bench.proxy.commands().len();
    lot.storage
        .run(move |s| {
            s.draft_gone(draft, None)?;
            s.resolve_gone(draft, owl_store::Gone::Leave)
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Discarded);
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    assert_eq!(appends(&lot.commands_since(from)), 0);
    nothing_deleted(&lot.bench.proxy.commands());
}

/// A copy the store never knew on the server: its upload verified while
/// its draft was being sent, the send cancelled since. The draft is live
/// again, with nothing known there.
async fn unknown_copy(lot: &Lot<'_>, id: &str) -> DraftId {
    let (draft, record) = left_to_verify(lot, id).await;
    let entry = queued(lot, draft, "sent.unknown@example.com").await;
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    outbox(lot, entry, &[owl_types::OutboxState::Cancelled]).await;
    let back = state_of(lot, draft).await;
    assert_eq!(back.state, DraftState::Closed);
    assert!(back.base.is_none());
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    draft
}

/// #236: the next upload moves every other copy of the draft's versions
/// to the Trash, the one the store never knew there too, by its
/// Message-ID: one draft in Drafts.
#[tokio::test]
async fn an_upload_moves_a_copy_the_store_never_knew() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let draft = unknown_copy(&lot, "v1.unknown@example.com").await;
    let unknown = lot.bench.dovecot.uids("Drafts");
    save(&lot, draft, "suite").await;
    let record = upload(
        &lot,
        draft,
        "v2.unknown@example.com",
        Some("v1.unknown@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    let kept = lot.bench.dovecot.uids("Drafts");
    assert_eq!(kept.len(), 1);
    assert_ne!(kept, unknown);
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    nothing_deleted(&lot.bench.proxy.commands());
}

/// #236: Supprimer on a draft whose only copy on the server the store
/// never knew: its record is not done at once, and moves the copy.
#[tokio::test]
async fn a_discard_moves_a_copy_the_store_never_knew() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let draft = unknown_copy(&lot, "v1.unseen@example.com").await;
    let discard = lot
        .storage
        .run(move |s| s.discard_draft(&Who::user(), draft, &user_rights()))
        .await
        .unwrap()
        .unwrap()
        .record;
    assert_ne!(lot.record_of(discard).await.state, RecordState::Done);
    lot.sent().await;
    assert_eq!(lot.record_of(discard).await.state, RecordState::Done);
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    nothing_deleted(&lot.bench.proxy.commands());
}

/// The subject another client gave the version of ours it rewrote.
const REWRITTEN: &str = "Compte rendu, revu ailleurs";

/// A version of ours as another client rewrote it: under its Message-ID,
/// with other words, so another size.
fn rewritten(id: &str) -> Vec<u8> {
    let ours = version(id, None, "texte");
    let other = String::from_utf8(ours.clone())
        .unwrap()
        .replace("Subject: Compte rendu", &format!("Subject: {REWRITTEN}"))
        .into_bytes();
    assert_ne!(other.len(), ours.len());
    other
}

/// What the other client did with our copy when it rewrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rewrite {
    /// Left it: both are in Drafts.
    Beside,
    /// Replaced it: only the rewritten one is.
    InItsPlace,
}

/// The subjects of `mailbox`'s messages on the server.
fn subjects_in(lot: &Lot<'_>, mailbox: &str) -> Vec<String> {
    let dovecot = &lot.bench.dovecot;
    dovecot
        .uids(mailbox)
        .into_iter()
        .map(|uid| dovecot.header(mailbox, uid, "Subject").trim().to_owned())
        .collect()
}

/// The rewritten message is where it was put, and nowhere in the Trash.
fn rewritten_stays(lot: &Lot<'_>, uid: u32, when: &str) {
    let dovecot = &lot.bench.dovecot;
    assert!(dovecot.uids("Drafts").contains(&uid), "{when}");
    assert_eq!(dovecot.header("Drafts", uid, "Subject").trim(), REWRITTEN);
    let trash = subjects_in(lot, "Trash");
    assert!(!trash.iter().any(|s| s == REWRITTEN), "{when}: {trash:?}");
}

/// #279: a message of Drafts under the Message-ID of a version of ours,
/// with another size, was written elsewhere: nothing proves it ours. An
/// upload "to verify" finds it by its marker, and neither takes it for its
/// own copy (it would leave with the next upload, as the version replaced)
/// nor moves it as an extra one; nor do the next upload and the send's end.
/// Only what we built leaves Drafts.
async fn a_message_rewritten_under_our_message_id_is_never_moved(kind: Kind, rewrite: Rewrite) {
    const V1: &str = "v1.rewritten@example.com";
    const V2: &str = "v2.rewritten@example.com";
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let (draft, record) = left_to_verify(&lot, V1).await;
    let dovecot = &lot.bench.dovecot;
    let ours = dovecot.uids("Drafts")[0];
    let bytes = rewritten(V1);
    let other = match (rewrite, lot.gmail()) {
        (Rewrite::Beside, true) => lot
            .bench
            .proxy
            .gmail_layer()
            .draft_beside(dovecot, ours, &bytes),
        (Rewrite::InItsPlace, true) => lot
            .bench
            .proxy
            .gmail_layer()
            .replace_draft(dovecot, ours, &bytes),
        (_, false) => {
            let new = dovecot.seed("Drafts", &bytes);
            dovecot.phone().flag("Drafts", new, "\\Draft");
            if rewrite == Rewrite::InItsPlace {
                dovecot.phone().expunge("Drafts", ours);
            }
            new
        }
    };
    assert_ne!(other, ours);

    // The upload "to verify" looks for its copy.
    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    rewritten_stays(&lot, other, "after the upload to verify");
    assert_eq!(
        appends(&lot.commands_since(from)),
        usize::from(rewrite == Rewrite::InItsPlace),
        "ours goes again only where its own copy is not there any more"
    );
    assert_eq!(dovecot.uids("Drafts").len(), 2, "ours and the other");
    assert!(dovecot.uids("Trash").is_empty());

    // The next upload replaces our version, and that one only.
    save(&lot, draft, "suite").await;
    let next = upload(&lot, draft, V2, Some(V1)).await;
    lot.sent().await;
    assert_eq!(lot.record_of(next).await.state, RecordState::Done);
    rewritten_stays(&lot, other, "after the next upload");
    assert_eq!(ids_in(&lot, "Drafts"), [V1, V2], "the other and ours");
    assert_eq!(ids_in(&lot, "Trash"), [V1]);

    // The send's end moves every version of ours, and those only.
    let end = lot
        .storage
        .run(move |s| s.record_sent_draft(draft))
        .await
        .unwrap()
        .unwrap()
        .expect("a record for the sender to look");
    lot.sent().await;
    assert_eq!(lot.record_of(end).await.state, RecordState::Done);
    rewritten_stays(&lot, other, "after the send's end");
    assert_eq!(dovecot.uids("Drafts"), [other]);
    assert_eq!(ids_in(&lot, "Trash"), [V1, V2]);
    nothing_deleted(&lot.bench.proxy.commands());
}

#[tokio::test]
async fn a_message_rewritten_beside_our_copy_is_never_moved_on_gmail() {
    a_message_rewritten_under_our_message_id_is_never_moved(Kind::Gmail, Rewrite::Beside).await;
}

#[tokio::test]
async fn a_message_rewritten_beside_our_copy_is_never_moved_on_a_plain_server() {
    a_message_rewritten_under_our_message_id_is_never_moved(Kind::Plain, Rewrite::Beside).await;
}

#[tokio::test]
async fn a_message_rewritten_in_our_copy_s_place_is_never_moved_on_gmail() {
    a_message_rewritten_under_our_message_id_is_never_moved(Kind::Gmail, Rewrite::InItsPlace).await;
}

#[tokio::test]
async fn a_message_rewritten_in_our_copy_s_place_is_never_moved_on_a_plain_server() {
    a_message_rewritten_under_our_message_id_is_never_moved(Kind::Plain, Rewrite::InItsPlace).await;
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

/// "The phone" writes a draft of its own beside ours, the one in Drafts,
/// which stays there (#235). The UIDs in Drafts: ours, the phone's.
fn phone_writes_beside(lot: &Lot<'_>) -> (u32, u32) {
    let uids = lot.bench.dovecot.uids("Drafts");
    assert_eq!(uids.len(), 1);
    let phone = version("own.phone@example.com", None, "Écrit sur le téléphone");
    let beside = lot
        .bench
        .proxy
        .gmail_layer()
        .draft_beside(&lot.bench.dovecot, uids[0], &phone);
    assert_eq!(lot.bench.dovecot.uids("Drafts"), [uids[0], beside]);
    (uids[0], beside)
}

/// #235 (writing.md section 4): a reply of ours with nothing written in
/// it, on the server, and the phone writes its own draft in the same
/// conversation. Once the copy brought it, ours is due, once; its record
/// appends nothing: our version is moved to the Trash, the phone's becomes
/// the draft, and no command names it.
#[tokio::test]
async fn a_draft_with_nothing_written_yields_to_the_one_written_beside_it() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(72, 1);
    lot.copy().await;
    let draft = reply(&lot, "").await;
    upload(
        &lot,
        draft,
        "v1.beside@example.com",
        Some("m1.s72@example.com"),
    )
    .await;
    lot.sent().await;
    assert!(due(&lot).await.is_empty(), "in step");

    let (ours, phone) = phone_writes_beside(&lot);
    assert!(due(&lot).await.is_empty(), "not copied yet");
    lot.catch_up().await;
    assert_eq!(due(&lot).await, [draft], "a draft written beside it");

    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v2.beside@example.com",
        Some("m1.s72@example.com"),
    )
    .await;
    assert!(due(&lot).await.is_empty(), "its record waits");
    lot.sent().await;
    let after = lot.commands_since(from);
    assert_eq!(appends(&after), 0);
    let changes = changing(&after);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(
        changes[0].starts_with(&format!("UID MOVE {ours} ")),
        "ours to the Trash, the phone's not touched: {changes:?}"
    );
    assert_eq!(lot.bench.dovecot.uids("Drafts"), [phone]);
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.fields.text, "Écrit sur le téléphone");
    assert!(!kept.changed_since_base);
    assert!(elsewhere(&lot, draft).await.is_some_and(|o| o.taken));
    // One draft in the list, and nothing due again, copied or not.
    assert!(due(&lot).await.is_empty());
    lot.catch_up().await;
    assert!(due(&lot).await.is_empty());
    let listed = lot.storage.run(|s| s.drafts()).await.unwrap().unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    nothing_deleted(&lot.bench.proxy.commands());
}

/// #235: two drafts of ours in one conversation, one of them with nothing
/// written, are not written elsewhere: each is uploaded, none yields, no
/// conflict, and the copy bringing them back makes none due.
#[tokio::test]
async fn two_drafts_of_ours_in_a_conversation_are_left_alone() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(72, 1);
    lot.copy().await;
    let (empty, written) = (reply(&lot, "").await, reply(&lot, "Écrit ici").await);
    upload(
        &lot,
        empty,
        "v1.empty@example.com",
        Some("m1.s72@example.com"),
    )
    .await;
    lot.sent().await;
    upload(
        &lot,
        written,
        "v1.written@example.com",
        Some("m1.s72@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(appends(&lot.bench.proxy.commands()), 2);
    lot.catch_up().await;
    assert!(due(&lot).await.is_empty());
    // Each saved and uploaded again beside the other: appended (in step,
    // an upload appends nothing, #283).
    save(&lot, empty, " ").await;
    save(&lot, written, "Écrit ici, encore").await;
    upload(
        &lot,
        empty,
        "v2.empty@example.com",
        Some("m1.s72@example.com"),
    )
    .await;
    lot.sent().await;
    upload(
        &lot,
        written,
        "v2.written@example.com",
        Some("m1.s72@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(appends(&lot.bench.proxy.commands()), 4);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 2);
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 2);
    for draft in [empty, written] {
        let kept = state_of(&lot, draft).await;
        assert_eq!(kept.state, DraftState::Open);
        assert_eq!(elsewhere(&lot, draft).await, None);
    }
    assert_eq!(state_of(&lot, empty).await.fields.text, " ");
    nothing_deleted(&lot.bench.proxy.commands());
}

/// A reply of ours to the mail 1 of seed 72, copied before, with `text`.
async fn reply(lot: &Lot<'_>, text: &str) -> DraftId {
    let (conversation, answered) = (lot.conversation(72, 1), lot.local(72, 1));
    let fields = fields(text);
    lot.storage
        .run(move |s| {
            s.create_draft(
                &Who::user(),
                &NewDraft {
                    mode: DraftMode::Reply,
                    conversation: Some(conversation),
                    answered: Some(answered),
                    from: Person {
                        name: Some("Moi".to_owned()),
                        address: ME.to_owned(),
                    },
                    fields,
                    in_reply_to: Some("m1.s72@example.com".to_owned()),
                    references: vec!["m1.s72@example.com".to_owned()],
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

/// #235: ours written, and the phone writes its own draft in the same
/// conversation: nothing appended nor moved, the conflict raised with both
/// texts; "Garder celle-ci" uploads ours and moves both others to the
/// Trash.
#[tokio::test]
async fn a_written_draft_beside_one_written_elsewhere_raises_the_conflict() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    save(&lot, draft, "Écrit ici").await;
    upload(&lot, draft, "v1.written@example.com", None).await;
    lot.sent().await;
    phone_writes_beside(&lot);

    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v2.written@example.com",
        Some("v1.written@example.com"),
    )
    .await;
    lot.sent().await;
    let after = lot.commands_since(from);
    assert_eq!(appends(&after), 0);
    assert!(changing(&after).is_empty(), "{after:?}");
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 2);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.state, DraftState::Conflict);
    assert_eq!(kept.fields.text, "Écrit ici");
    let shown = elsewhere(&lot, draft).await.expect("the other side");
    assert!(!shown.taken);
    assert_eq!(shown.fields.text, "Écrit sur le téléphone");

    lot.storage
        .run(move |s| s.resolve_conflict(draft, Keep::Mine))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(due(&lot).await, [draft]);
    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v3.written@example.com",
        Some("v1.written@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 1);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 2);
    assert_eq!(state_of(&lot, draft).await.fields.text, "Écrit ici");
    nothing_deleted(&lot.bench.proxy.commands());
}

/// A reply's quote, as its opening puts it.
const QUOTE: &str = "\n\n> Le compte rendu de jeudi.";

/// Ours uploaded once, then, with `then` saved if any, the phone writes
/// its own draft beside it; once copied, ours is due, and its record
/// sent. What it sent, and the UIDs in Drafts: ours, the phone's.
async fn phone_beside_ours(
    lot: &Lot<'_>,
    draft: DraftId,
    then: Option<&str>,
) -> (Vec<Command>, u32, u32) {
    let m1 = Some("m1.s72@example.com");
    upload(lot, draft, "v1.ours@example.com", m1).await;
    lot.sent().await;
    if let Some(text) = then {
        save(lot, draft, text).await;
    }
    assert!(due(lot).await.is_empty(), "nothing of its own to upload");
    let (ours, phone) = phone_writes_beside(lot);
    lot.catch_up().await;
    assert_eq!(due(lot).await, [draft], "a draft written beside it");
    let from = lot.bench.proxy.commands().len();
    upload(lot, draft, "v2.ours@example.com", m1).await;
    lot.sent().await;
    (lot.commands_since(from), ours, phone)
}

/// Ours yielded: nothing appended, ours to the Trash, the phone's the
/// draft, never touched.
async fn yielded(lot: &Lot<'_>, draft: DraftId, after: &[Command], (ours, phone): (u32, u32)) {
    assert_eq!(appends(after), 0);
    let changes = changing(after);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(
        changes[0].starts_with(&format!("UID MOVE {ours} ")),
        "ours to the Trash, the phone's not touched: {changes:?}"
    );
    assert_eq!(lot.bench.dovecot.uids("Drafts"), [phone]);
    let kept = state_of(lot, draft).await;
    assert_eq!(kept.fields.text, "Écrit sur le téléphone");
    assert!(elsewhere(lot, draft).await.is_some_and(|o| o.taken));
    assert!(due(lot).await.is_empty());
    nothing_deleted(&lot.bench.proxy.commands());
}

/// #283 (writing.md section 4): a reply typed in, uploaded, then brought
/// back to its quote alone has nothing written, as at its close: it
/// yields to the phone's draft without asking.
#[tokio::test]
async fn a_reply_with_only_its_quote_yields_to_the_one_written_beside_it() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(72, 1);
    lot.copy().await;
    let draft = reply(&lot, QUOTE).await;
    save(&lot, draft, &format!("Oui{QUOTE}")).await;
    let (after, ours, phone) = phone_beside_ours(&lot, draft, Some(QUOTE)).await;
    yielded(&lot, draft, &after, (ours, phone)).await;
}

/// #283: a forward holding only the files it opened with has nothing
/// written: it yields.
#[tokio::test]
async fn a_forward_with_only_its_own_files_yields_to_the_one_written_beside_it() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(72, 1);
    lot.copy().await;
    let (conversation, answered) = (lot.conversation(72, 1), lot.local(72, 1));
    let draft = lot
        .storage
        .run(move |s| {
            let draft = s
                .create_draft(
                    &Who::user(),
                    &NewDraft {
                        mode: DraftMode::Forward,
                        conversation: Some(conversation),
                        answered: Some(answered),
                        from: Person {
                            name: Some("Moi".to_owned()),
                            address: ME.to_owned(),
                        },
                        fields: fields(QUOTE),
                        in_reply_to: None,
                        references: vec!["m1.s72@example.com".to_owned()],
                    },
                    &user_rights(),
                    &mut Pace::new(),
                    Instant::now(),
                )?
                .draft;
            s.attach_opening(draft, "plan.txt", "text/plain", b"forwarded")?;
            Ok::<_, owl_store::DraftError>(draft)
        })
        .await
        .unwrap()
        .unwrap();
    let (after, ours, phone) = phone_beside_ours(&lot, draft, None).await;
    yielded(&lot, draft, &after, (ours, phone)).await;
}

/// #283: one word typed above the quote is written: the conflict is
/// raised, nothing appended nor moved.
#[tokio::test]
async fn a_reply_with_one_word_typed_raises_the_conflict() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(72, 1);
    lot.copy().await;
    let draft = reply(&lot, QUOTE).await;
    save(&lot, draft, &format!("Oui{QUOTE}")).await;
    let (after, _, _) = phone_beside_ours(&lot, draft, None).await;
    assert_eq!(appends(&after), 0);
    assert!(changing(&after).is_empty(), "{after:?}");
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 2);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.state, DraftState::Conflict);
    assert_eq!(kept.fields.text, format!("Oui{QUOTE}"));
    nothing_deleted(&lot.bench.proxy.commands());
}

/// #283 (writing.md section 4): the record that reads Drafts for a draft
/// written beside ours appends nothing, though that draft went away
/// before it was sent: ours is there, unchanged, and stays the base.
#[tokio::test]
async fn the_beside_record_appends_nothing_when_the_other_draft_is_gone() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(72, 1);
    lot.copy().await;
    let draft = reply(&lot, "Écrit ici").await;
    let m1 = Some("m1.s72@example.com");
    upload(&lot, draft, "v1.ours@example.com", m1).await;
    lot.sent().await;
    let base = state_of(&lot, draft).await.base;
    let (ours, phone) = phone_writes_beside(&lot);
    lot.catch_up().await;
    assert_eq!(due(&lot).await, [draft]);
    let record = upload(&lot, draft, "v2.ours@example.com", m1).await;
    lot.bench.dovecot.phone().move_to("Drafts", phone, "Trash");

    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    let after = lot.commands_since(from);
    assert_eq!(appends(&after), 0);
    assert!(changing(&after).is_empty(), "{after:?}");
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids("Drafts"), [ours]);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.state, DraftState::Open);
    assert_eq!(kept.fields.text, "Écrit ici");
    assert_eq!(kept.base, base);
    assert!(!kept.changed_since_base);
    assert_eq!(elsewhere(&lot, draft).await, None);
    assert!(due(&lot).await.is_empty());
    lot.catch_up().await;
    assert!(due(&lot).await.is_empty());
    nothing_deleted(&lot.bench.proxy.commands());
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

/// The drafts the daemon's pass would upload, long after their last save.
async fn due(lot: &Lot<'_>) -> Vec<DraftId> {
    lot.storage
        .run(|s| s.drafts_due(i64::MAX / 2))
        .await
        .unwrap()
        .unwrap()
}

async fn close(lot: &Lot<'_>, draft: DraftId) {
    lot.storage
        .run(move |s| s.set_draft_open(draft, false))
        .await
        .unwrap()
        .unwrap();
}

/// #234 (writing.md section 4): a draft opened and never changed is not
/// uploaded, open or closed, and its close leaves no draft; nothing is
/// appended for it. A draft's first change is its first upload.
#[tokio::test]
async fn an_untouched_draft_is_never_uploaded() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    // A written one first: the account's drafts are known to go there.
    let written = new_draft(&lot, "début").await;
    save(&lot, written, "écrit").await;
    upload(&lot, written, "v1.written@example.com", None).await;
    lot.sent().await;
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert!(due(&lot).await.is_empty(), "in step with its base");

    let from = lot.bench.proxy.commands().len();
    let opened = new_draft(&lot, "début").await;
    assert!(due(&lot).await.is_empty(), "open, untouched");
    close(&lot, opened).await;
    assert_eq!(state_of(&lot, opened).await.state, DraftState::Discarded);
    assert!(due(&lot).await.is_empty(), "closed, untouched");
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 0);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);

    let changed = new_draft(&lot, "début").await;
    assert!(due(&lot).await.is_empty(), "open, untouched");
    save(&lot, changed, "une réponse").await;
    close(&lot, changed).await;
    assert_eq!(state_of(&lot, changed).await.state, DraftState::Closed);
    assert_eq!(due(&lot).await, [changed]);
    upload(&lot, changed, "v1.changed@example.com", None).await;
    lot.sent().await;
    let commands = lot.commands_since(from);
    assert_eq!(appends(&commands), 1);
    nothing_deleted(&commands);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 2);
    assert!(due(&lot).await.is_empty());
}

/// #274 (writing.md section 4): a draft typed in, uploaded, then back as
/// its opening made it is empty: nothing more is uploaded, and when its
/// composer closes, its version on the server is moved to the Trash, with
/// no `\Deleted` nor `EXPUNGE`. Typed in again by a composer still on it,
/// it exists again, and goes as a new draft.
#[tokio::test]
async fn an_empty_draft_s_version_goes_to_the_trash_when_its_composer_closes() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    save(&lot, draft, "écrit").await;
    upload(&lot, draft, "v1.emptied@example.com", None).await;
    lot.sent().await;
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);

    let from = lot.bench.proxy.commands().len();
    save(&lot, draft, "début").await;
    assert!(due(&lot).await.is_empty(), "open, empty");
    close(&lot, draft).await;
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Discarded);
    lot.sent().await;
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    assert_eq!(appends(&lot.commands_since(from)), 0);

    save(&lot, draft, "écrit encore").await;
    let back = state_of(&lot, draft).await;
    assert_eq!((back.state, back.base), (DraftState::Open, None));
    close(&lot, draft).await;
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Closed);
    assert_eq!(due(&lot).await, [draft]);
    upload(&lot, draft, "v2.emptied@example.com", None).await;
    lot.sent().await;
    let commands = lot.commands_since(from);
    assert_eq!(appends(&commands), 1);
    nothing_deleted(&commands);
    assert_eq!(lot.bench.dovecot.uids("Drafts").len(), 1);
    assert_eq!(lot.bench.dovecot.uids("Trash").len(), 1);
    assert!(due(&lot).await.is_empty());
}

/// The phone replaces `uid` of Drafts by `bytes`: on Gmail, its web
/// page's way; on a plain server, another client's (a new `\Draft`, the
/// old one expunged on its own server).
fn phone_replaces(lot: &Lot<'_>, uid: u32, bytes: &[u8]) {
    let dovecot = &lot.bench.dovecot;
    if lot.gmail() {
        lot.bench
            .proxy
            .gmail_layer()
            .replace_draft(dovecot, uid, bytes);
    } else {
        let new = dovecot.seed("Drafts", bytes);
        dovecot.phone().flag("Drafts", new, "\\Draft");
        dovecot.phone().expunge("Drafts", uid);
    }
}

/// A draft uploaded once, then replaced on the phone.
async fn replaced_on(lot: &Lot<'_>) -> DraftId {
    lot.copy().await;
    let draft = new_draft(lot, "début").await;
    upload(lot, draft, "v1.idle@example.com", None).await;
    lot.sent().await;
    let uids = lot.bench.dovecot.uids("Drafts");
    assert_eq!(uids.len(), 1);
    let phone = version(
        "web.idle@example.com",
        Some("v1.idle@example.com"),
        "Écrit sur le téléphone",
    );
    phone_replaces(lot, uids[0], &phone);
    draft
}

/// SYNC-13 on a plain server: the successor (a `\Draft` naming ours in
/// its References) is taken at the next upload, nothing appended.
#[tokio::test]
async fn sync_13_the_phone_s_version_is_taken_on_a_plain_server() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let draft = replaced_on(&lot).await;
    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v2.idle@example.com",
        Some("v1.idle@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 0);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.fields.text, "Écrit sur le téléphone");
    assert!(matches!(kept.base, Some(owl_store::Base::Place(_))));
    nothing_deleted(&lot.commands_since(from));
}

/// Section 4: an open draft's base read while it is idle, on the
/// account's own session: the phone's version taken without an upload;
/// the base gone with no successor, "supprimé ou envoyé ailleurs".
async fn read_while_open(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let draft = replaced_on(&lot).await;
    let watched = lot
        .storage
        .run(|s| s.drafts_to_watch())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(watched, [draft]);
    let from = lot.bench.proxy.commands().len();
    let mut reading = lot.reading().await;
    let got = owl_sync::check_draft_base(&*lot.storage, &mut reading, draft, false)
        .await
        .unwrap();
    assert_eq!(got, owl_sync::Watched::Changed);
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.fields.text, "Écrit sur le téléphone");
    assert_eq!(kept.state, DraftState::Open);
    assert!(elsewhere(&lot, draft).await.expect("taken").taken);
    // Read again: the version taken is the base, still there.
    let again = owl_sync::check_draft_base(&*lot.storage, &mut reading, draft, false)
        .await
        .unwrap();
    assert_eq!(again, owl_sync::Watched::There);
    assert!(changing(&lot.commands_since(from)).is_empty());

    // Deleted on the phone: gone, said.
    let uids = lot.bench.dovecot.uids("Drafts");
    lot.bench
        .dovecot
        .phone()
        .move_to("Drafts", uids[0], "Trash");
    let gone = owl_sync::check_draft_base(&*lot.storage, &mut reading, draft, false)
        .await
        .unwrap();
    assert_eq!(gone, owl_sync::Watched::Changed);
    assert_eq!(state_of(&lot, draft).await.state, DraftState::GoneElsewhere);
}

#[tokio::test]
async fn sync_13_an_open_draft_takes_the_phone_s_version_on_gmail_without_an_upload() {
    read_while_open(Kind::Gmail).await;
}

#[tokio::test]
async fn sync_13_an_open_draft_takes_the_phone_s_version_on_a_plain_server_without_an_upload() {
    read_while_open(Kind::Plain).await;
}

/// SYNC-13: a send of a draft whose base changed stops at the check:
/// nothing given, the entry cancelled with why, the draft back as changed
/// here; its next upload raises the conflict.
#[tokio::test]
async fn sync_13_a_send_whose_base_changed_stops_at_the_check() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    upload(&lot, draft, "v1.send@example.com", None).await;
    lot.sent().await;
    let mut reading = lot.reading().await;
    let there = owl_sync::check_draft_base(&*lot.storage, &mut reading, draft, true)
        .await
        .unwrap();
    assert_eq!(there, owl_sync::Watched::There);

    let uids = lot.bench.dovecot.uids("Drafts");
    let phone = version(
        "web.send@example.com",
        Some("v1.send@example.com"),
        "Écrit sur le téléphone",
    );
    phone_replaces(&lot, uids[0], &phone);
    let entry = lot
        .storage
        .run(move |s| {
            let bytes = version("sent.send@example.com", None, "début");
            s.enqueue(
                draft,
                &owl_store::NewSend {
                    fields: &fields("début"),
                    message_id: "sent.send@example.com",
                    bytes: &bytes,
                    with_bcc: None,
                    from: ME,
                    recipients: &["jean@example.com".to_owned()],
                    sent_copy: owl_types::SentCopy::ServerSaves,
                },
            )
        })
        .await
        .unwrap()
        .unwrap()
        .0;
    lot.storage
        .run(move |s| s.outbox_move(entry, owl_types::OutboxState::Queued, None))
        .await
        .unwrap()
        .unwrap();
    let changed = owl_sync::check_draft_base(&*lot.storage, &mut reading, draft, true)
        .await
        .unwrap();
    assert_eq!(changed, owl_sync::Watched::Changed);
    // Before a send, nothing taken: the send's own place decides.
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Sending);
    lot.storage
        .run(move |s| s.send_stopped(entry))
        .await
        .unwrap()
        .unwrap();
    let stopped = lot
        .storage
        .run(move |s| s.outbox_entry(entry))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(stopped.state, owl_types::OutboxState::Cancelled);
    assert_eq!(stopped.words.as_deref(), Some(owl_store::STOPPED));
    let back = state_of(&lot, draft).await;
    assert_eq!(back.state, DraftState::Closed);
    assert!(back.changed_since_base);

    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v2.send@example.com",
        Some("v1.send@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(appends(&lot.commands_since(from)), 0);
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Conflict);
}

/// SYNC-13 through the posting runner: the phone replaced the draft after
/// its last upload; Envoyer's entry, once its hold is over, has its base
/// read on the account's session, is cancelled with why, and nothing
/// reaches the submission server.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_13_the_runner_gives_nothing_of_a_send_whose_base_changed() {
    use crate::outbox::{Signer, mails, password, responder, run, server_of, until};

    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    upload(&lot, draft, "v1.run@example.com", None).await;
    lot.sent().await;
    let uids = lot.bench.dovecot.uids("Drafts");
    let phone = version(
        "web.run@example.com",
        Some("v1.run@example.com"),
        "Écrit sur le téléphone",
    );
    phone_replaces(&lot, uids[0], &phone);
    let entry = lot
        .storage
        .run(move |s| {
            let bytes = version("sent.run@example.com", None, "début");
            s.enqueue(
                draft,
                &owl_store::NewSend {
                    fields: &fields("début"),
                    message_id: "sent.run@example.com",
                    bytes: &bytes,
                    with_bcc: None,
                    from: ME,
                    recipients: &["jean@example.com".to_owned()],
                    sent_copy: owl_types::SentCopy::ServerSaves,
                },
            )
        })
        .await
        .unwrap()
        .unwrap()
        .0;

    let smtp = responder(&lot.bench, owl_bench::Tokens::default());
    let (post, wire) = (owl_sync::Post::default(), owl_imap::Wire::default());
    let id = crate::bench::account();
    let running = run(
        &lot.bench,
        lot.storage.clone(),
        Signer {
            id: &id,
            address: ME,
            sign_in: password(&id),
        },
        server_of(&smtp),
        &post,
        &wire,
        crate::runner::fast(),
    );
    post.ring();
    until(
        &*lot.storage,
        entry,
        owl_types::OutboxState::Cancelled,
        crate::bench::PATIENCE,
    )
    .await;
    running.stop().await;

    let stopped = lot
        .storage
        .run(move |s| s.outbox_entry(entry))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(stopped.words.as_deref(), Some(owl_store::STOPPED));
    assert_eq!(stopped.attempts, 0);
    assert!(mails(&smtp).is_empty(), "{:?}", mails(&smtp));
    assert!(wire.counts().sent.keys().all(|v| !v.starts_with("SMTP")));
    let back = state_of(&lot, draft).await;
    assert_eq!(back.state, DraftState::Closed);
    assert!(back.changed_since_base);
}

/// SYNC-13: a star given elsewhere to the version replaced is carried to
/// the one kept; nothing is taken away.
async fn marks_carried(kind: Kind) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    upload(&lot, draft, "v1.star@example.com", None).await;
    lot.sent().await;
    let old = lot.bench.dovecot.uids("Drafts")[0];
    lot.bench.dovecot.phone().flag("Drafts", old, "\\Flagged");
    save(&lot, draft, "suite").await;
    let from = lot.bench.proxy.commands().len();
    upload(
        &lot,
        draft,
        "v2.star@example.com",
        Some("v1.star@example.com"),
    )
    .await;
    lot.sent().await;
    let uids = lot.bench.dovecot.uids("Drafts");
    assert_eq!(uids.len(), 1);
    let flags = lot.bench.dovecot.flags("Drafts", uids[0]).unwrap();
    assert!(flags.iter().any(|f| f == "\\Flagged"), "{flags:?}");
    nothing_deleted(&lot.commands_since(from));
}

#[tokio::test]
async fn sync_13_a_star_given_elsewhere_goes_to_the_version_kept_on_gmail() {
    marks_carried(Kind::Gmail).await;
}

#[tokio::test]
async fn sync_13_a_star_given_elsewhere_goes_to_the_version_kept_on_a_plain_server() {
    marks_carried(Kind::Plain).await;
}

/// S30: an upload killed after each of its steps (the version appended,
/// the replaced one moved to the Trash): at the next start it ends done,
/// one draft in Drafts, never appended twice.
fn upload_killed_at_each_step(kind: Kind) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for kill in 1..=2u64 {
        let sandbox = Sandbox::new();
        let lot = Lot::new(&sandbox, kind);
        let (draft, record) = runtime.block_on(async {
            lot.copy().await;
            let draft = new_draft(&lot, "début").await;
            upload(&lot, draft, "v1.kill@example.com", None).await;
            lot.sent().await;
            save(&lot, draft, "suite").await;
            let record = upload(
                &lot,
                draft,
                "v2.kill@example.com",
                Some("v1.kill@example.com"),
            )
            .await;
            (draft, record)
        });
        let Lot { bench, storage, .. } = lot;
        drop(storage);
        let before = bench.proxy.commands().len();
        killed_after(&bench, kill);
        assert_eq!(appends(&bench.proxy.commands()[before..]), 1, "step {kill}");

        let resumed = bench.proxy.commands().len();
        runtime.block_on(async {
            let storage = owl_sync::StoreThread::spawn(bench.open());
            let mut session = owl_imap::connect_gestures(
                &crate::sending::server(bench.proxy.addr()),
                &crate::sending::credentials(),
                &owl_imap::Wire::default(),
                &owl_imap::Owned::default(),
            )
            .await
            .unwrap();
            owl_sync::Sender::new(&storage)
                .send(&mut session)
                .await
                .unwrap();
            let done = storage
                .run(move |s| s.record_of(record))
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(done.state, RecordState::Done, "step {kill}");
            let kept = storage
                .run(move |s| s.draft(draft))
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert!(kept.base.is_some(), "step {kill}");
        });
        let after = &bench.proxy.commands()[resumed..];
        assert_eq!(appends(after), 0, "step {kill}: appended twice");
        nothing_deleted(after);
        assert_eq!(bench.dovecot.uids("Drafts").len(), 1, "step {kill}");
        assert_eq!(bench.dovecot.uids("Trash").len(), 1, "step {kill}");
    }
}

#[test]
fn s30_an_upload_killed_at_each_step_ends_once_on_gmail() {
    upload_killed_at_each_step(Kind::Gmail);
}

#[test]
fn s30_an_upload_killed_at_each_step_ends_once_on_a_plain_server() {
    upload_killed_at_each_step(Kind::Plain);
}

/// What an upload's record had just written in the store, reading the
/// base, when its sender was killed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cut {
    /// The phone's version taken, in the place of ours, gone (SYNC-13).
    Taken,
    /// The same, beside ours, which yielded: in the Trash before the take
    /// (#235).
    Yielded,
    /// The conflict raised; the user then answers "Garder l'autre
    /// version", before the next start's sender.
    Asked,
}

/// #272: the sender killed right after the store kept what the record
/// read of the base (the phone's version taken, or the conflict raised).
/// The record ended in that same write: at the next start it is done and
/// sends nothing. Our older version is not appended over the phone's,
/// which is still the draft, where it was, and ours is in the Trash once
/// at most.
fn killed_after_reading_the_base(kind: Kind, cut: Cut) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, kind);
    let (draft, record, phone) = runtime.block_on(async {
        if cut == Cut::Yielded {
            lot.seed(72, 1);
            lot.copy().await;
            let draft = reply(&lot, "").await;
            upload(
                &lot,
                draft,
                "v1.beside@example.com",
                Some("m1.s72@example.com"),
            )
            .await;
            lot.sent().await;
            let (_, phone) = phone_writes_beside(&lot);
            lot.catch_up().await;
            let record = upload(
                &lot,
                draft,
                "v2.beside@example.com",
                Some("m1.s72@example.com"),
            )
            .await;
            return (draft, record, phone);
        }
        let draft = replaced_on(&lot).await;
        if cut == Cut::Asked {
            save(&lot, draft, "Écrit ici, hors ligne").await;
        }
        let record = upload(
            &lot,
            draft,
            "v2.idle@example.com",
            Some("v1.idle@example.com"),
        )
        .await;
        let uids = lot.bench.dovecot.uids("Drafts");
        assert_eq!(uids.len(), 1);
        (draft, record, uids[0])
    });
    let written = lot.bench.dovecot.message_id("Drafts", phone);
    let Lot { bench, storage, .. } = lot;
    drop(storage);
    let before = bench.proxy.commands().len();
    // That write is the record's one step: nothing of it is committed
    // before, and the kill lands right after.
    killed_after(&bench, 1);
    assert_eq!(appends(&bench.proxy.commands()[before..]), 0);
    let trash = bench.dovecot.uids("Trash");
    assert_eq!(trash.len(), usize::from(cut == Cut::Yielded));

    let resumed = bench.proxy.commands().len();
    runtime.block_on(async {
        let storage = owl_sync::StoreThread::spawn(bench.open());
        if cut == Cut::Asked {
            let asked = storage
                .run(move |s| s.draft(draft))
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(asked.state, DraftState::Conflict);
            storage
                .run(move |s| s.resolve_conflict(draft, Keep::Theirs))
                .await
                .unwrap()
                .unwrap();
        }
        let mut session = owl_imap::connect_gestures(
            &crate::sending::server(bench.proxy.addr()),
            &crate::sending::credentials(),
            &owl_imap::Wire::default(),
            &owl_imap::Owned::default(),
        )
        .await
        .unwrap();
        owl_sync::Sender::new(&storage)
            .send(&mut session)
            .await
            .unwrap();
        let done = storage
            .run(move |s| s.record_of(record))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(done.state, RecordState::Done);
        let kept = storage
            .run(move |s| s.draft(draft))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(kept.fields.text, "Écrit sur le téléphone");
        assert!(!kept.changed_since_base);
        assert!(kept.base.is_some());
    });
    let after = &bench.proxy.commands()[resumed..];
    assert_eq!(appends(after), 0, "ours appended over the phone's version");
    assert_eq!(changing(after), Vec::<String>::new());
    nothing_deleted(after);
    assert_eq!(bench.dovecot.uids("Drafts"), [phone]);
    assert_eq!(bench.dovecot.message_id("Drafts", phone), written);
    assert_eq!(
        bench.dovecot.uids("Trash"),
        trash,
        "ours there once at most"
    );
}

#[test]
fn a_kill_after_the_take_does_not_replay_over_the_phone_s_version_on_gmail() {
    killed_after_reading_the_base(Kind::Gmail, Cut::Taken);
}

#[test]
fn a_kill_after_the_take_does_not_replay_over_the_phone_s_version_on_a_plain_server() {
    killed_after_reading_the_base(Kind::Plain, Cut::Taken);
}

#[test]
fn a_kill_after_ours_yielded_does_not_replay_over_the_phone_s_version() {
    killed_after_reading_the_base(Kind::Gmail, Cut::Yielded);
}

#[test]
fn a_kill_after_the_conflict_does_not_replay_over_the_version_the_user_kept() {
    killed_after_reading_the_base(Kind::Gmail, Cut::Asked);
}

/// Another client's draft, in no conversation of ours.
const OTHER: &str = "autre.client@example.com";

fn other_draft() -> Vec<u8> {
    format!(
        "From: Moi <{ME}>\r\nTo: Luce <luce@example.com>\r\nSubject: Autre chose\r\n\
         Date: Fri, 27 Nov 2026 09:00:00 +0100\r\nMessage-ID: <{OTHER}>\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nPas de nous.\r\n"
    )
    .into_bytes()
}

/// The Message-IDs of `mailbox`'s messages on the server, sorted.
fn ids_in(lot: &Lot<'_>, mailbox: &str) -> Vec<String> {
    let dovecot = &lot.bench.dovecot;
    let mut ids: Vec<String> = dovecot
        .uids(mailbox)
        .into_iter()
        .map(|uid| {
            dovecot
                .message_id(mailbox, uid)
                .trim_matches(['<', '>', ' '])
                .to_owned()
        })
        .collect();
    ids.sort();
    ids
}

/// SYNC-02 on Drafts (#273): the server rebuilt it. A new UIDVALIDITY,
/// another client's draft at the UID our one version had, and `back`, the
/// versions of ours it holds again, each at another UID than before.
fn renumbered(lot: &Lot<'_>, back: &[Vec<u8>]) {
    let dovecot = &lot.bench.dovecot;
    let validity = dovecot.uid_validity("Drafts");
    let ours = dovecot.uids("Drafts");
    dovecot.phone().recreate("Drafts");
    assert_ne!(dovecot.uid_validity("Drafts"), validity);
    let other = dovecot.seed("Drafts", &other_draft());
    dovecot.phone().flag("Drafts", other, "\\Draft");
    assert_eq!(ours.first(), Some(&other), "the UID our version had");
    for bytes in back {
        let uid = dovecot.seed("Drafts", bytes);
        dovecot.phone().flag("Drafts", uid, "\\Draft");
        assert!(!ours.contains(&uid));
    }
}

/// Whose versions the rebuilt Drafts holds again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Back {
    /// None: only the other client's draft.
    Nothing,
    /// Ours too, at another UID.
    Ours,
}

/// A draft uploaded once on a plain server (`<v1.ID>`), then Drafts
/// rebuilt.
async fn uploaded_then_renumbered(lot: &Lot<'_>, id: &str, back: Back) -> DraftId {
    lot.copy().await;
    let draft = new_draft(lot, "début").await;
    upload(lot, draft, id, None).await;
    lot.sent().await;
    assert_eq!(ids_in(lot, "Drafts"), [id]);
    let again = match back {
        Back::Nothing => Vec::new(),
        Back::Ours => vec![version(id, None, "texte")],
    };
    renumbered(lot, &again);
    draft
}

/// The Trash after a rebuilt Drafts' gesture: ours when it was there
/// again, found by its Message-ID and size; never the other client's.
fn trash_after(id: &str, back: Back) -> Vec<String> {
    match back {
        Back::Nothing => Vec::new(),
        Back::Ours => vec![id.to_owned()],
    }
}

/// #273: a save after Drafts was rebuilt. The message that took our
/// version's UID is not ours and stays; the upload goes as an ordinary
/// one, and our old version leaves only where it is found for sure.
async fn a_save_after_drafts_was_rebuilt(back: Back) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let draft = uploaded_then_renumbered(&lot, "v1.rebuilt@example.com", back).await;
    let from = lot.bench.proxy.commands().len();
    save(&lot, draft, "suite").await;
    let record = upload(
        &lot,
        draft,
        "v2.rebuilt@example.com",
        Some("v1.rebuilt@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    let commands = lot.commands_since(from);
    assert_eq!(appends(&commands), 1, "{:?}", changing(&commands));
    nothing_deleted(&commands);
    assert_eq!(ids_in(&lot, "Drafts"), [OTHER, "v2.rebuilt@example.com"]);
    assert_eq!(
        ids_in(&lot, "Trash"),
        trash_after("v1.rebuilt@example.com", back)
    );
    let kept = state_of(&lot, draft).await;
    assert_eq!(kept.state, DraftState::Open, "{kept:?}");
    let validity = lot.bench.dovecot.uid_validity("Drafts");
    assert!(
        matches!(&kept.base, Some(owl_store::Base::Place(at)) if at.validity.0.get() == validity),
        "{kept:?}"
    );

    // And the save after it: the version just kept is known by its place.
    save(&lot, draft, "fin").await;
    upload(
        &lot,
        draft,
        "v3.rebuilt@example.com",
        Some("v2.rebuilt@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(ids_in(&lot, "Drafts"), [OTHER, "v3.rebuilt@example.com"]);
    nothing_deleted(&lot.bench.proxy.commands());
}

#[tokio::test]
async fn sync_02_a_save_after_drafts_was_rebuilt_moves_no_other_message() {
    a_save_after_drafts_was_rebuilt(Back::Nothing).await;
}

#[tokio::test]
async fn sync_02_a_save_after_drafts_was_rebuilt_finds_ours_by_its_message_id_and_size() {
    a_save_after_drafts_was_rebuilt(Back::Ours).await;
}

/// How a draft ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Discarded,
    Sent,
}

/// #273: Supprimer, or a send's end, after Drafts was rebuilt: the
/// message that took our version's UID stays.
async fn an_end_after_drafts_was_rebuilt(end: End, back: Back) {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let draft = uploaded_then_renumbered(&lot, "v1.ended@example.com", back).await;
    let from = lot.bench.proxy.commands().len();
    let record = lot
        .storage
        .run(move |s| match end {
            End::Discarded => s
                .discard_draft(&Who::user(), draft, &user_rights())
                .map(|d| Some(d.record)),
            End::Sent => s.record_sent_draft(draft),
        })
        .await
        .unwrap()
        .unwrap()
        .expect("a record for the sender to look");
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    let commands = lot.commands_since(from);
    assert_eq!(appends(&commands), 0);
    nothing_deleted(&commands);
    assert_eq!(ids_in(&lot, "Drafts"), [OTHER]);
    assert_eq!(
        ids_in(&lot, "Trash"),
        trash_after("v1.ended@example.com", back)
    );
}

#[tokio::test]
async fn sync_02_supprimer_after_drafts_was_rebuilt_moves_no_other_message() {
    an_end_after_drafts_was_rebuilt(End::Discarded, Back::Nothing).await;
}

#[tokio::test]
async fn sync_02_supprimer_after_drafts_was_rebuilt_finds_ours_by_its_message_id_and_size() {
    an_end_after_drafts_was_rebuilt(End::Discarded, Back::Ours).await;
}

#[tokio::test]
async fn sync_02_a_send_s_end_after_drafts_was_rebuilt_moves_no_other_message() {
    an_end_after_drafts_was_rebuilt(End::Sent, Back::Nothing).await;
}

#[tokio::test]
async fn sync_02_a_send_s_end_after_drafts_was_rebuilt_finds_ours_by_its_message_id_and_size() {
    an_end_after_drafts_was_rebuilt(End::Sent, Back::Ours).await;
}

/// #273: an upload "to verify" (its `APPEND`'s answer lost) over a
/// version already there, then Drafts rebuilt with both versions back:
/// the one searched by its marker is kept, the one it replaced found by
/// its Message-ID and size, and the message at the UID that one had stays.
#[tokio::test]
async fn sync_02_an_upload_to_verify_after_drafts_was_rebuilt_moves_no_other_message() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    upload(&lot, draft, "v1.verify@example.com", None).await;
    lot.sent().await;
    save(&lot, draft, "suite").await;
    let record = upload(
        &lot,
        draft,
        "v2.verify@example.com",
        Some("v1.verify@example.com"),
    )
    .await;
    lot.bench.proxy.cut_after_answer("APPEND");
    assert!(lot.send().await.is_err());
    assert_eq!(lot.record_of(record).await.state, RecordState::Checking);
    // Both are in Drafts: the second's answer never came, the first not
    // moved yet. The rebuilt Drafts gives the first's UID to another.
    let dovecot = &lot.bench.dovecot;
    let first = dovecot.uids("Drafts")[0];
    dovecot.phone().recreate("Drafts");
    let other = dovecot.seed("Drafts", &other_draft());
    dovecot.phone().flag("Drafts", other, "\\Draft");
    assert_eq!(other, first, "the UID our first version had");
    for bytes in [
        version(
            "v2.verify@example.com",
            Some("v1.verify@example.com"),
            "texte",
        ),
        version("v1.verify@example.com", None, "texte"),
    ] {
        let uid = dovecot.seed("Drafts", &bytes);
        dovecot.phone().flag("Drafts", uid, "\\Draft");
    }

    let from = lot.bench.proxy.commands().len();
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    let commands = lot.commands_since(from);
    assert_eq!(appends(&commands), 0, "{:?}", changing(&commands));
    nothing_deleted(&commands);
    assert_eq!(ids_in(&lot, "Drafts"), [OTHER, "v2.verify@example.com"]);
    assert_eq!(ids_in(&lot, "Trash"), ["v1.verify@example.com"]);
}

/// #273: the base read without an upload (an open draft's minute, the
/// check before a send) after Drafts was rebuilt: a place under another
/// UIDVALIDITY says nothing, neither "there" by the message that took its
/// UID nor "gone" by an empty Drafts. The draft is not said deleted
/// elsewhere, and a send goes.
#[tokio::test]
async fn sync_02_a_base_read_after_drafts_was_rebuilt_says_nothing_gone() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.copy().await;
    let draft = new_draft(&lot, "début").await;
    upload(&lot, draft, "v1.read@example.com", None).await;
    lot.sent().await;
    lot.bench.dovecot.phone().recreate("Drafts");
    assert!(lot.bench.dovecot.uids("Drafts").is_empty());
    let from = lot.bench.proxy.commands().len();
    let mut reading = lot.reading().await;
    for sending in [false, true] {
        let got = owl_sync::check_draft_base(&*lot.storage, &mut reading, draft, sending)
            .await
            .unwrap();
        assert_eq!(got, owl_sync::Watched::There, "sending: {sending}");
    }
    assert_eq!(state_of(&lot, draft).await.state, DraftState::Open);
    assert!(changing(&lot.commands_since(from)).is_empty());

    // Its next save goes as a first upload does.
    save(&lot, draft, "suite").await;
    let record = upload(
        &lot,
        draft,
        "v2.read@example.com",
        Some("v1.read@example.com"),
    )
    .await;
    lot.sent().await;
    assert_eq!(lot.record_of(record).await.state, RecordState::Done);
    assert_eq!(ids_in(&lot, "Drafts"), ["v2.read@example.com"]);
    assert!(ids_in(&lot, "Trash").is_empty());
    nothing_deleted(&lot.bench.proxy.commands());
}
