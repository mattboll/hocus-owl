//! Drafts and the outbox in the store (writing.md, sections 4, 6, 7 and
//! 13): drafts kept out of conversations' messages, our versions linked
//! when the copy brings them back, the outbox's graph, a discard the
//! user's alone, and Annuler on a discard and on an agent's draft.

use std::time::Instant;

use owl_store::{
    Audience, Base, ConversationId, DraftError, DraftFields, DraftRef, EntryKind, List, NewDraft,
    NewSend, NewVersion, Pace, Reader, RecordId, RecordState, Refusal, Rights, Store, UndoneHow,
    Who,
};
use owl_types::{
    Actor, AgentName, AgentsDo, DraftId, DraftMode, DraftState, GestureKind, LocalId, Origin,
    OutboxState, SentCopy, Written,
};

use crate::common::{Bench, Mail, search};

/// Gmail's conversation the tests' mail is in.
const THREAD: u64 = 1_780_000_000_000_000_777;

fn rights(agents_do: AgentsDo) -> Rights<'static> {
    Rights {
        account: "Travail",
        agents_on: true,
        agents_do,
        agents_read: &Audience::User,
    }
}

fn agent() -> Who {
    Who {
        actor: Actor::Agent(AgentName::new("secretaire").unwrap()),
        origin: Origin::Mcp,
    }
}

fn person(address: &str) -> owl_store::Person {
    owl_store::Person {
        name: None,
        address: address.to_owned(),
    }
}

fn fields(text: &str) -> DraftFields {
    DraftFields {
        to: vec![person("ada2@example.com")],
        subject: "Re: Message 2".to_owned(),
        text: text.to_owned(),
        ..DraftFields::default()
    }
}

/// Mail number `n` in the tests' conversation, unread, with `flags` and
/// Gmail's `labels`.
fn put(store: &mut Store, n: u64, flags: &[&str], labels: &[&str]) -> LocalId {
    let mail = Mail::new(n);
    let mut message = mail.message();
    message.gm_thrid = Some(THREAD);
    message.flags = flags.iter().map(|f| (*f).to_owned()).collect();
    message.labels = labels.iter().map(|l| (*l).to_owned()).collect();
    store.put(&message).unwrap().id()
}

fn reply(conversation: ConversationId, answered: LocalId, text: &str) -> NewDraft {
    NewDraft {
        mode: DraftMode::Reply,
        conversation: Some(conversation),
        answered: Some(answered),
        from: person("bob@example.org"),
        fields: fields(text),
        in_reply_to: Some("2@owl.example".to_owned()),
        references: vec!["1@owl.example".to_owned(), "2@owl.example".to_owned()],
    }
}

fn new_draft(store: &mut Store, who: &Who, draft: &NewDraft) -> DraftId {
    let create = |store: &mut Store, draft: &NewDraft| {
        store
            .create_draft(
                who,
                draft,
                &rights(AgentsDo::Drafts),
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap()
            .draft
    };
    match who.actor {
        Actor::Agent(_) => create(store, draft),
        // The user's, written: opened empty, then its fields typed (one
        // left as opened is `an_untouched_draft_...`'s).
        Actor::User => {
            let opened = NewDraft {
                fields: DraftFields::default(),
                ..draft.clone()
            };
            let id = create(store, &opened);
            store.save_draft(id, &draft.fields).unwrap();
            id
        }
    }
}

/// Everything a conversation shows of its messages: the lists' entries,
/// its row, its messages (the window's reader and MCP's), a search, the
/// sidebar's counts.
#[derive(Debug, PartialEq, Eq)]
struct Shown {
    entries: Vec<(i64, LocalId)>,
    row: (u64, bool, String, Option<String>, i64),
    messages: Vec<LocalId>,
    search: (u64, u64, Vec<(LocalId, u64)>),
    all_mail: u64,
    unread: u64,
}

fn shown(bench: &Bench, store: &Store, conversation: ConversationId) -> Shown {
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    let entries: Vec<(i64, LocalId)> = reader
        .list(List::AllMail, None)
        .unwrap()
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            EntryKind::Conversation { newest, .. } => Some((e.date, newest)),
            EntryKind::Fold(_) => None,
        })
        .collect();
    let newest = entries[0].1;
    let row = reader
        .rows(&[(conversation, newest)], None)
        .unwrap()
        .remove(0);
    let messages = reader
        .conversation_for(conversation, &Audience::User)
        .unwrap()
        .unwrap()
        .messages
        .iter()
        .map(|m| m.id)
        .collect();
    let results = search(store, "bonjour", 50);
    let places = reader.places(None).unwrap();
    Shown {
        entries,
        row: (row.messages, row.unread, row.subject, row.snippet, row.date),
        messages,
        search: (
            results.conversations,
            results.messages,
            results
                .page
                .iter()
                .map(|c| (c.newest, c.messages))
                .collect(),
        ),
        all_mail: places.all_mail,
        unread: places.inbox.unread,
    }
}

/// A conversation of two mails, then our reply's version, which the copy
/// brings back as a `\Draft`, and a draft written on the phone: the
/// conversation counts as before, our version is linked to its draft, and
/// Brouillons shows both drafts once each.
#[test]
fn a_seeded_conversation_with_a_draft_version_counts_as_before() {
    let bench = Bench::new();
    let mut store = bench.open();
    put(&mut store, 1, &[], &["\\Inbox"]);
    let answered = put(&mut store, 2, &["\\Seen"], &["\\Inbox"]);
    let conversation = store
        .query(&crate::common::query("jeton2"), &Audience::User, 1, None)
        .unwrap()
        .page[0]
        .id;
    let before = shown(&bench, &store, conversation);

    let draft = new_draft(
        &mut store,
        &Who::user(),
        &reply(conversation, answered, "Merci"),
    );
    // Our version, kept before it is uploaded; the copy brings it back.
    let ours = Mail::new(3);
    store
        .add_version(
            draft,
            &NewVersion {
                message_id: "3@owl.example",
                bytes: &ours.raw,
                words: 1,
                written: Written::Here,
                record: None,
            },
        )
        .unwrap();
    let back = put(&mut store, 3, &["\\Seen", "\\Draft"], &["\\Draft"]);
    // One the phone wrote, then one of ours the copy brought back before
    // its version was kept (a kill between the two).
    let phone = put(&mut store, 4, &["\\Seen"], &["\\Draft"]);
    let early = put(&mut store, 5, &["\\Seen", "\\Draft"], &[]);
    store
        .add_version(
            draft,
            &NewVersion {
                message_id: "<5@owl.example>",
                bytes: &Mail::new(5).raw,
                words: 1,
                written: Written::Here,
                record: None,
            },
        )
        .unwrap();

    let after = shown(&bench, &store, conversation);
    assert_eq!(after, before, "a draft counted as a conversation's message");

    let versions = store.versions(draft).unwrap();
    assert_eq!(
        versions.iter().map(|v| v.message).collect::<Vec<_>>(),
        [Some(back), Some(early)],
        "our versions, linked when the copy brings them back"
    );
    let drafts: Vec<DraftRef> = store.drafts().unwrap().iter().map(|r| r.draft).collect();
    assert_eq!(drafts.len(), 2, "{drafts:?}");
    assert!(drafts.contains(&DraftRef::Ours(draft)));
    assert!(drafts.contains(&DraftRef::Elsewhere(phone)));
    assert_eq!(store.conversation_drafts(conversation).unwrap().len(), 2);
    let row = &store.drafts().unwrap()[0];
    assert_eq!(row.conversation, Some(conversation));

    // `in:drafts` finds them; the conversation's row takes its chip.
    let found: Vec<LocalId> = search(&store, "in:drafts", 50)
        .page
        .iter()
        .map(|c| c.newest)
        .collect();
    assert_eq!(found, [early]);
    assert_eq!(search(&store, "in:drafts", 50).messages, 3);
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    let chips = reader.list(List::AllMail, None).unwrap().entries[0].kind;
    assert!(matches!(chips, EntryKind::Conversation { chips: true, .. }));

    // A draft alone is no conversation: none of its own in the lists.
    let alone = Mail::new(6);
    let mut message = alone.message();
    message.labels = vec!["\\Draft".to_owned()];
    store.put(&message).unwrap();
    assert_eq!(shown(&bench, &store, conversation).all_mail, 1);
}

