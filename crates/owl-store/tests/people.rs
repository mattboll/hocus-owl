//! The recipients' suggestions (writing.md, sections 2 and 14; CONT-57's
//! test): ranked per account by the mail written, the older counting
//! less; never a newsletter, a list, a "via" name, nor someone only
//! received from.

use owl_config::Paths;
use owl_facts::{Facts, Fold};
use owl_store::{Address, AddressRole, Options, Reader, Store, suggestions};

use crate::common::{Bench, Mail, account};

const NOW: i64 = 1_796_000_000; // 2026-11-29
const DAY: i64 = 24 * 3600;
const IN_2019: i64 = 1_560_000_000;
const IN_2015: i64 = 1_430_000_000;

fn address(role: AddressRole, name: Option<&str>, address: &str) -> Address {
    Address {
        role,
        name: name.map(str::to_owned),
        address: address.to_owned(),
    }
}

/// Mail `n`, from `from` to `to`, at `at`, in conversation `thread`.
fn put(store: &mut Store, n: u64, from: Address, to: &[&str], at: i64, thread: u64, facts: Facts) {
    let mail = Mail::new(n);
    let mut addresses = vec![from];
    addresses.extend(to.iter().map(|a| address(AddressRole::To, None, a)));
    let message = owl_store::NewMessage {
        gm_thrid: Some(thread),
        internal_date: at,
        date: Some(at),
        addresses,
        facts: Some(facts),
        ..mail.message()
    };
    store.put(&message).unwrap();
}

fn sent(store: &mut Store, me: &str, n: u64, to: &[&str], at: i64) {
    let from = address(AddressRole::From, Some("Moi"), me);
    put(store, n, from, to, at, 9_000 + n, Facts::default());
}

fn found(reader: &Reader, me: &str, typed: &str) -> Vec<String> {
    let people = reader.correspondents(&[me.to_owned()], NOW).unwrap();
    suggestions(&people, typed, 6)
        .into_iter()
        .map(|p| p.address.clone())
        .collect()
}

/// Where "Reprendre ta signature de Gmail" looks (richer-writing.md,
/// section 2.2): Gmail's own mail from the address, in Sent, newest
/// first; never ours, nor another address's, nor what was received.
#[test]
fn sent_by_gmail_is_gmails_own_mail_from_the_address() {
    let bench = Bench::new();
    let me = "alex@work.example";
    let mut store = bench.open();
    let mut put = |n: u64, from: &str, id: &str, label: &str, at: i64| {
        let mail = Mail::new(n);
        let message = owl_store::NewMessage {
            gm_thrid: Some(9_000 + n),
            internal_date: at,
            date: Some(at),
            message_id: Some(id.to_owned()),
            labels: vec![label.to_owned()],
            addresses: vec![address(AddressRole::From, None, from)],
            ..mail.message()
        };
        store.put(&message).unwrap();
    };
    put(1, me, "<CAx1@mail.gmail.com>", "\\Sent", NOW - 3 * DAY);
    put(2, me, "<CAx2@mail.gmail.com>", "\\Sent", NOW - DAY);
    put(3, me, "<f00d@work.example>", "\\Sent", NOW);
    put(
        4,
        "gerard@client.example",
        "<CAx4@mail.gmail.com>",
        "\\Sent",
        NOW,
    );
    put(
        5,
        "Alex@Work.example",
        "<CAx5@mail.gmail.com>",
        "\\Inbox",
        NOW,
    );
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    let found = reader.sent_by_gmail("Alex@work.example", 200).unwrap();
    let dates: Vec<i64> = found.iter().map(|(_, at)| *at).collect();
    assert_eq!(dates, [NOW - DAY, NOW - 3 * DAY]);
    assert_eq!(reader.sent_by_gmail(me, 1).unwrap().len(), 1);
}

/// The addresses Gmail sent from (richer-writing.md section 3.1): the
/// From of the mails Gmail wrote in Sent, other than the account's: on
/// this Workspace account, at its own domain or another (#195), never at
/// Google's consumer domains; ours (our Message-ID) never, nor one Gmail
/// rewrote; counted, with the newest date and name.
#[test]
fn found_aliases_are_the_froms_gmail_wrote_at_the_workspace_s_domains() {
    let bench = Bench::new();
    let me = "alex@ondine.example";
    let mut store = bench.open();
    let mut put = |n: u64, name: Option<&str>, from: &str, id: &str, at: i64| {
        let mail = Mail::new(n);
        let message = owl_store::NewMessage {
            gm_thrid: Some(9_000 + n),
            internal_date: at,
            date: Some(at),
            message_id: Some(id.to_owned()),
            labels: vec!["\\Sent".to_owned()],
            addresses: vec![address(AddressRole::From, name, from)],
            ..mail.message()
        };
        store.put(&message).unwrap();
    };
    put(1, None, me, "<CA1@mail.gmail.com>", NOW - DAY);
    put(
        2,
        Some("Ondine"),
        "contact@ondine.example",
        "<CA2@mail.gmail.com>",
        NOW - 3 * DAY,
    );
    put(
        3,
        Some("Ondine, contact"),
        "Contact@ondine.example",
        "<CA3@mail.gmail.com>",
        NOW - 2 * DAY,
    );
    // An alias last used in 2023.
    put(
        4,
        None,
        "vieux@ondine.example",
        "<CA4@mail.gmail.com>",
        IN_2019 + 1_000 * DAY,
    );
    // Ours from an address Gmail does not send from: its copy rewritten to
    // the account's, our Message-ID.
    put(5, None, me, "<f00d@ondine.example>", NOW);
    // Gmail wrote it from another domain: one of the Workspace's.
    put(
        6,
        None,
        "alex@analytique.example",
        "<CA6@mail.gmail.com>",
        NOW,
    );
    // At Google's consumer domains: no Workspace's, never listed.
    put(7, None, "_alex@gmail.com", "<CA7@mail.gmail.com>", NOW);
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    let found = reader.found_aliases(me).unwrap();
    let listed: Vec<(&str, Option<&str>, u32, i64)> = found
        .iter()
        .map(|f| (f.address.as_str(), f.name.as_deref(), f.count, f.newest))
        .collect();
    assert_eq!(
        listed,
        [
            (
                "contact@ondine.example",
                Some("Ondine, contact"),
                2,
                NOW - 2 * DAY
            ),
            ("alex@analytique.example", None, 1, NOW),
            ("vieux@ondine.example", None, 1, IN_2019 + 1_000 * DAY),
        ]
    );
    // A reply to all leaves the consumer one out too (CONT-03).
    let all: Vec<String> = reader
        .sent_from(me)
        .unwrap()
        .into_iter()
        .map(|f| f.address)
        .collect();
    assert!(all.contains(&"_alex@gmail.com".to_owned()), "{all:?}");
}

