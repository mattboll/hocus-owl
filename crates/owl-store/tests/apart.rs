//! What the store keeps of set apart (ticket 4.5, search-mcp.md sections
//! 7 and 8): each conversation's state follows its messages through every
//! write (#51's precomputed state, held to a computation from the
//! messages); a verdict commits with its index entry, so a kill at any step
//! never leaves a mail with a password searchable without it; the rescan's
//! steps, newest first and bounded; by hand, by the stable identity.

use std::collections::BTreeMap;
use std::os::unix::process::ExitStatusExt;

use owl_query::{Clock, Day};
use owl_store::{
    Apart, Audience, ByHand, Content, ConversationId, Decision, Put, Reader, RescanAt, Step, Store,
    TextStatus, ThreadId,
};
use owl_types::{AgentsRead, LocalId};

use crate::common::{Bench, Mail, Writer, account};

const RULES: u32 = 2;
const SECRET: u8 = 1;
const CONFIDENTIAL: u8 = 2;

fn checked(reasons: u8) -> Apart {
    Apart {
        reasons,
        version: RULES,
    }
}

fn agent() -> Audience {
    Audience::Agent {
        read: AgentsRead::AllButSetApart,
        mask: SECRET | CONFIDENTIAL,
        senders: Vec::new(),
    }
}

/// Conversations an agent's search for `word` finds.
fn agent_finds(store: &Store, word: &str) -> u64 {
    let query = owl_query::parse(word, Clock::new(Day::new(2026, 11, 22).unwrap())).unwrap();
    store
        .query(&query, &agent(), 200, None)
        .unwrap()
        .conversations
}

/// Each conversation's state as kept, as its messages give it, and as
/// each of them carries it: they agree after every write.
fn assert_kept(bench: &Bench) {
    let sql = bench.sql();
    let read = |q: &str| -> BTreeMap<i64, i64> {
        let mut s = sql.prepare(q).unwrap();
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let kept = read("SELECT conversation, reasons FROM apart_conversations");
    let given = read(
        "SELECT c, r FROM (
            SELECT coalesce(thread, -id) AS c,
                   max(apart & 1) | max(apart & 2) | max(apart & 4)
                   | max(CASE WHEN apart_version = 0
                                OR apart_version <> (SELECT apart_version FROM meta)
                              THEN 8 ELSE 0 END)
                   | max(CASE WHEN gm_thrid IN (SELECT gm_thrid FROM apart_by_hand)
                                OR message_id IN (SELECT root FROM apart_by_hand)
                              THEN 16 ELSE 0 END) AS r
            FROM messages GROUP BY c) WHERE r <> 0",
    );
    assert_eq!(kept, given, "each conversation's state, kept and given");
    let carried = read(
        "SELECT id, conversation_apart FROM messages
         WHERE conversation_apart <> coalesce((SELECT reasons FROM apart_conversations
                                               WHERE conversation = coalesce(thread, -id)), 0)",
    );
    assert_eq!(carried, BTreeMap::new(), "messages carrying another state");
}

/// Mail `n` in Gmail's conversation `thread`, with `apart`.
fn put(store: &mut Store, n: u64, thread: u64, apart: Apart) -> LocalId {
    let mail = Mail::new(n);
    let mut message = mail.message();
    message.gm_thrid = Some(thread);
    message.apart = apart;
    store.put(&message).unwrap().id()
}

#[test]
fn each_conversation_keeps_what_its_messages_give() {
    let bench = Bench::new();
    let mut store = bench.open();
    assert!(store.set_apart_version(RULES).unwrap());
    // Stored: plain, a secret, never checked; two in one conversation.
    put(&mut store, 1, 100, checked(0));
    put(&mut store, 2, 200, checked(SECRET));
    put(&mut store, 3, 300, Apart::default());
    put(&mut store, 4, 400, checked(0));
    put(&mut store, 5, 400, checked(CONFIDENTIAL));
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "bonjour"), 1);

    // Headers first, then whole with its verdict.
    let mail = Mail::new(6);
    let mut headers = mail.message();
    headers.content = Content::Headers { size: 300 };
    headers.gm_thrid = Some(600);
    headers.apart = checked(0);
    let id = store.put(&headers).unwrap().id();
    assert_eq!(agent_finds(&store, "message"), 2);
    let mut whole = mail.message();
    whole.apart = checked(SECRET);
    assert_eq!(store.complete(id, &whole).unwrap(), Put::Stored(id));
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "message"), 1);

    // An attachment's text: its verdict joins its message's.
    let mail = Mail::new(50);
    let mut message = mail.message();
    message.apart = checked(0);
    let id = store.put(&message).unwrap().id();
    assert_eq!(agent_finds(&store, "message"), 2);
    let (attachment, _) = store.attachments_of(id).unwrap().remove(0);
    store
        .set_attachment_text(
            attachment,
            TextStatus::Text,
            Some("mdp: Zx81!"),
            checked(SECRET),
        )
        .unwrap();
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "message"), 1);

    // Checked again, set apart on its way out.
    store
        .rechecked(LocalId(3), checked(0), Some("Bonjour"))
        .unwrap();
    assert_kept(&bench);
    store.add_apart(LocalId(1), SECRET).unwrap();
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "bonjour"), 1);

    // New rules: everything unsure until checked again; back.
    assert!(store.set_apart_version(RULES + 1).unwrap());
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "bonjour"), 0);
    assert!(store.set_apart_version(RULES).unwrap());
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "bonjour"), 1);
}