fn send<'a>(fields: &'a DraftFields, bytes: &'a [u8], recipients: &'a [String]) -> NewSend<'a> {
    NewSend {
        fields,
        message_id: "sent-1@example.org",
        bytes,
        with_bcc: None,
        from: "bob@example.org",
        recipients,
        sent_copy: SentCopy::ServerSaves,
    }
}

fn new_message(store: &mut Store) -> DraftId {
    let new = NewDraft {
        mode: DraftMode::New,
        conversation: None,
        answered: None,
        from: person("bob@example.org"),
        fields: fields("Bonjour"),
        in_reply_to: None,
        references: Vec::new(),
    };
    new_draft(store, &Who::user(), &new)
}

/// Every move the outbox's graph does not hold is refused, the entry left
/// as it was; those it holds are made. Envoyer twice finds nothing the
/// second time; sent, the draft is sent and no record is made (its
/// versions stay here); a send cut by a stop is uncertain.
#[test]
fn the_outbox_s_transitions_are_refused_when_not_in_its_graph() {
    let bench = Bench::new();
    let mut store = bench.open();
    let draft = new_message(&mut store);
    let f = fields("Bonjour");
    let recipients = vec!["ada2@example.com".to_owned()];
    let (entry, _) = store
        .enqueue(draft, &send(&f, b"the bytes", &recipients))
        .unwrap();
    assert!(matches!(
        store.enqueue(draft, &send(&f, b"the bytes", &recipients)),
        Err(DraftError::NotNow {
            state: DraftState::Sending,
            ..
        })
    ));
    let sql = bench.sql();
    for from in OutboxState::ALL {
        for to in OutboxState::ALL {
            sql.execute(
                "UPDATE outbox SET state = ?2 WHERE id = ?1",
                rusqlite::params![entry.0, from.as_str()],
            )
            .unwrap();
            let moved = store.outbox_move(entry, *to, None);
            let now = store.outbox_entry(entry).unwrap().unwrap().state;
            if from.may_become(*to) {
                assert!(moved.is_ok(), "{from} → {to}: {moved:?}");
                assert_eq!(now, *to);
            } else {
                assert!(
                    matches!(moved, Err(DraftError::Transition { .. })),
                    "{from} → {to}: {moved:?}"
                );
                assert_eq!(now, *from, "{from} → {to} moved it");
            }
        }
    }

    // Held, queued, submitted, accepted, sent: the draft is sent, and no
    // record is made (MVP: its versions are here only).
    let draft = new_message(&mut store);
    let (entry, _) = store
        .enqueue(draft, &send(&f, b"other bytes", &recipients))
        .unwrap();
    let held = store.outbox().unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].state, OutboxState::Held);
    for to in [
        OutboxState::Queued,
        OutboxState::Submitting,
        OutboxState::Accepted,
    ] {
        store.outbox_move(entry, to, None).unwrap();
    }
    let records = store.to_send().unwrap();
    let sent = store.outbox_move(entry, OutboxState::Sent, None).unwrap();
    assert_eq!(sent.from, OutboxState::Accepted);
    assert_eq!(store.to_send().unwrap(), records);
    assert_eq!(store.draft(draft).unwrap().unwrap().state, DraftState::Sent);
    let entry_now = store.outbox_entry(entry).unwrap().unwrap();
    assert_eq!(entry_now.attempts, 1);
    assert!(entry_now.accepted_at.is_some() && entry_now.sent_at.is_some());
    assert!(store.outbox().unwrap().is_empty());

    // Cancelled while held: the draft back in Brouillons.
    let draft = new_message(&mut store);
    let (entry, _) = store
        .enqueue(draft, &send(&f, b"third", &recipients))
        .unwrap();
    store
        .outbox_move(entry, OutboxState::Cancelled, None)
        .unwrap();
    assert_eq!(
        store.draft(draft).unwrap().unwrap().state,
        DraftState::Closed
    );

    // Cut by a stop while submitting: uncertain, never queued again.
    let draft = new_message(&mut store);
    let (entry, _) = store
        .enqueue(draft, &send(&f, b"fourth", &recipients))
        .unwrap();
    store.outbox_move(entry, OutboxState::Queued, None).unwrap();
    store
        .outbox_move(entry, OutboxState::Submitting, None)
        .unwrap();
    drop(store);
    let store = bench.open();
    assert_eq!(store.recovered().sends_unknown, 1);
    assert_eq!(
        store.outbox_entry(entry).unwrap().unwrap().state,
        OutboxState::Unknown
    );
}

/// A plain server's copy in Envoyés (opening.md section 3.2): appending
/// only once accepted, refused back to pending with the server's words
/// beside a mail still sent (SYNC-22), appended with the entry sent in one
/// move; never moved off its graph. A server seen filing its own: the
/// copies still to append are looked for instead. Sent found by its use,
/// else by name.
#[test]
fn a_plain_server_s_copy_goes_along_its_own_graph() {
    let bench = Bench::new();
    let mut store = bench.open();
    let draft = new_message(&mut store);
    let f = fields("Bonjour");
    let recipients = vec!["ada2@example.com".to_owned()];
    let copy = |bytes| NewSend {
        sent_copy: SentCopy::Pending,
        with_bcc: Some(b"Bcc: ada2@example.com\r\nthe bytes"),
        ..send(&f, bytes, &recipients)
    };
    let (entry, _) = store.enqueue(draft, &copy(b"the bytes")).unwrap();
    let kept = store.outbox_entry(entry).unwrap().unwrap();
    assert_eq!(kept.sent_copy, SentCopy::Pending);
    assert!(kept.blob_with_bcc.is_some());
    // Not before the server accepted the mail.
    assert!(!store.copy_appending(entry).unwrap());
    for to in [
        OutboxState::Queued,
        OutboxState::Submitting,
        OutboxState::Accepted,
    ] {
        store.outbox_move(entry, to, None).unwrap();
    }
    assert!(store.copy_appending(entry).unwrap());
    assert!(!store.copy_appending(entry).unwrap(), "appending twice");
    assert!(
        store
            .copy_refused(entry, "[OVERQUOTA] Quota exceeded")
            .unwrap()
    );
    let refused = store.outbox_entry(entry).unwrap().unwrap();
    assert_eq!(
        (refused.state, refused.sent_copy),
        (OutboxState::Accepted, SentCopy::Pending)
    );
    assert_eq!(refused.words.as_deref(), Some("[OVERQUOTA] Quota exceeded"));
    assert!(matches!(
        store.outbox_sent(entry, SentCopy::Appended),
        Err(DraftError::CopyTransition {
            from: SentCopy::Pending,
            to: SentCopy::Appended,
            ..
        })
    ));
    assert!(store.copy_appending(entry).unwrap());
    store.outbox_sent(entry, SentCopy::Appended).unwrap();
    let sent = store.outbox_entry(entry).unwrap().unwrap();
    assert_eq!(
        (sent.state, sent.sent_copy, sent.words),
        (OutboxState::Sent, SentCopy::Appended, None)
    );
    assert_eq!(store.draft(draft).unwrap().unwrap().state, DraftState::Sent);

    // The server files its own: a copy still to append is looked for.
    let other = new_message(&mut store);
    let (waiting, _) = store.enqueue(other, &copy(b"other bytes")).unwrap();
    store.server_files_copies().unwrap();
    assert_eq!(
        store.server_limits().unwrap().sent_copy,
        Some(owl_types::SentCopyBy::Server)
    );
    let looked_for = store.outbox_entry(waiting).unwrap().unwrap();
    assert_eq!(looked_for.sent_copy, SentCopy::ServerSaves);
    assert_eq!(
        store.outbox_entry(entry).unwrap().unwrap().sent_copy,
        SentCopy::Appended
    );

    // Found in Sent before any APPEND: in one move, sent with its copy
    // found, the server filing its own, a copy still owed looked for.
    let accepted = |store: &mut Store, bytes| {
        let draft = new_message(store);
        let (entry, _) = store.enqueue(draft, &copy(bytes)).unwrap();
        for to in [
            OutboxState::Queued,
            OutboxState::Submitting,
            OutboxState::Accepted,
        ] {
            store.outbox_move(entry, to, None).unwrap();
        }
        (draft, entry)
    };
    rusqlite_meta_unknown(&bench);
    let (filed_draft, filed) = accepted(&mut store, b"filed bytes");
    let (_, owed) = accepted(&mut store, b"owed bytes");
    let (_, appending) = accepted(&mut store, b"appending bytes");
    assert!(store.copy_appending(appending).unwrap());
    assert!(matches!(
        store.server_filed(appending),
        Err(DraftError::CopyTransition { .. })
    ));
    store.server_filed(filed).unwrap();
    let found = store.outbox_entry(filed).unwrap().unwrap();
    assert_eq!(
        (found.state, found.sent_copy),
        (OutboxState::Sent, SentCopy::Found)
    );
    assert_eq!(
        store.draft(filed_draft).unwrap().unwrap().state,
        DraftState::Sent
    );
    assert_eq!(
        store.server_limits().unwrap().sent_copy,
        Some(owl_types::SentCopyBy::Server)
    );
    for looked_for in [owed, appending] {
        assert_eq!(
            store.outbox_entry(looked_for).unwrap().unwrap().sent_copy,
            SentCopy::ServerSaves
        );
    }

    // Sent: by its special use first, else by name, at the top first.
    assert_eq!(store.sent_folder().unwrap(), None);
    let listed = |name, special_use| owl_store::Listed {
        name,
        special_use,
        synced: true,
    };
    store
        .mailboxes_listed(&[
            listed("INBOX", None),
            listed("INBOX.Sent", None),
            listed("Envoy&AOk-s", None),
        ])
        .unwrap();
    assert_eq!(store.sent_folder().unwrap().as_deref(), Some("INBOX.Sent"));
    store
        .mailboxes_listed(&[listed("Sent Items", None)])
        .unwrap();
    assert_eq!(store.sent_folder().unwrap().as_deref(), Some("INBOX.Sent"));
    store.mailboxes_listed(&[listed("Sent", None)]).unwrap();
    assert_eq!(store.sent_folder().unwrap().as_deref(), Some("Sent"));
    store
        .mailboxes_listed(&[listed("Envoy&AOk-s", Some("\\Sent"))])
        .unwrap();
    assert_eq!(store.sent_folder().unwrap().as_deref(), Some("Envoy&AOk-s"));
    // The settings read it by its name for people ("Les envoyés vont dans").
    let reader = owl_store::Reader::open(&bench.dir, &bench.account).unwrap();
    assert_eq!(reader.sent_folder().unwrap().as_deref(), Some("Envoyés"));
    let empty = Bench::new();
    let _written = empty.open();
    let reader = owl_store::Reader::open(&empty.dir, &empty.account).unwrap();
    assert_eq!(reader.sent_folder().unwrap(), None);
}

