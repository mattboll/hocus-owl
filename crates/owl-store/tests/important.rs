//! Importance (triage.md, section 9; ticket 6.7): the red dot when a person
//! wrote to the user directly or when the mark is on, nothing else, in
//! the inbox's rows and folds and the tray's count; the reason, naming
//! the agent when the journal holds its record; "Pas important" and its
//! undo shown the moment they are recorded.

use std::num::NonZeroU32;
use std::time::Instant;

use owl_facts::{Auth, Deception, Facts, Fold};
use owl_store::{
    Apart, Attribute, ConversationId, EntryKind, Important, List, Pace, Reader, RecordId, Store,
    UndoneHow, Who,
};
use owl_types::{Actor, AgentName, Gesture, GestureKind, LocalId, Origin, Uid, UidValidity};

use crate::common::{Bench, Mail};
use crate::journal::{TIDY, send};

const MARK: &str = "Marqué important";

/// What a mail is, besides being unread in the inbox.
#[derive(Clone, Copy)]
struct Kind<'a> {
    /// Automated, from this source.
    source: Option<&'a str>,
    direct: bool,
    labels: &'a [&'a str],
    flags: &'a [&'a str],
    /// A plain server's: no X-GM-MSGID, in INBOX (or `folder`).
    plain: Option<&'a str>,
    /// Both checks failed (Sprint 5's "suspect").
    suspect: bool,
    /// In the Gmail conversation of this mail number, not its own.
    thread_of: Option<u64>,
}

const PLAIN: Kind<'static> = Kind {
    source: None,
    direct: false,
    labels: &[],
    flags: &[],
    plain: None,
    suspect: false,
    thread_of: None,
};

/// Mail number `n`, in its own conversation unless `thread_of` says.
fn put(store: &mut Store, n: u64, kind: Kind<'_>) -> LocalId {
    let mail = Mail::new(n);
    let mut message = mail.message();
    if let Some(first) = kind.thread_of {
        message.gm_thrid = Mail::new(first).message().gm_thrid;
    }
    message.flags = kind.flags.iter().map(|f| (*f).to_owned()).collect();
    if let Some(folder) = kind.plain {
        message.gm_msgid = None;
        message.gm_thrid = None;
        message.labels = Vec::new();
        message.locations = vec![Uid {
            mailbox: folder.to_owned(),
            validity: UidValidity(NonZeroU32::new(3).unwrap()),
            uid: NonZeroU32::new(n as u32).unwrap(),
        }];
    } else {
        message.labels = ["\\Inbox"]
            .iter()
            .chain(kind.labels)
            .map(|l| (*l).to_owned())
            .collect();
    }
    message.apart = Apart {
        reasons: 0,
        version: 1,
    };
    message.facts = Some(Facts {
        automated: kind.source.is_some(),
        direct: kind.direct,
        fold: kind.source.map(|s| Fold {
            source: s.to_owned(),
            title: format!("Title of {s}"),
        }),
        auth: kind.suspect.then(|| Auth {
            spf: Some("fail".to_owned()),
            dkim: Some("fail".to_owned()),
            dmarc: Some("fail".to_owned()),
        }),
        deceptive_links: if kind.suspect {
            vec![Deception {
                text_domain: "banque.example".to_owned(),
                target_domain: "voleur.example".to_owned(),
            }]
        } else {
            Vec::new()
        },
        unsubscribe: Default::default(),
    });
    store.put(&message).unwrap().id()
}

fn reader(bench: &Bench) -> Reader {
    Reader::open(&bench.dir, &bench.account).unwrap()
}

/// Each message's conversation, as All Mail lists it.
fn conversation(reader: &Reader, id: LocalId) -> ConversationId {
    let all = reader.list(List::AllMail, None).unwrap();
    all.entries
        .iter()
        .find_map(|e| match e.kind {
            EntryKind::Conversation { id: c, newest, .. } if newest == id => Some(c),
            _ => None,
        })
        .unwrap()
}

/// Whether each of `ids`' rows shows the red dot.
fn dots(reader: &Reader, ids: &[LocalId]) -> Vec<bool> {
    let asked: Vec<_> = ids
        .iter()
        .map(|id| (conversation(reader, *id), *id))
        .collect();
    reader
        .rows(&asked, None)
        .unwrap()
        .iter()
        .map(|r| r.important)
        .collect()
}