/// Off Gmail: mail `n`, its references, and its verdict.
fn put_plain(store: &mut Store, n: u64, references: &[u64], apart: Apart) -> LocalId {
    let mail = Mail::new(n);
    let mut message = mail.message();
    message.gm_msgid = None;
    message.gm_thrid = None;
    message.references = references
        .iter()
        .map(|r| format!("<{r}@owl.example>"))
        .collect();
    message.apart = apart;
    store.put(&message).unwrap().id()
}

/// Threads what waits as its references say: each joins every
/// conversation one of them names, merged into the oldest.
fn thread(store: &mut Store) {
    store
        .thread_pending(100, |lookup, m| {
            Ok(Decision {
                join: lookup.threads_of(&m.references)?,
                base_subject: None,
            })
        })
        .unwrap();
}

#[test]
fn threading_and_merging_carry_the_state() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_apart_version(RULES).unwrap();
    // Two conversations: 1 ← 2 (a secret), 3 ← 4.
    put_plain(&mut store, 1, &[], checked(0));
    put_plain(&mut store, 2, &[1], checked(SECRET));
    put_plain(&mut store, 3, &[], checked(0));
    put_plain(&mut store, 4, &[3], checked(0));
    assert_kept(&bench);
    // Not threaded yet, each is apart alone.
    assert_eq!(agent_finds(&store, "bonjour"), 3);
    thread(&mut store);
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "bonjour"), 1);
    // 5 names both: they merge, and the merged one is apart.
    put_plain(&mut store, 5, &[2, 4], checked(0));
    thread(&mut store);
    assert_kept(&bench);
    assert_eq!(
        store.thread_of(LocalId(1)).unwrap(),
        store.thread_of(LocalId(4)).unwrap()
    );
    assert_eq!(agent_finds(&store, "bonjour"), 0);
}

/// The writer child's mail with a password, killed at each step of its
/// write: after the next start, the mail is there with its verdict, or not
/// there; never searchable without it.
#[test]
fn a_password_is_never_searchable_before_its_verdict() {
    for step in Step::ALL {
        if step == Step::FetchLogged {
            continue;
        }
        let bench = Bench::new();
        let (status, _) = Writer {
            from: 1,
            count: 3,
            fetch: false,
            fault: Some(format!("{}:kill:3", step.name())),
            file_size_limit: None,
            bench: &bench,
        }
        .run_with(&[("OWL_STORE_SECRET", "1")]);
        assert_eq!(status.signal(), Some(9), "{step:?}: not killed");
        let store = bench.open();
        let committed = step == Step::Committed;
        // The user finds it once committed; an agent never does.
        let user = store.search(&Mail::new(3).token(), 10).unwrap();
        assert_eq!(user.count, committed as u64, "{step:?}");
        assert_eq!(agent_finds(&store, &Mail::new(3).token()), 0, "{step:?}");
        let verdict: Option<(u8, u32)> = bench
            .sql()
            .query_row(
                "SELECT apart, apart_version FROM messages WHERE id = 3",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        assert_eq!(
            verdict,
            committed.then_some((SECRET, RULES)),
            "{step:?}: its row and its verdict, together"
        );
        assert_kept(&bench);
    }
}

#[test]
fn the_rescan_walks_newest_first_in_bounded_steps() {
    let bench = Bench::new();
    let mut store = bench.open();
    // Ten messages stored before the rules, 4 to 6 checked since; 9 has
    // an attachment whose text was read before the rules.
    for n in 1..=10 {
        let apart = if (4..=6).contains(&n) {
            checked(0)
        } else {
            Apart::default()
        };
        put(&mut store, n, n, apart);
    }
    let mail = Mail::new(50);
    let mut message = mail.message();
    message.internal_date = 0;
    let fifty = store.put(&message).unwrap().id();
    let (attachment, _) = store.attachments_of(fifty).unwrap().remove(0);
    store
        .set_attachment_text(
            attachment,
            TextStatus::Text,
            Some("annexe lue"),
            Apart::default(),
        )
        .unwrap();
    store.set_apart_version(RULES).unwrap();
    assert!(store.unchecked_left().unwrap());

    let mut seen = Vec::new();
    let mut at: Option<RescanAt> = None;
    loop {
        let page = store.to_recheck(at, 3, 2).unwrap();
        assert!(page.to_check.len() <= 2);
        for m in &page.to_check {
            seen.push(m.id.0);
            store.rechecked(m.id, checked(0), Some("vu")).unwrap();
        }
        match page.next {
            Some(next) => at = Some(next),
            None => break,
        }
    }
    // Newest first (by date: the mail with an attachment is the oldest),
    // the checked ones skipped.
    assert_eq!(seen, [10, 9, 8, 7, 3, 2, 1, fifty.0]);
    assert!(!store.unchecked_left().unwrap());
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, "bonjour"), 11);
    // Its attachment's text left the index, to be read and checked again.
    assert_eq!(store.search("annexe lue", 10).unwrap().count, 0);
    let pending = store.next_pending_attachment().unwrap().unwrap();
    assert_eq!(pending.id, attachment);
    // An empty store has nothing to do.
    let empty = Bench::new();
    let mut store = empty.open();
    store.set_apart_version(RULES).unwrap();
    assert!(!store.unchecked_left().unwrap());
    assert_eq!(store.to_recheck(None, 3, 2).unwrap().next, None);
}