/// Who files the copy back to unknown, as on a new account.
fn rusqlite_meta_unknown(bench: &Bench) {
    bench
        .sql()
        .execute("UPDATE meta SET sent_copy = NULL WHERE id = 1", [])
        .unwrap();
}

/// Daily-use.md, section 5.1: a send that reaches `rejected` or
/// `not_found` is handed out once, named by its first recipient's name
/// (else their domain, never the address); handed out again only once it
/// moved and came back to such a state. Where the account appends its own
/// copy (opening.md section 3.2), `unknown` is handed out too: nothing can
/// be looked for. What waits on the account counts sends held or queued
/// and the gestures not done.
#[test]
fn a_send_stuck_is_told_once_per_state_it_reaches() {
    let bench = Bench::new();
    let mut store = bench.open();
    let draft = new_message(&mut store);
    let mut f = fields("Bonjour");
    f.to = vec![
        owl_store::Person {
            name: Some("Gérard Lenoir".to_owned()),
            address: "gerard@lenoir.example".to_owned(),
        },
        person("sophie@garnier.example"),
    ];
    f.cc = vec![person("helene@vauquois.example")];
    let recipients: Vec<String> = ["gerard@lenoir.example", "sophie@garnier.example"]
        .map(str::to_owned)
        .to_vec();
    let (entry, _) = store
        .enqueue(draft, &send(&f, b"the bytes", &recipients))
        .unwrap();
    assert_eq!(store.unsent().unwrap().sends, 1);
    assert!(store.take_stuck_sends(100, &[]).unwrap().tell.is_empty());
    let not_found = [
        OutboxState::Queued,
        OutboxState::Submitting,
        OutboxState::Unknown,
        OutboxState::Checking,
    ];
    for to in not_found {
        store.outbox_move(entry, to, None).unwrap();
        assert!(store.take_stuck_sends(150, &[]).unwrap().tell.is_empty());
    }
    assert_eq!(store.unsent().unwrap().sends, 0);
    store
        .outbox_move(entry, OutboxState::NotFound, None)
        .unwrap();
    let stuck = store.take_stuck_sends(200, &[]).unwrap();
    assert_eq!(stuck.tell.len(), 1);
    let told = &stuck.tell[0];
    assert_eq!(
        (told.entry, told.state, told.to.as_str(), told.others),
        (entry, OutboxState::NotFound, "Gérard Lenoir", 2)
    );
    assert_eq!(told.subject, "Re: Message 2");
    // Once: a second look, or the store opened again, hands it out no more.
    assert!(store.take_stuck_sends(300, &[]).unwrap().tell.is_empty());
    drop(store);
    let mut store = bench.open();
    let open = [(entry, OutboxState::NotFound)];
    let again = store.take_stuck_sends(400, &open).unwrap();
    assert!(again.tell.is_empty() && again.done.is_empty(), "{again:?}");

    // Renvoyer (a move to `queued`): the one told is done; cut after the
    // dot and not found again, told again.
    store.outbox_move(entry, OutboxState::Queued, None).unwrap();
    let moved = store.take_stuck_sends(500, &open).unwrap();
    assert_eq!(moved.done, [entry]);
    assert!(moved.tell.is_empty());
    for to in not_found.into_iter().skip(1) {
        store.outbox_move(entry, to, None).unwrap();
    }
    store
        .outbox_move(entry, OutboxState::NotFound, None)
        .unwrap();
    let stuck = store.take_stuck_sends(600, &[]).unwrap();
    assert_eq!(stuck.tell.len(), 1);
    assert_eq!(stuck.tell[0].state, OutboxState::NotFound);

    // Refused: a recipient without a name is said by their domain, never
    // by the server's words.
    let draft = new_message(&mut store);
    let f = fields("Bonjour");
    let (other, _) = store
        .enqueue(draft, &send(&f, b"other", &recipients))
        .unwrap();
    for to in [OutboxState::Queued, OutboxState::Submitting] {
        store.outbox_move(other, to, None).unwrap();
    }
    store
        .outbox_move(
            other,
            OutboxState::Rejected,
            Some("550 5.1.1 ada2@example.com"),
        )
        .unwrap();
    let stuck = store.take_stuck_sends(700, &[]).unwrap();
    assert_eq!(stuck.tell.len(), 1);
    assert_eq!(
        (
            stuck.tell[0].state,
            stuck.tell[0].to.as_str(),
            stuck.tell[0].others
        ),
        (OutboxState::Rejected, "example.com", 0)
    );

    // Uncertain where the account appends its own copy: handed out at once,
    // once; where the server files its own, only once not found.
    let draft = new_message(&mut store);
    let owed = NewSend {
        sent_copy: SentCopy::Pending,
        message_id: "sent-2@example.org",
        ..send(&f, b"owed", &recipients)
    };
    let (uncertain, _) = store.enqueue(draft, &owed).unwrap();
    for to in [
        OutboxState::Queued,
        OutboxState::Submitting,
        OutboxState::Unknown,
    ] {
        store.outbox_move(uncertain, to, None).unwrap();
    }
    let stuck = store.take_stuck_sends(800, &[]).unwrap();
    assert_eq!(stuck.tell.len(), 1);
    assert_eq!(
        (stuck.tell[0].entry, stuck.tell[0].state),
        (uncertain, OutboxState::Unknown)
    );
    assert!(store.take_stuck_sends(900, &[]).unwrap().tell.is_empty());
    // Renvoyer: the one told is done.
    store
        .outbox_move(uncertain, OutboxState::Queued, None)
        .unwrap();
    let open = [(uncertain, OutboxState::Unknown)];
    assert_eq!(
        store.take_stuck_sends(1000, &open).unwrap().done,
        [uncertain]
    );
}