fn secretaire() -> AgentName {
    AgentName::new("secretaire").unwrap()
}

fn agent() -> Who {
    Who {
        actor: Actor::Agent(secretaire()),
        origin: Origin::Mcp,
    }
}

fn record(store: &mut Store, who: &Who, kind: GestureKind, on: ConversationId) -> RecordId {
    let gesture = Gesture::on(kind, vec![on]).with_label(MARK);
    store
        .record(who, &gesture, &TIDY, &mut Pace::new(), Instant::now())
        .unwrap()
        .id
}

#[test]
fn the_dot_is_a_direct_mail_or_the_mark_and_nothing_else() {
    let bench = Bench::new();
    let ids = {
        let mut store = bench.open();
        store.set_apart_version(1).unwrap();
        let kinds = [
            Kind {
                direct: true,
                ..PLAIN
            },
            Kind {
                labels: &[MARK],
                ..PLAIN
            },
            // The other language's name: a reinstall's, or the phone's.
            Kind {
                labels: &["Marked important"],
                ..PLAIN
            },
            // Gmail's own importance is not hocus-owl's.
            Kind {
                labels: &["\\Important", "Important"],
                ..PLAIN
            },
            // On Gmail, the mark is its label: a keyword is not it.
            Kind {
                flags: &["$Important"],
                ..PLAIN
            },
            PLAIN,
        ];
        kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| put(&mut store, i as u64 + 1, *kind))
            .collect::<Vec<_>>()
    };
    let reader = reader(&bench);
    assert_eq!(dots(&reader, &ids), [true, true, true, false, false, false]);
    let inbox = reader.inbox_unread().unwrap();
    assert_eq!((inbox.unread, inbox.important), (6, 3));
    let reasons: Vec<Option<Important>> = ids
        .iter()
        .map(|id| reader.important(conversation(&reader, *id)).unwrap())
        .collect();
    let marked = |label: &str| {
        Some(Important::Marked {
            by: None,
            label: label.to_owned(),
        })
    };
    assert_eq!(
        reasons,
        [
            Some(Important::Direct {
                sender: "Ada Lovelace".to_owned()
            }),
            marked(MARK),
            marked("Marked important"),
            None,
            None,
            None,
        ]
    );
}