#[test]
fn set_apart_by_hand_holds_for_messages_that_join_later() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_apart_version(RULES).unwrap();
    // On Gmail, by X-GM-THRID.
    let first = put(&mut store, 1, 700, checked(0));
    let conversation = ConversationId::Thread(store.thread_of(first).unwrap().unwrap());
    assert_eq!(
        ConversationId::parse(&conversation.to_string()),
        Some(conversation)
    );
    assert_eq!(
        store.set_apart_by_hand(conversation, true).unwrap(),
        ByHand::Done
    );
    put(&mut store, 2, 700, checked(0));
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, &Mail::new(2).token()), 0);
    assert_eq!(agent_finds(&store, "bonjour"), 0);
    put(&mut store, 3, 800, checked(0));
    assert_eq!(agent_finds(&store, "bonjour"), 1);
    assert_eq!(
        store.set_apart_by_hand(conversation, false).unwrap(),
        ByHand::Done
    );
    assert_eq!(agent_finds(&store, "bonjour"), 2);

    // Off Gmail, by its first message's Message-ID, a reply threaded in
    // after.
    let root = put_plain(&mut store, 4, &[], checked(0));
    let lone = ConversationId::Message(root);
    assert_eq!(store.set_apart_by_hand(lone, true).unwrap(), ByHand::Done);
    assert_eq!(agent_finds(&store, &Mail::new(4).token()), 0);
    thread(&mut store);
    put_plain(&mut store, 5, &[4], checked(0));
    assert_eq!(agent_finds(&store, &Mail::new(5).token()), 1);
    thread(&mut store);
    assert_kept(&bench);
    assert_eq!(agent_finds(&store, &Mail::new(5).token()), 0);
    let threaded = ConversationId::Thread(store.thread_of(root).unwrap().unwrap());
    assert_eq!(
        store.set_apart_by_hand(threaded, false).unwrap(),
        ByHand::Done
    );
    assert_eq!(agent_finds(&store, &Mail::new(5).token()), 1);

    // Nothing to name it by, or nothing there.
    assert_eq!(
        store
            .set_apart_by_hand(ConversationId::Thread(ThreadId(999)), true)
            .unwrap(),
        ByHand::NoSuchConversation
    );
    let mail = Mail::new(6);
    let mut nameless = mail.message();
    nameless.gm_msgid = None;
    nameless.gm_thrid = None;
    nameless.message_id = None;
    let nameless = store.put(&nameless).unwrap().id();
    assert_eq!(
        store
            .set_apart_by_hand(ConversationId::Message(nameless), true)
            .unwrap(),
        ByHand::NoIdentity
    );
    assert_eq!(ConversationId::parse("x12"), None);
    assert_eq!(ConversationId::parse("t-1"), None);
    assert_eq!(ConversationId::parse("t"), None);
}

/// The user's list of what is set apart, page by page: a page that holds
/// the last conversations says there is no next one.
#[test]
fn the_set_apart_list_s_last_page_has_no_next() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_apart_version(RULES).unwrap();
    put(&mut store, 1, 700, checked(SECRET));
    put(&mut store, 2, 800, checked(CONFIDENTIAL));
    put(&mut store, 3, 900, checked(0));
    let reader = Reader::open(&bench.dir, &account("travail")).unwrap();
    let mask = SECRET | CONFIDENTIAL;

    let whole = reader.set_apart_list(mask, &[], 2, None).unwrap();
    assert_eq!(whole.listed.len(), 2);
    assert_eq!(whole.next, None, "both on one page");

    let first = reader.set_apart_list(mask, &[], 1, None).unwrap();
    assert_eq!(first.listed.len(), 1);
    let next = first.next.expect("a second page");
    let last = reader.set_apart_list(mask, &[], 1, Some(next)).unwrap();
    assert_eq!(last.listed.len(), 1);
    assert_ne!(last.listed[0].conversation, first.listed[0].conversation);
    assert_eq!(last.next, None, "nothing after the last");
}