/// An agent's draft stays its own through its upload (the agent's record,
/// not the user's) and through the user opening and closing it unchanged
/// (the agent may update it again); the user's first change makes it his,
/// and his uploads from then on (the maintainer's answers, 2026-11-29).
#[test]
fn an_agent_s_draft_is_the_user_s_only_once_he_changes_it() {
    let bench = Bench::new();
    let mut store = bench.open();
    let agent = agent();
    let drafts = rights(AgentsDo::Drafts);
    let draft = store
        .create_draft(
            &agent,
            &new_draft_fields(),
            &drafts,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .draft;
    let upload = upload_of(&mut store, &Who::user(), draft);
    assert_eq!(store.record_of(upload).unwrap().unwrap().who, agent);
    assert!(!store.draft(draft).unwrap().unwrap().edited_by_user);

    // Opened and closed by the user, saved as it was: still the agent's.
    let kept = store.draft(draft).unwrap().unwrap().fields;
    store.set_draft_open(draft, true).unwrap();
    store.save_draft(draft, &kept).unwrap();
    store.set_draft_open(draft, false).unwrap();
    assert!(!store.draft(draft).unwrap().unwrap().edited_by_user);
    store
        .update_draft(
            &agent,
            draft,
            &fields("Le rapport, revu"),
            &drafts,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();

    // His change: his draft, his upload, the agent refused.
    store
        .save_draft(draft, &fields("Le rapport, à ma façon"))
        .unwrap();
    assert!(store.draft(draft).unwrap().unwrap().edited_by_user);
    let upload = upload_of(&mut store, &Who::user(), draft);
    assert_eq!(store.record_of(upload).unwrap().unwrap().who, Who::user());
    assert!(matches!(
        store.update_draft(
            &agent,
            draft,
            &fields("Encore"),
            &drafts,
            &mut Pace::new(),
            Instant::now()
        ),
        Err(DraftError::Refused(Refusal::TakenOver))
    ));
}

/// An agent's record cannot hold a discard: refused, nothing recorded, the
/// draft as it was. Its own draft: recorded to be uploaded; Annuler by the
/// user removes it, waiting or sent; the agent cannot undo it (that would
/// be a discard), and loses it once the user edits it.
#[test]
fn discard_draft_is_unrecordable_for_an_agent() {
    let bench = Bench::new();
    let mut store = bench.open();
    let agent = agent();
    let tidy = rights(AgentsDo::Tidy);
    let created = store
        .create_draft(
            &agent,
            &NewDraft {
                mode: DraftMode::New,
                conversation: None,
                answered: None,
                from: person("bob@example.org"),
                fields: fields("Le rapport"),
                in_reply_to: None,
                references: Vec::new(),
            },
            &tidy,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    let draft = created.draft;
    let create = store.record_of(created.record.unwrap()).unwrap().unwrap();
    assert_eq!(create.kind, GestureKind::CreateDraft);
    assert_eq!(create.state, RecordState::Waiting);
    assert_eq!(create.draft, Some(draft));
    let records = |store: &Store| store.waiting().unwrap().len();
    let waiting = records(&store);

    let refused = store.discard_draft(&agent, draft, &tidy);
    assert!(
        matches!(
            refused,
            Err(DraftError::Refused(Refusal::NeverForAgents(
                GestureKind::DiscardDraft
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(records(&store), waiting);
    assert_eq!(
        store.draft(draft).unwrap().unwrap().state,
        DraftState::Closed
    );
    // Its undo would be a discard: refused to the agent too.
    assert!(store.undo(&agent, &tidy).is_err());
    assert_eq!(
        store.record_of(create.id).unwrap().unwrap().state,
        RecordState::Waiting
    );

    // Without the right, no draft.
    let read_only = rights(AgentsDo::Read);
    assert!(matches!(
        store.create_draft(
            &agent,
            &new_draft_fields(),
            &read_only,
            &mut Pace::new(),
            Instant::now()
        ),
        Err(DraftError::Refused(Refusal::NotAllowed { .. }))
    ));

    // The user's Annuler on the waiting one: cancelled, the draft gone.
    let undone = store.undo(&Who::user(), &tidy).unwrap();
    assert_eq!(undone.how, UndoneHow::Cancelled);
    assert_eq!(undone.to_string(), "Undone: a draft prepared by secretaire");
    assert_eq!(
        store.draft(draft).unwrap().unwrap().state,
        DraftState::Discarded
    );
    assert!(store.drafts().unwrap().is_empty());

    // One uploaded already: Annuler is the user's discard.
    let created = store
        .create_draft(
            &agent,
            &new_draft_fields(),
            &tidy,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    mark_done(&bench, created.record.unwrap());
    let undone = store.undo(&Who::user(), &tidy).unwrap();
    let UndoneHow::Reversed(discard) = undone.how else {
        panic!("{undone:?}");
    };
    let discard = store.record_of(discard).unwrap().unwrap();
    assert_eq!(discard.kind, GestureKind::DiscardDraft);
    assert_eq!(discard.who.actor, Actor::User);
    assert_eq!(discard.state, RecordState::Waiting);
    assert_eq!(
        store.draft(created.draft).unwrap().unwrap().state,
        DraftState::Discarded
    );

    // The user edits the agent's next draft: its own no more.
    let created = store
        .create_draft(
            &agent,
            &new_draft_fields(),
            &tidy,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    store
        .save_draft(created.draft, &fields("Le rapport, relu"))
        .unwrap();
    let draft = store.draft(created.draft).unwrap().unwrap();
    assert!(draft.edited_by_user);
    assert!(matches!(
        store.update_draft(
            &agent,
            created.draft,
            &fields("Encore"),
            &tidy,
            &mut Pace::new(),
            Instant::now()
        ),
        Err(DraftError::Refused(Refusal::TakenOver))
    ));

    // "Tout couper": its drafts not yet uploaded go with its records, but
    // the one the user made his.
    let edited = created;
    let created = store
        .create_draft(
            &agent,
            &new_draft_fields(),
            &tidy,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    assert_eq!(
        store.cancel_agents().unwrap(),
        [edited.record.unwrap(), created.record.unwrap()]
    );
    assert_eq!(
        store.draft(created.draft).unwrap().unwrap().state,
        DraftState::Discarded
    );
    assert_eq!(
        store.draft(edited.draft).unwrap().unwrap().state,
        DraftState::Closed
    );
}

fn new_draft_fields() -> NewDraft {
    NewDraft {
        mode: DraftMode::New,
        conversation: None,
        answered: None,
        from: person("bob@example.org"),
        fields: fields("Le rapport"),
        in_reply_to: None,
        references: Vec::new(),
    }
}

/// The sender's work, played: the record went and the server took it.
/// The daemon's upload: a version built and recorded, its own marker.
fn upload_of(store: &mut Store, who: &Who, draft: DraftId) -> RecordId {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let marker = format!("upload.{n}@owl.example");
    store
        .record_version(who, draft, &marker, b"Subject: x\r\n\r\nx\r\n", 1)
        .unwrap()
        .0
        .record
}

fn mark_done(bench: &Bench, record: RecordId) {
    bench
        .sql()
        .execute(
            "UPDATE journal SET state = 'done' WHERE id = ?1",
            [record.0],
        )
        .unwrap();
}

/// Supprimer: the draft gone at once; never on the server, its record done
/// at once. Annuler then: the record cancelled, the draft back. On the
/// server, after its record was sent: the draft back without its
/// base, its last version uploaded again as a new draft.
#[test]
fn a_discard_undone_brings_the_draft_back() {
    let bench = Bench::new();
    let mut store = bench.open();
    let user = Who::user();
    let tidy = rights(AgentsDo::Tidy);
    let draft = new_message(&mut store);
    store.set_draft_open(draft, false).unwrap();
    let discarded = store.discard_draft(&user, draft, &tidy).unwrap();
    assert_eq!(
        store.draft(draft).unwrap().unwrap().state,
        DraftState::Discarded
    );
    assert!(store.drafts().unwrap().is_empty());
    // Never on the server: done at once, holding back no record after it
    // (#112).
    assert_eq!(
        store.record_of(discarded.record).unwrap().unwrap().state,
        RecordState::Done
    );
    assert!(store.waiting().unwrap().is_empty());
    let undone = store.undo(&user, &tidy).unwrap();
    assert_eq!(undone.how, UndoneHow::Cancelled);
    assert_eq!(undone.to_string(), "Undone: a draft discarded");
    assert_eq!(
        store.record_of(discarded.record).unwrap().unwrap().state,
        RecordState::Cancelled
    );
    assert_eq!(
        store.draft(draft).unwrap().unwrap().state,
        DraftState::Closed
    );

    // On the server since: its versions are in the Trash.
    let version = store
        .add_version(
            draft,
            &NewVersion {
                message_id: "v1@example.org",
                bytes: b"version one",
                words: 1,
                written: Written::Here,
                record: None,
            },
        )
        .unwrap();
    store
        .version_on_server(
            draft,
            version,
            &owl_store::Base::Gmail(owl_types::GmMsgId(42)),
        )
        .unwrap();
    let base = store.draft(draft).unwrap().unwrap();
    assert!(base.base.is_some() && !base.changed_since_base);
    let discarded = store.discard_draft(&user, draft, &tidy).unwrap();
    assert_eq!(store.waiting().unwrap(), [discarded.record]);
    mark_done(&bench, discarded.record);
    let undone = store.undo(&user, &tidy).unwrap();
    let UndoneHow::Reversed(upload) = undone.how else {
        panic!("{undone:?}");
    };
    let upload = store.record_of(upload).unwrap().unwrap();
    assert_eq!(upload.kind, GestureKind::SaveDraft);
    assert_eq!(upload.state, RecordState::Waiting);
    assert_eq!(upload.draft, Some(draft));
    let back = store.draft(draft).unwrap().unwrap();
    assert_eq!(back.state, DraftState::Closed);
    assert_eq!(back.base, None);
    assert!(back.changed_since_base);
    // Annuler goes further back, never redoes.
    assert!(store.undo(&user, &tidy).is_err());
}

/// A newer upload of a draft cancels the one still waiting: only the
/// newest version goes (SYNC-41).
#[test]
fn a_newer_save_draft_cancels_the_waiting_one() {
    let bench = Bench::new();
    let mut store = bench.open();
    let user = Who::user();
    let draft = new_message(&mut store);
    let other = new_message(&mut store);
    let first = upload_of(&mut store, &user, draft);
    let elsewhere = upload_of(&mut store, &user, other);
    store.save_draft(draft, &fields("Bonjour, encore")).unwrap();
    let second = upload_of(&mut store, &user, draft);
    assert_eq!(
        store.record_of(first).unwrap().unwrap().state,
        RecordState::Cancelled
    );
    assert_eq!(store.waiting().unwrap(), [elsewhere, second]);
    let second = store.record_of(second).unwrap().unwrap();
    assert_eq!(second.kind, GestureKind::SaveDraft);
    assert!(!second.undoable);
    // Not undoable: Annuler finds nothing.
    assert!(store.undo(&user, &rights(AgentsDo::Tidy)).is_err());
}

/// An agent's `create_draft` and `update_draft` hold no version: each
/// ends with nothing to send, never an older version again in its place,
/// and the draft, changed, is due to be built and uploaded as any other.
#[test]
fn an_agent_s_records_upload_no_version_of_their_own() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let agent = agent();
    let drafts = rights(AgentsDo::Drafts);
    let created = store
        .create_draft(
            &agent,
            &new_draft_fields(),
            &drafts,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    let draft = created.draft;
    assert!(
        store
            .draft_upload(created.record.unwrap())
            .unwrap()
            .is_none()
    );
    mark_done(&bench, created.record.unwrap());
    let (version, _) = store
        .record_version(
            &Who::user(),
            draft,
            "<v1@example.org>",
            b"Subject: x\r\n\r\nx\r\n",
            1,
        )
        .unwrap();
    assert!(store.draft_upload(version.record).unwrap().is_some());
    mark_done(&bench, version.record);
    let updated = store
        .update_draft(
            &agent,
            draft,
            &fields("Le rapport, v2"),
            &drafts,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    assert!(store.draft_upload(updated.record).unwrap().is_none());
    mark_done(&bench, updated.record);
    assert!(store.draft(draft).unwrap().unwrap().changed_since_base);
    assert_eq!(store.drafts_due(i64::MAX / 2).unwrap(), [draft]);
}

/// A draft's files, versions and sends are blobs the start's sweep keeps,
/// read back by their hash; text past 512 KiB is refused.
#[test]
fn drafts_blobs_are_kept() {
    let bench = Bench::new();
    let mut store = bench.open();
    let draft = new_message(&mut store);
    let attachment = store
        .attach(
            &Actor::User,
            draft,
            "devis.pdf",
            "application/pdf",
            b"%PDF-1.7 devis",
        )
        .unwrap();
    store
        .add_version(
            draft,
            &NewVersion {
                message_id: "v1@example.org",
                bytes: b"version one",
                words: 1,
                written: Written::Here,
                record: None,
            },
        )
        .unwrap();
    let f = fields("Bonjour");
    let recipients = vec!["ada2@example.com".to_owned()];
    store
        .enqueue(
            draft,
            &NewSend {
                with_bcc: Some(&b"Bcc: x@example.org\r\nthe bytes"[..]),
                ..send(&f, b"the bytes", &recipients)
            },
        )
        .unwrap();
    let kept = store.draft(draft).unwrap().unwrap();
    assert_eq!(kept.attachments.len(), 1);
    assert_eq!(kept.attachments[0].id, attachment);
    drop(store);

    let store = bench.open();
    assert_eq!(store.recovered().draft_blobs, 4);
    assert_eq!(store.recovered().orphans_swept, 0);
    let hash = &store.draft(draft).unwrap().unwrap().attachments[0].blob;
    assert_eq!(
        store.draft_blob(hash).unwrap().as_deref(),
        Some(&b"%PDF-1.7 devis"[..])
    );
    drop(store);
    let mut store = bench.open();
    let long = fields(&"a".repeat(owl_store::MAX_TEXT + 1));
    let draft = new_message(&mut store);
    assert!(matches!(
        store.save_draft(draft, &long),
        Err(DraftError::TooLong { .. })
    ));
}

/// Section 4's "when" (SYNC-12, SYNC-50): nothing where drafts stay here;
/// a closed draft at once, an open one once still for 30 seconds; one
/// whose upload waits, not again; one in step with its base, never.
#[test]
fn a_draft_s_upload_is_due_when_still_or_closed() {
    let bench = Bench::new();
    let mut store = bench.open();
    let draft = new_message(&mut store);
    let saved = store.draft(draft).unwrap().unwrap().saved_at;
    let still = saved + owl_store::IDLE;
    assert!(store.drafts_due(still).unwrap().is_empty(), "not known yet");
    store.set_server_drafts(false).unwrap();
    assert!(store.drafts_due(still).unwrap().is_empty(), "kept here");
    store.set_server_drafts(true).unwrap();
    // Open, just changed: not yet; still for 30 seconds: due.
    assert!(store.drafts_due(saved + 1).unwrap().is_empty());
    assert_eq!(store.drafts_due(still).unwrap(), [draft]);
    // Its upload recorded: not again while it waits.
    let (recorded, number) = store
        .record_version(
            &Who::user(),
            draft,
            "<v1@example.org>",
            b"Subject: x\r\n\r\nx\r\n",
            1,
        )
        .unwrap();
    assert!(store.drafts_due(still).unwrap().is_empty());
    assert_eq!(store.waiting().unwrap(), [recorded.record]);
    // On the server, in step: never due, closed or not.
    store
        .version_appended(draft, number, &Base::Gmail(owl_types::GmMsgId(7)), Some(70))
        .unwrap();
    mark_done(&bench, recorded.record);
    store.set_draft_open(draft, false).unwrap();
    let kept = store.draft(draft).unwrap().unwrap();
    assert!(!kept.changed_since_base, "{kept:?}");
    assert!(store.drafts_due(still).unwrap().is_empty());
    // Changed, then closed: at once.
    store.save_draft(draft, &fields("Bonjour, encore")).unwrap();
    let saved = store.draft(draft).unwrap().unwrap().saved_at;
    assert_eq!(store.drafts_due(saved).unwrap(), [draft]);
}

/// #236: a copy of a draft may be on the server unknown to the store: a
/// version built here, never confirmed, whose upload went. A send's end
/// and Supprimer then leave a record for the sender to look, and the
/// upload's own record, its draft ended, is told what to look for. An
/// upload cancelled before it went left nothing there: nothing waits.
#[test]
fn an_unconfirmed_upload_makes_the_draft_s_end_look_on_the_server() {
    let bench = Bench::new();
    let mut store = bench.open();
    let user = Who::user();
    let tidy = rights(AgentsDo::Tidy);
    let bytes = b"Subject: x\r\n\r\nx\r\n";
    let state_of = |store: &Store, record| store.record_of(record).unwrap().unwrap().state;

    let never_sent = new_message(&mut store);
    store
        .record_version(&user, never_sent, "<w1@example.org>", bytes, 1)
        .unwrap();
    assert_eq!(store.record_sent_draft(never_sent).unwrap(), None);
    let discarded = store.discard_draft(&user, never_sent, &tidy).unwrap();
    assert_eq!(state_of(&store, discarded.record), RecordState::Done);
    assert!(store.waiting().unwrap().is_empty());

    // The APPEND sent, its answer lost.
    let draft = new_message(&mut store);
    let (upload, number) = store
        .record_version(&user, draft, "<v1@example.org>", bytes, 1)
        .unwrap();
    store.begin(upload.record).unwrap().unwrap();
    assert_eq!(store.sending_cut().unwrap(), 1);
    assert_eq!(state_of(&store, upload.record), RecordState::Checking);
    assert_eq!(store.ended_upload(upload.record).unwrap(), None, "live");
    // Its record ended without finding where it is.
    mark_done(&bench, upload.record);
    let discarded = store.discard_draft(&user, draft, &tidy).unwrap();
    assert_ne!(state_of(&store, discarded.record), RecordState::Done);
    let (of, version) = store.ended_upload(upload.record).unwrap().unwrap();
    assert_eq!(of, draft);
    assert_eq!(
        (version.number, version.message_id.as_str(), version.size),
        (number, "v1@example.org", bytes.len() as u64)
    );
    assert!(version.here && version.server.is_none());
    assert_eq!(store.server_versions(draft).unwrap(), [version]);
    // Its copy found and moved: nothing more to look for.
    store.version_trashed(draft, number).unwrap();
    assert_eq!(store.ended_upload(upload.record).unwrap(), None);
    assert_eq!(store.record_sent_draft(draft).unwrap(), None);
}

/// #237 (writing.md section 4): a version counts in the day's uploads once
/// the server took it, though it has not said where it is; built only, it
/// does not; its place known later, it counts once.
#[test]
fn a_version_the_server_took_counts_in_the_day_s_uploads() {
    let bench = Bench::new();
    let mut store = bench.open();
    let bytes = b"Subject: x\r\n\r\nx\r\n";
    let size = bytes.len() as u64;
    let draft = new_message(&mut store);
    let (_, number) = store
        .record_version(&Who::user(), draft, "<v1@example.org>", bytes, 1)
        .unwrap();
    assert_eq!(store.uploaded_since(0).unwrap(), 0, "built, not gone");
    store.version_taken(draft, number).unwrap();
    assert_eq!(store.uploaded_since(0).unwrap(), size);
    assert_eq!(
        store.uploaded_since(i64::MAX / 2).unwrap(),
        0,
        "not today's"
    );
    store
        .version_appended(draft, number, &Base::Gmail(owl_types::GmMsgId(77)), None)
        .unwrap();
    assert_eq!(store.uploaded_since(0).unwrap(), size, "once");
}

/// The user's draft as the composer opens it, with what the opening puts
/// there and nothing of his.
fn opened(store: &mut Store, draft: &NewDraft) -> DraftId {
    store
        .create_draft(
            &Who::user(),
            draft,
            &rights(AgentsDo::Drafts),
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .draft
}

fn state(store: &Store, draft: DraftId) -> DraftState {
    store.draft(draft).unwrap().unwrap().state
}

/// A draft the user never changed (writing.md section 4, #234), whatever
/// its opening put there (a reply's recipient and subject, a forward's
/// file): never due, open or closed, and no draft left once its composer
/// closes. Saved as it is, its signature left out, or its format alone
/// changed: still untouched.
#[test]
fn an_untouched_draft_is_never_due_and_ends_when_closed() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let late = i64::MAX / 2;
    let draft = opened(&mut store, &new_draft_fields());
    store
        .attach_opening(draft, "plan.txt", "text/plain", b"forwarded")
        .unwrap();
    assert_eq!(state(&store, draft), DraftState::Open);
    assert_eq!(store.draft(draft).unwrap().unwrap().attachments.len(), 1);
    assert!(store.drafts_due(late).unwrap().is_empty());
    store.save_draft(draft, &fields("Le rapport")).unwrap();
    let plain = DraftFields {
        signed: true,
        formats: Some("[]".to_owned()),
        ..fields("Le rapport")
    };
    store.save_draft(draft, &plain).unwrap();
    assert!(store.drafts_due(late).unwrap().is_empty());

    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Discarded);
    assert!(store.drafts().unwrap().is_empty());
    assert!(store.drafts_due(late).unwrap().is_empty());
    assert!(store.waiting().unwrap().is_empty(), "no record of it");
    assert!(store.versions(draft).unwrap().is_empty());
}

/// Something of the user's own makes the draft one to keep and to upload:
/// a recipient, the subject, the text, a file added, each alone. Closed,
/// it is kept and due at once.
#[test]
fn a_draft_s_first_change_makes_it_one_to_keep_and_upload() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let late = i64::MAX / 2;
    let new = new_draft_fields();
    type Change = fn(&mut Store, DraftId, &DraftFields);
    let changes: [Change; 4] = [
        |store, draft, opened| {
            let to = vec![person("ada2@example.com"), person("jean@example.com")];
            let fields = DraftFields {
                to,
                ..opened.clone()
            };
            store.save_draft(draft, &fields).unwrap();
        },
        |store, draft, opened| {
            let fields = DraftFields {
                subject: "Re: autre chose".to_owned(),
                ..opened.clone()
            };
            store.save_draft(draft, &fields).unwrap();
        },
        |store, draft, opened| {
            let fields = DraftFields {
                text: "Le rapport, lu".to_owned(),
                ..opened.clone()
            };
            store.save_draft(draft, &fields).unwrap();
        },
        |store, draft, _| {
            store
                .attach(&Actor::User, draft, "plan.txt", "text/plain", b"un plan")
                .unwrap();
        },
    ];
    for change in changes {
        let draft = opened(&mut store, &new);
        store
            .attach_opening(draft, "joint.txt", "text/plain", b"forwarded")
            .unwrap();
        assert!(store.drafts_due(late).unwrap().is_empty());
        change(&mut store, draft, &new.fields);
        assert_eq!(store.drafts_due(late).unwrap(), [draft]);
        store.set_draft_open(draft, false).unwrap();
        assert_eq!(state(&store, draft), DraftState::Closed);
        assert_eq!(store.drafts_due(0).unwrap(), [draft], "closed: at once");
        // Out of the next round's way.
        store
            .discard_draft(&Who::user(), draft, &rights(AgentsDo::Tidy))
            .unwrap();
    }
}

/// A new mail as the composer opens it: nothing in it.
fn blank() -> NewDraft {
    NewDraft {
        fields: DraftFields::default(),
        ..new_draft_fields()
    }
}

/// A version of the draft confirmed on the server, its base. Its number.
fn on_server(store: &mut Store, draft: DraftId, id: u64) -> u32 {
    let version = store
        .add_version(
            draft,
            &NewVersion {
                message_id: &format!("v{id}@example.org"),
                bytes: b"a version",
                words: 1,
                written: Written::Here,
                record: None,
            },
        )
        .unwrap();
    store
        .version_on_server(
            draft,
            version,
            &owl_store::Base::Gmail(owl_types::GmMsgId(id)),
        )
        .unwrap();
    version
}

/// An empty draft is never kept (writing.md section 4, #274), whether or
/// not something was typed in it: with nothing of the user's own in it, it
/// is not due and ends when its composer closes. A new mail typed in then
/// erased; a reply back as its opening made it, its recipient taken off,
/// or with nothing left at all; a forward whose own file was taken off, or
/// with a file of the user's added then removed.
#[test]
fn an_empty_draft_is_never_kept_whatever_was_typed() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let late = i64::MAX / 2;
    let reply = new_draft_fields();
    let typed = |opening: &NewDraft| DraftFields {
        to: vec![person("ada2@example.com"), person("jean@example.com")],
        subject: "Autre chose".to_owned(),
        text: "Bonjour,\n\nLe rapport".to_owned(),
        ..opening.fields.clone()
    };
    type Emptied = fn(&mut Store, DraftId, &DraftFields);
    let cases: [(NewDraft, Emptied); 6] = [
        // A new mail: what was typed is erased, a line break left.
        (blank(), |store, draft, _| {
            let fields = DraftFields {
                text: " \n".to_owned(),
                ..DraftFields::default()
            };
            store.save_draft(draft, &fields).unwrap();
        }),
        // A reply back as it opened: its recipient, "Re: " and its quote.
        (reply.clone(), |store, draft, opening| {
            store.save_draft(draft, opening).unwrap();
        }),
        // Its recipient taken off, nothing put instead.
        (reply.clone(), |store, draft, opening| {
            let fields = DraftFields {
                to: Vec::new(),
                ..opening.clone()
            };
            store.save_draft(draft, &fields).unwrap();
        }),
        // Everything erased, the quote too.
        (reply.clone(), |store, draft, _| {
            store.save_draft(draft, &DraftFields::default()).unwrap();
        }),
        // A forward: its own file taken off.
        (reply.clone(), |store, draft, opening| {
            store.save_draft(draft, opening).unwrap();
            let file = store.draft(draft).unwrap().unwrap().attachments[0].id;
            store.detach(&Actor::User, draft, file).unwrap();
        }),
        // A file of the user's attached, then taken off.
        (reply.clone(), |store, draft, opening| {
            store.save_draft(draft, opening).unwrap();
            let file = store
                .attach(&Actor::User, draft, "plan.txt", "text/plain", b"un plan")
                .unwrap();
            assert_eq!(store.drafts_due(i64::MAX / 2).unwrap(), [draft]);
            store.detach(&Actor::User, draft, file).unwrap();
        }),
    ];
    for (n, (opening, emptied)) in cases.into_iter().enumerate() {
        let draft = opened(&mut store, &opening);
        store
            .attach_opening(draft, "joint.txt", "text/plain", b"forwarded")
            .unwrap();
        store.save_draft(draft, &typed(&opening)).unwrap();
        assert_eq!(store.drafts_due(late).unwrap(), [draft], "case {n}: typed");
        emptied(&mut store, draft, &opening.fields);
        assert!(store.drafts_due(late).unwrap().is_empty(), "case {n}");
        store.set_draft_open(draft, false).unwrap();
        assert_eq!(state(&store, draft), DraftState::Discarded, "case {n}");
        assert!(store.drafts().unwrap().is_empty(), "case {n}");
        assert!(store.drafts_due(late).unwrap().is_empty(), "case {n}");
        assert!(store.waiting().unwrap().is_empty(), "case {n}: no record");
    }

    // The quote rewritten is the user's text: kept.
    let draft = opened(&mut store, &reply);
    store.save_draft(draft, &fields("Le rapp")).unwrap();
    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Closed);
    assert_eq!(store.drafts_due(0).unwrap(), [draft]);
}

/// An empty draft whose earlier version reached the server (#274): when
/// its composer closes, that version goes to the Trash as a discarded
/// draft's does, by a record of the user's that waits at once and that
/// Annuler does not pick. An upload still waiting is cancelled, and
/// nothing is recorded for a draft that never left.
#[test]
fn an_empty_draft_s_version_on_the_server_goes_to_the_trash() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let user = Who::user();
    let new = blank();
    let typed = fields("Le rapport");

    let draft = opened(&mut store, &new);
    store.save_draft(draft, &typed).unwrap();
    let _ = on_server(&mut store, draft, 42);
    store.save_draft(draft, &new.fields).unwrap();
    assert!(
        store.drafts_due(i64::MAX / 2).unwrap().is_empty(),
        "an empty version is not uploaded"
    );
    // The upload of what was typed before, still waiting.
    let upload = upload_of(&mut store, &user, draft);
    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Discarded);
    assert!(store.drafts().unwrap().is_empty());
    assert_eq!(
        store.record_of(upload).unwrap().unwrap().state,
        RecordState::Cancelled
    );
    let [record] = store.waiting().unwrap()[..] else {
        panic!("{:?}", store.waiting().unwrap());
    };
    let record = store.record_of(record).unwrap().unwrap();
    assert_eq!(record.kind, GestureKind::DiscardDraft);
    assert_eq!(record.draft, Some(draft));
    assert_eq!(record.who, user);
    assert!(
        store.undo(&user, &rights(AgentsDo::Tidy)).is_err(),
        "not Annuler's"
    );
    assert!(store.drafts_due(0).unwrap().is_empty());

    // Never on the server: its waiting upload cancelled, and no record.
    let local = opened(&mut store, &new);
    store.save_draft(local, &typed).unwrap();
    let upload = upload_of(&mut store, &user, local);
    store.save_draft(local, &new.fields).unwrap();
    store.set_draft_open(local, false).unwrap();
    assert_eq!(state(&store, local), DraftState::Discarded);
    assert_eq!(
        store.record_of(upload).unwrap().unwrap().state,
        RecordState::Cancelled
    );
    assert_eq!(store.waiting().unwrap().len(), 1, "the first draft's only");
}

/// A draft that ended empty with a version on the server, under a composer
/// still on it (#238, #274): typed in again, it exists again. Its record
/// still waiting is cancelled and the version stays its base; the record
/// gone, the version is in the Trash and the draft's next upload is a new
/// draft.
#[test]
fn a_draft_ended_empty_with_a_version_on_the_server_comes_back() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let new = blank();
    let typed = fields("Tapé depuis");
    let ended = |store: &mut Store, id: u64| {
        let draft = opened(store, &new);
        store.save_draft(draft, &fields("Le rapport")).unwrap();
        let version = on_server(store, draft, id);
        store.save_draft(draft, &new.fields).unwrap();
        let before = store.waiting().unwrap();
        assert_eq!(store.close_open_drafts().unwrap(), 1);
        assert_eq!(state(store, draft), DraftState::Discarded);
        let record = *store.waiting().unwrap().last().unwrap();
        assert!(!before.contains(&record));
        (draft, record, version)
    };

    // The record still waiting: cancelled, the version stays the base.
    let (draft, record, _) = ended(&mut store, 42);
    store.save_draft(draft, &typed).unwrap();
    assert_eq!(state(&store, draft), DraftState::Open);
    assert_eq!(
        store.record_of(record).unwrap().unwrap().state,
        RecordState::Cancelled
    );
    assert!(store.waiting().unwrap().is_empty());
    let back = store.draft(draft).unwrap().unwrap();
    assert_eq!(back.fields.text, typed.text);
    assert!(back.base.is_some() && back.changed_since_base);
    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Closed);
    assert_eq!(store.drafts_due(0).unwrap(), [draft]);
    let first = draft;

    // The record gone: opened again, the draft is open and empty, without
    // a base; it ends again without a record, and a save brings it back.
    let (draft, record, version) = ended(&mut store, 43);
    // The sender's work, played: the version moved, the record done.
    store.version_trashed(draft, version).unwrap();
    mark_done(&bench, record);
    store.set_draft_open(draft, true).unwrap();
    assert_eq!(state(&store, draft), DraftState::Open);
    assert_eq!(store.draft(draft).unwrap().unwrap().base, None);
    assert_eq!(store.drafts_due(i64::MAX / 2).unwrap(), [first], "empty");
    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Discarded);
    assert!(store.waiting().unwrap().is_empty());
    store.save_draft(draft, &typed).unwrap();
    assert_eq!(state(&store, draft), DraftState::Open);
    let back = store.draft(draft).unwrap().unwrap();
    assert_eq!(back.base, None);
    assert!(back.changed_since_base);
    assert_eq!(store.drafts_due(i64::MAX / 2).unwrap(), [first, draft]);
}

/// A draft an agent wrote is not concerned (#274): with nothing in it, and
/// the user's composer opened and closed on it, it stays.
#[test]
fn an_agent_s_empty_draft_stays() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let created = store
        .create_draft(
            &agent(),
            &blank(),
            &rights(AgentsDo::Drafts),
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    mark_done(&bench, created.record.unwrap());
    let draft = created.draft;
    store.set_draft_open(draft, true).unwrap();
    assert_eq!(state(&store, draft), DraftState::Open);
    // The user's own save of it, empty still.
    let spaced = DraftFields {
        text: "\n".to_owned(),
        ..DraftFields::default()
    };
    store.save_draft(draft, &spaced).unwrap();
    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Closed);
    assert_eq!(store.drafts().unwrap().len(), 1);
}

/// The drafts left open when no composer is on any (#238): each closed as
/// its composer's closing would, the one never changed ended, the others
/// kept and due at once; a draft already closed is as it was.
#[test]
fn the_drafts_left_open_are_closed_as_a_composer_closes_them() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let new = new_draft_fields();
    let written = |store: &mut Store| {
        let draft = opened(store, &new);
        let fields = DraftFields {
            text: "Le rapport, lu".to_owned(),
            ..new.fields.clone()
        };
        store.save_draft(draft, &fields).unwrap();
        draft
    };
    let (left, closed) = (written(&mut store), written(&mut store));
    store.set_draft_open(closed, false).unwrap();
    let untouched = opened(&mut store, &new);

    assert_eq!(store.close_open_drafts().unwrap(), 2);
    assert_eq!(state(&store, left), DraftState::Closed);
    assert_eq!(state(&store, closed), DraftState::Closed);
    assert_eq!(state(&store, untouched), DraftState::Discarded);
    let mut due = store.drafts_due(0).unwrap();
    due.sort();
    assert_eq!(due, [left, closed], "closed: at once");
    assert_eq!(store.close_open_drafts().unwrap(), 0, "none is left open");
}

/// A draft that ended untouched under a composer still on it (the link
/// cut, the background process started again; #238) loses nothing: opened
/// again it is as it was, and a save brings it back with what the composer
/// holds, kept and due. A draft the user discarded is not brought back so.
#[test]
fn a_draft_ended_untouched_comes_back_for_the_composer_still_on_it() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let late = i64::MAX / 2;
    let new = new_draft_fields();
    let typed = DraftFields {
        text: "Tapé depuis".to_owned(),
        ..new.fields.clone()
    };

    // Opened again, named: open and untouched, as before it ended.
    let draft = opened(&mut store, &new);
    assert_eq!(store.close_open_drafts().unwrap(), 1);
    assert_eq!(state(&store, draft), DraftState::Discarded);
    store.set_draft_open(draft, true).unwrap();
    assert_eq!(state(&store, draft), DraftState::Open);
    assert!(
        store.drafts_due(late).unwrap().is_empty(),
        "still untouched"
    );
    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Discarded);

    // Saved without being opened again: back, open, with the text typed.
    store.save_draft(draft, &typed).unwrap();
    assert_eq!(state(&store, draft), DraftState::Open);
    assert_eq!(store.draft(draft).unwrap().unwrap().fields.text, typed.text);
    assert_eq!(store.drafts_due(late).unwrap(), [draft]);
    store.set_draft_open(draft, false).unwrap();
    assert_eq!(state(&store, draft), DraftState::Closed);
    assert_eq!(store.drafts_due(0).unwrap(), [draft], "closed: at once");

    // Supprimer's is the user's: a save does not undo it.
    let gone = opened(&mut store, &new);
    store
        .discard_draft(&Who::user(), gone, &rights(AgentsDo::Tidy))
        .unwrap();
    assert!(matches!(
        store.save_draft(gone, &typed),
        Err(DraftError::NotNow { .. })
    ));
    assert_eq!(state(&store, gone), DraftState::Discarded);
}