#[test]
fn on_a_plain_server_the_mark_is_the_keyword_never_a_folder() {
    let bench = Bench::new();
    let (keyword, folder) = {
        let mut store = bench.open();
        store.set_apart_version(1).unwrap();
        let keyword = put(
            &mut store,
            1,
            Kind {
                flags: &["$Important"],
                plain: Some("INBOX"),
                ..PLAIN
            },
        );
        let folder = put(
            &mut store,
            2,
            Kind {
                plain: Some("Marked important"),
                ..PLAIN
            },
        );
        (keyword, folder)
    };
    let reader = reader(&bench);
    assert_eq!(dots(&reader, &[keyword, folder]), [true, false]);
    assert_eq!(reader.inbox_unread().unwrap().important, 1);
    let on = conversation(&reader, keyword);
    assert_eq!(
        reader.important(on).unwrap(),
        Some(Important::Marked {
            by: None,
            label: "$Important".to_owned()
        })
    );

    // "Pas important" takes the keyword, and only it; the folder's mail
    // is not marked, so nothing.
    let mut store = bench.open();
    let unmark = |store: &mut Store, on| {
        let gesture = Gesture::on(GestureKind::UnmarkImportant, vec![on]).with_label("$Important");
        store
            .record(
                &Who::user(),
                &gesture,
                &TIDY,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap()
    };
    let taken = unmark(&mut store, on);
    let targets = store.record_of(taken.id).unwrap().unwrap().targets;
    assert_eq!(targets.len(), 1);
    assert_eq!(
        targets[0].before.keys().collect::<Vec<_>>(),
        [&Attribute::Label("$Important".to_owned())]
    );
    assert_eq!(dots(&reader, &[keyword]), [false]);
    let none = unmark(&mut store, conversation(&reader, folder));
    assert_eq!(none.messages, 0);
}

/// Three conversations of one list fold; an agent marks one: it leaves
/// the fold, red, "par secretaire". The user's "Pas important" puts it
/// back at once, and its undo marks it again, still the agent's.
#[test]
fn a_marked_automated_mail_leaves_its_fold_until_the_user_says_pas_important() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_apart_version(1).unwrap();
    let list = Kind {
        source: Some("ci.example"),
        ..PLAIN
    };
    let ids: Vec<LocalId> = (1..=3).map(|n| put(&mut store, n, list)).collect();
    let reader = reader(&bench);
    let folded = |reader: &Reader| {
        let inbox = reader.list(List::Inbox, None).unwrap();
        let rows: Vec<LocalId> = inbox
            .entries
            .iter()
            .filter_map(|e| match e.kind {
                EntryKind::Conversation { newest, .. } => Some(newest),
                EntryKind::Fold(_) => None,
            })
            .collect();
        let mut fold: Vec<LocalId> = inbox
            .folds
            .iter()
            .flat_map(|f| f.mails.iter().map(|m| m.message))
            .collect();
        fold.sort();
        (rows, fold)
    };
    assert_eq!(folded(&reader), (vec![], ids.clone()));
    let second = conversation(&reader, ids[1]);
    let by_agent = Some(Important::Marked {
        by: Some(secretaire()),
        label: MARK.to_owned(),
    });

    // Shown the moment it is recorded, then as the server has it.
    let marked = record(&mut store, &agent(), GestureKind::MarkImportant, second);
    for sent in [false, true] {
        if sent {
            send(&mut store, marked);
        }
        assert_eq!(folded(&reader), (vec![ids[1]], vec![ids[0], ids[2]]));
        assert_eq!(dots(&reader, &ids), [false, true, false]);
        assert_eq!(reader.inbox_unread().unwrap().important, 1);
        assert_eq!(reader.important(second).unwrap(), by_agent);
    }

    // "Pas important", waiting then undone: cancelled; then sent, undone:
    // the undo puts the agent's mark back, and says so.
    for sent in [false, true] {
        let unmarked = record(
            &mut store,
            &Who::user(),
            GestureKind::UnmarkImportant,
            second,
        );
        let before = &store.record_of(unmarked).unwrap().unwrap().targets[0].before;
        assert_eq!(before.get(&Attribute::Label(MARK.to_owned())), Some(&true));
        if sent {
            send(&mut store, unmarked);
        }
        assert_eq!(folded(&reader), (vec![], ids.clone()));
        assert_eq!(dots(&reader, &ids), [false, false, false]);
        assert_eq!(reader.inbox_unread().unwrap().important, 0);
        assert_eq!(reader.important(second).unwrap(), None);

        let undone = store.undo(&Who::user(), &TIDY).unwrap();
        assert_eq!(
            (undone.record, undone.kind),
            (unmarked, GestureKind::UnmarkImportant)
        );
        if sent {
            assert!(matches!(undone.how, UndoneHow::Reversed(_)), "{undone:?}");
        } else {
            assert_eq!(undone.how, UndoneHow::Cancelled);
        }
        assert_eq!(folded(&reader), (vec![ids[1]], vec![ids[0], ids[2]]));
        assert_eq!(reader.important(second).unwrap(), by_agent);
    }
}

/// Sprint 5's rule holds for the mark: a suspect mail is never important,
/// even marked (an agent fooled by a phishing mail does not make it red).
/// In the row, the fold, the tray's count and the reason alike.
#[test]
fn a_suspect_mail_is_never_important_even_marked() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_apart_version(1).unwrap();
    let list = Kind {
        source: Some("banque.example"),
        ..PLAIN
    };
    let ids: Vec<LocalId> = (1..=3).map(|n| put(&mut store, n, list)).collect();
    let phishing = put(
        &mut store,
        4,
        Kind {
            suspect: true,
            ..list
        },
    );
    let reader = reader(&bench);
    let suspect = conversation(&reader, phishing);
    let marked = record(&mut store, &agent(), GestureKind::MarkImportant, suspect);
    for sent in [false, true] {
        if sent {
            send(&mut store, marked);
        }
        assert_eq!(dots(&reader, &[ids[0], phishing]), [false, false]);
        assert_eq!(
            reader.inbox_unread().unwrap(),
            owl_store::InboxUnread {
                unread: 4,
                important: 0
            }
        );
        assert_eq!(reader.important(suspect).unwrap(), None);
        let inbox = reader.list(List::Inbox, None).unwrap();
        assert_eq!(inbox.entries.len(), 1, "all four in the fold");
        assert_eq!(inbox.folds[0].mails.len(), 4);
    }
}