#[test]
fn ranked_per_account_by_the_mail_written_never_a_list() {
    let bench = Bench::new();
    let work = "moi@travail.example";
    let mut store = bench.open();
    for n in 1..=3 {
        sent(
            &mut store,
            work,
            n,
            &["jean@client.example"],
            IN_2019 + n as i64 * DAY,
        );
    }
    sent(&mut store, work, 4, &["jeanne@perso.example"], IN_2015);
    // Fifty newsletters, one of them answered; the user once wrote to it.
    let news = Facts {
        automated: true,
        fold: Some(Fold {
            source: "news@shop.example".to_owned(),
            title: "Shop".to_owned(),
        }),
        ..Facts::default()
    };
    for n in 10..60 {
        let from = address(AddressRole::From, Some("Jeanshop"), "news@shop.example");
        put(
            &mut store,
            n,
            from,
            &[work],
            NOW - n as i64 * DAY,
            100 + n,
            news.clone(),
        );
    }
    sent(&mut store, work, 60, &["news@shop.example"], NOW - 9 * DAY);
    // A list's munged From, answered in its conversation.
    let list = Facts {
        automated: true,
        ..Facts::default()
    };
    let via = address(
        AddressRole::From,
        Some("Jean Martin via dev-list"),
        "jeandev-list@lists.example",
    );
    put(&mut store, 61, via, &[work], NOW - 3 * DAY, 700, list);
    let reply = address(AddressRole::From, Some("Moi"), work);
    put(
        &mut store,
        62,
        reply,
        &["jeandev-list@lists.example"],
        NOW - 2 * DAY,
        700,
        Facts::default(),
    );
    // Someone who wrote and was answered; someone only received from.
    let jeanine = address(AddressRole::From, Some("Jeanine Roux"), "jr@client.example");
    put(
        &mut store,
        63,
        jeanine,
        &[work],
        NOW - 40 * DAY,
        800,
        Facts::default(),
    );
    let answer = address(AddressRole::From, Some("Moi"), work);
    put(
        &mut store,
        64,
        answer,
        &["autre@client.example"],
        NOW - 39 * DAY,
        800,
        Facts::default(),
    );
    let jeannot = address(AddressRole::From, Some("Jeannot"), "jeannot@client.example");
    put(
        &mut store,
        65,
        jeannot,
        &[work],
        NOW - DAY,
        900,
        Facts::default(),
    );
    drop(store);

    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    let at_work = found(&reader, work, "jea");
    assert_eq!(
        at_work,
        [
            "jr@client.example",
            "jean@client.example",
            "jeanne@perso.example"
        ],
        "the answered first (recent), then jean (2019) over jeanne (2015)"
    );
    for never in [
        "news@shop.example",
        "jeandev-list@lists.example",
        "jeannot@client.example",
    ] {
        let people = reader.correspondents(&[work.to_owned()], NOW).unwrap();
        assert!(people.iter().all(|p| p.address != never), "{never} offered");
    }
    assert_eq!(found(&reader, work, "roux"), ["jr@client.example"]);
    assert!(
        found(&reader, work, "moi").is_empty(),
        "never the account itself"
    );

    // The personal account: jeanne, written to last week, before jean.
    let perso = account("perso");
    let dir = Paths::from_lookup(|name| bench.sandbox.var(name))
        .unwrap()
        .store_dir(&perso);
    let mine = "moi@perso.example";
    let mut store = Store::open(&dir, &perso, Options::default()).unwrap();
    sent(&mut store, mine, 1, &["jean@client.example"], IN_2019);
    sent(
        &mut store,
        mine,
        2,
        &["jeanne@perso.example"],
        NOW - 7 * DAY,
    );
    sent(
        &mut store,
        mine,
        3,
        &["jeanne@perso.example"],
        NOW - 6 * DAY,
    );
    drop(store);
    let reader = Reader::open(&dir, &perso).unwrap();
    assert_eq!(
        found(&reader, mine, "jea"),
        ["jeanne@perso.example", "jean@client.example"]
    );
}