/// The user's Envoyer and Supprimer are his too: a send cancelled and a
/// discard undone leave a draft that stays, and goes to the server, though
/// he wrote nothing in it.
#[test]
fn an_untouched_draft_sent_or_discarded_then_brought_back_stays() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let new = new_draft_fields();
    let recipients = vec!["ada2@example.com".to_owned()];

    let sent = opened(&mut store, &new);
    let (entry, _) = store
        .enqueue(sent, &send(&new.fields, b"the bytes", &recipients))
        .unwrap();
    store
        .outbox_move(entry, OutboxState::Cancelled, None)
        .unwrap();
    assert_eq!(state(&store, sent), DraftState::Closed);
    assert_eq!(store.drafts_due(0).unwrap(), [sent]);
    store.set_draft_open(sent, true).unwrap();
    store.set_draft_open(sent, false).unwrap();
    assert_eq!(state(&store, sent), DraftState::Closed);

    let user = Who::user();
    let tidy = rights(AgentsDo::Tidy);
    let dropped = opened(&mut store, &new);
    let discarded = store.discard_draft(&user, dropped, &tidy).unwrap();
    assert_eq!(state(&store, dropped), DraftState::Discarded);
    assert_eq!(store.undo(&user, &tidy).unwrap().record, discarded.record);
    assert_eq!(state(&store, dropped), DraftState::Closed);
    assert_eq!(store.drafts_due(0).unwrap(), [sent, dropped]);
}