/// The tray counts by conversation, as rows show the dot: a new reply,
/// unlabelled and unread, in a conversation marked earlier counts red.
#[test]
fn a_new_reply_in_a_marked_conversation_counts_red() {
    let bench = Bench::new();
    let mut store = bench.open();
    store.set_apart_version(1).unwrap();
    let first = put(
        &mut store,
        1,
        Kind {
            labels: &[MARK],
            flags: &["\\Seen"],
            ..PLAIN
        },
    );
    let reader = reader(&bench);
    assert_eq!(
        reader.inbox_unread().unwrap(),
        owl_store::InboxUnread {
            unread: 0,
            important: 0
        }
    );
    let reply = put(
        &mut store,
        2,
        Kind {
            thread_of: Some(1),
            ..PLAIN
        },
    );
    let c = conversation(&reader, reply);
    let rows = reader.rows(&[(c, reply)], None).unwrap();
    assert_eq!((rows[0].messages, rows[0].important), (2, true));
    assert!(
        reader.view(first).unwrap().unwrap().seen,
        "the marked one read"
    );
    assert_eq!(
        reader.inbox_unread().unwrap(),
        owl_store::InboxUnread {
            unread: 1,
            important: 1
        }
    );
}

/// A spam is never important (spam.md): a direct mail filed in Spam, even
/// marked, nor one the user reports (its record still waiting) lights no
/// dot, gives no reason, and is not in the tray's count; one direct mail
/// left in the inbox still is.
#[test]
fn a_spam_is_never_important() {
    use owl_store::Listed;

    let bench = Bench::new();
    let (reported, filed, kept) = {
        let mut store = bench.open();
        store.set_apart_version(1).unwrap();
        store
            .mailboxes_listed(&[Listed {
                name: "[Gmail]/Spam",
                special_use: Some("\\Junk"),
                synced: true,
            }])
            .unwrap();
        let direct = Kind {
            direct: true,
            ..PLAIN
        };
        let reported = put(&mut store, 1, direct);
        let kept = put(&mut store, 3, direct);
        // Filed by Gmail: located in Spam only, out of every label.
        let mail = Mail::new(2);
        let mut message = mail.message();
        message.labels = vec![MARK.to_owned()];
        message.apart = Apart {
            reasons: 0,
            version: 1,
        };
        message.facts = Some(Facts {
            automated: false,
            direct: true,
            fold: None,
            auth: None,
            deceptive_links: Vec::new(),
            unsubscribe: Default::default(),
        });
        message.locations = vec![Uid {
            mailbox: "[Gmail]/Spam".to_owned(),
            validity: UidValidity(NonZeroU32::new(9).unwrap()),
            uid: NonZeroU32::new(2).unwrap(),
        }];
        let filed = store.put(&message).unwrap().id();
        (reported, filed, kept)
    };
    let (reported_in, kept_in) = {
        let reader = reader(&bench);
        (conversation(&reader, reported), conversation(&reader, kept))
    };
    let mut store = bench.open();
    store
        .record(
            &Who::user(),
            &Gesture::on(GestureKind::Spam, vec![reported_in]),
            &TIDY,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    let reader = reader(&bench);
    let spam = reader.list(List::Spam, None).unwrap();
    let asked: Vec<_> = spam
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            EntryKind::Conversation { id, newest, .. } => Some((id, newest)),
            EntryKind::Fold(_) => None,
        })
        .collect();
    assert_eq!(asked.len(), 2, "both in Spam: {asked:?}");
    assert!(asked.iter().any(|(_, m)| *m == filed));
    let rows = reader.rows(&asked, None).unwrap();
    assert!(rows.iter().all(|r| !r.important), "no dot in Spam");
    for (c, _) in &asked {
        assert_eq!(reader.important(*c).unwrap(), None);
    }
    assert_eq!(dots(&reader, &[kept]), [true]);
    assert!(reader.important(kept_in).unwrap().is_some());
    let inbox = reader.inbox_unread().unwrap();
    assert_eq!((inbox.unread, inbox.important), (1, 1));
}