/// "Tout couper" (writing.md section 13, #187): each agent's draft the
/// user did not edit is discarded as Supprimer does, by the user: on the
/// server, its record waits to move it to the Trash; never there, done at
/// once; an upload on its way, it waits behind it. The one he edited stays
/// his, and the drafts' pass finds no other to upload.
#[test]
fn the_kill_switch_discards_an_agent_s_draft_he_did_not_edit() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_server_drafts(true).unwrap();
    let agent = agent();
    let drafts = rights(AgentsDo::Drafts);
    let create = |store: &mut Store| {
        let created = store
            .create_draft(
                &agent,
                &new_draft_fields(),
                &drafts,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap();
        mark_done(&bench, created.record.unwrap());
        created.draft
    };
    // On the server.
    let uploaded = create(&mut store);
    let version = store
        .add_version(
            uploaded,
            &NewVersion {
                message_id: "v1@example.org",
                bytes: b"version one",
                words: 1,
                written: Written::Here,
                record: None,
            },
        )
        .unwrap();
    store
        .version_on_server(uploaded, version, &Base::Gmail(owl_types::GmMsgId(42)))
        .unwrap();
    // Its upload recorded, not yet sent.
    let waiting = create(&mut store);
    let upload = upload_of(&mut store, &Who::user(), waiting);
    assert_eq!(
        store.record_of(upload).unwrap().unwrap().who.actor,
        Actor::Agent(AgentName::new("secretaire").unwrap())
    );
    // Its upload on its way.
    let out = create(&mut store);
    let sending = upload_of(&mut store, &Who::user(), out);
    bench
        .sql()
        .execute(
            "UPDATE journal SET state = 'sending' WHERE id = ?1",
            [sending.0],
        )
        .unwrap();
    // The user's now.
    let edited = create(&mut store);
    store
        .save_draft(edited, &fields("Le rapport, relu"))
        .unwrap();
    store.set_draft_open(edited, false).unwrap();

    let cut = store.cut_off_agents(&Who::user()).unwrap();
    assert_eq!(cut.cancelled, [upload]);
    assert_eq!(cut.discarded.len(), 3, "{cut:?}");
    let discards: Vec<_> = cut
        .discarded
        .iter()
        .map(|r| store.record_of(*r).unwrap().unwrap())
        .collect();
    for (discard, draft) in discards.iter().zip([uploaded, waiting, out]) {
        assert_eq!(discard.kind, GestureKind::DiscardDraft);
        assert_eq!(discard.who.actor, Actor::User);
        assert_eq!(discard.draft, Some(draft));
        assert_eq!(
            store.draft(draft).unwrap().unwrap().state,
            DraftState::Discarded
        );
    }
    let states: Vec<_> = discards.iter().map(|d| d.state).collect();
    assert_eq!(
        states,
        [
            RecordState::Waiting,
            RecordState::Done,
            RecordState::Waiting
        ]
    );
    assert_eq!(
        store.draft(edited).unwrap().unwrap().state,
        DraftState::Closed
    );
    assert_eq!(store.drafts_due(i64::MAX / 2).unwrap(), [edited]);

    // Annuler on the last: the draft back, its upload to come.
    store.undo(&Who::user(), &drafts).unwrap();
    assert_eq!(store.draft(out).unwrap().unwrap().state, DraftState::Closed);
}
