//! The tidying tools (triage.md, section 10; ticket 6.9), through rmcp's
//! child-process client over the bench's background process: each of the
//! nine acts on the server as the user's gesture would, its answer waiting
//! for the server, and the window's `undo` puts it back, naming the agent;
//! each refusal in its words; 201 conversations, and a 601st gesture in a
//! minute, refused.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{ALL_MAIL, Dovecot, FakeGoa, Gmail, GoaAccount, Locale, Proxy, keyword_label};
use owl_config::{Presence, SignInMethod};
use owl_link::{Client, Event, Request, SettingsRequest, SyncState};
use owl_types::{Actor, AgentName, AgentsDo, AgentsRead, Gesture, GestureKind, Origin};
use serde_json::{Value, json};

use crate::common::{Bench, Daemon, Mcp, Seeder, WAIT_FOR_SERVER, crlf, id, start_mcp};

const TRAVAIL: &str = "_adalovelace@gmail.com";
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const INBOX: &str = "INBOX";
const SEEN: &str = "\\Seen";
const MARK: &str = "Marqué important";
/// Long enough under load for a copy and a gesture's round trip.
const PATIENCE: Duration = Duration::from_secs(90);

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn secretary() -> Option<Actor> {
    Some(Actor::Agent(AgentName::new("secretary").unwrap()))
}

/// A mail of ours, alone in its conversation.
fn mail(n: u32) -> Vec<u8> {
    crlf(&format!(
        "From: Agence <agence{n}@example.com>\nTo: <{TRAVAIL}>\nSubject: Visite {n}\n\
         Message-ID: <visite{n}@example.com>\nContent-Type: text/plain; charset=utf-8\n\n\
         Visite du chantier {n}.\n"
    ))
}

/// A mail on the server, found by its Message-ID: whether it is in the
/// inbox, and its flags and labels (as the Gmail layer keeps them, labels
/// decoded); `None` while it is between two All Mail UIDs.
///
/// These are several `doveadm` reads, and a mail entering or leaving INBOX
/// gets a new All Mail UID meanwhile (#183): the UID listed first may be
/// gone when its Message-ID or its flags are read. Such a read tells
/// nothing yet; a later one finds the mail under its new UID.
fn on_server(dovecot: &Dovecot<'_>, n: u32) -> Option<(bool, Vec<String>)> {
    let message_id = format!("<visite{n}@example.com>");
    let find = |mailbox: &str| {
        dovecot
            .uids(mailbox)
            .into_iter()
            .find(|uid| dovecot.message_id(mailbox, *uid) == message_id)
    };
    let inbox = find(INBOX).is_some();
    let flags = dovecot
        .flags(ALL_MAIL, find(ALL_MAIL)?)?
        .iter()
        .map(|f| keyword_label(f))
        .collect();
    Some((inbox, flags))
}

/// Waits until the server shows mail `n` as `want` says.
async fn until_server(
    dovecot: &Dovecot<'_>,
    daemon: &Daemon,
    n: u32,
    what: &str,
    want: impl Fn(bool, &[String]) -> bool,
) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let seen = on_server(dovecot, n);
        if seen
            .as_ref()
            .is_some_and(|(inbox, flags)| want(*inbox, flags))
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: mail {n} is (in the inbox, its flags) {seen:?}\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn has(flags: &[String], flag: &str) -> bool {
    flags.iter().any(|f| f == flag)
}

fn later_label(flags: &[String]) -> bool {
    flags.iter().any(|f| f.starts_with("Plus tard/"))
}

/// The conversation of mail `n`, as the agent finds it.
async fn conversation(mcp: &Mcp, n: u32) -> String {
    let found = mcp
        .answer(
            "search",
            json!({"account": "travail", "query": format!("subject:\"Visite {n}\"")}),
        )
        .await;
    assert_eq!(found["count"]["conversations"], 1, "{found}");
    found["conversations"][0]["conversation"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A tidying tool on one conversation: done by the server within its 5 s.
async fn tidy(mcp: &Mcp, daemon: &Daemon, tool: &str, mut args: Value) {
    args["account"] = json!("travail");
    let said = mcp.answer(tool, args).await;
    assert!(said["journal"].as_i64().is_some(), "{tool}: {said}");
    assert_eq!(said["state"], "done", "{tool}: {said}\n{}", mcp.log());
    assert_eq!(
        (&said["conversations"], &said["messages"]),
        (&json!(1), &json!(1)),
        "{tool}: {said}\n{}",
        daemon.log()
    );
}

/// The window's Annuler: the agent's last gesture, said with its name.
async fn undo(window: &Client, words: &str) {
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(undone.by, secretary(), "{undone:?}");
    assert_eq!(
        undone.words,
        format!("Undone: 1 conversation {words} by secretary")
    );
}

/// The user's own gesture, from the window, on the server before the
/// agent acts.
async fn by_the_user(window: &Client, kind: GestureKind, conversation: &str) {
    let conversation = owl_types::ConversationId::parse(conversation).unwrap();
    window
        .gesture(id("travail"), Gesture::on(kind, vec![conversation]))
        .await
        .unwrap();
}

/// The first `gesture` event an agent made, as the window hears it.
async fn agent_s_event(window: &Client) -> owl_link::GestureEvent {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, window.next_event()).await {
            Ok(Some(Event::Gesture(event))) if Some(&event.who) == secretary().as_ref() => {
                return *event;
            }
            Ok(Some(_)) => continue,
            Ok(None) => panic!("the link ended"),
            Err(_) => panic!("no agent's gesture event"),
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn each_tool_acts_as_the_user_and_the_window_undoes_it() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let t = now();
    let (one, two) = (mail(1), mail(2));
    let uids = dovecot.append(
        INBOX,
        &[(one.as_slice(), t - 7_200), (two.as_slice(), t - 3_600)],
    );
    // Mail 2 as the phone left it: labelled, and marked by an agent.
    dovecot.phone().label(INBOX, uids[1], "Projets");
    dovecot.phone().label(INBOX, uids[1], MARK);
    let goa = FakeGoa::start(&bus, [GoaAccount::google("account_1763000000_0", IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let user = daemon.connect(Origin::Cli, None).await;
    let added = user
        .add_account(
            "Travail",
            TRAVAIL,
            SignInMethod::Goa,
            Presence::Notify,
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    user.start_copy(added.account).await.unwrap();
    let deadline = Instant::now() + PATIENCE;
    while !user.status().await.unwrap().accounts[0]
        .sync
        .as_ref()
        .is_some_and(|s| s.state == SyncState::UpToDate)
    {
        assert!(Instant::now() < deadline, "no copy\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    user.set_agents_rights("travail", AgentsRead::All)
        .await
        .unwrap();
    user.call(Request::Settings(SettingsRequest::SetAccount {
        account: id("travail"),
        name: None,
        colour: None,
        presence: None,
        set_apart_secrets: None,
        set_apart_confidential: None,
        agents_do: Some(AgentsDo::Tidy),
        archive_folder: None,
        display_name: None,
        signature: None,
        imap: None,
        smtp: None,
        smtp_tls: None,
        user: None,
        addresses: None,
    }))
    .await
    .unwrap();
    let window = daemon.connect(Origin::Window, None).await;
    window.subscribe(id("travail"), 0).await.unwrap();
    let mcp = start_mcp(&bench).await;
    let accounts = mcp.answer("list_accounts", json!({})).await;
    assert_eq!(accounts["accounts"][0]["agents_do"], "tidy", "{accounts}");
    let (c1, c2) = (conversation(&mcp, 1).await, conversation(&mcp, 2).await);
    let on = |c: &str| json!({"conversations": [c]});

    // Lu: read on the server; the window hears the agent's gesture by its
    // name; Annuler takes it back.
    tidy(&mcp, &daemon, "mark_read", on(&c1)).await;
    until_server(&dovecot, &daemon, 1, "read", |_, f| has(f, SEEN)).await;
    let event = agent_s_event(&window).await;
    assert_eq!(event.kind, GestureKind::MarkRead);
    undo(&window, "marked as read").await;
    until_server(&dovecot, &daemon, 1, "unread again", |_, f| !has(f, SEEN)).await;

    // Non lu, on a mail the user read.
    by_the_user(&window, GestureKind::MarkRead, &c1).await;
    until_server(&dovecot, &daemon, 1, "read by the user", |_, f| {
        has(f, SEEN)
    })
    .await;
    tidy(&mcp, &daemon, "mark_unread", on(&c1)).await;
    until_server(&dovecot, &daemon, 1, "unread", |_, f| !has(f, SEEN)).await;
    undo(&window, "marked as unread").await;
    until_server(&dovecot, &daemon, 1, "read again", |_, f| has(f, SEEN)).await;

    // Ranger.
    tidy(&mcp, &daemon, "archive", on(&c1)).await;
    until_server(&dovecot, &daemon, 1, "archived", |i, _| !i).await;
    undo(&window, "read and archived").await;
    until_server(&dovecot, &daemon, 1, "in the inbox again", |i, _| i).await;

    // Plus tard, a date at 9:00: out of the inbox, the day's label on it.
    let day = chrono::DateTime::from_timestamp(t + 30 * 86_400, 0)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string();
    let mut args = on(&c1);
    args["until"] = json!(day);
    tidy(&mcp, &daemon, "later", args).await;
    until_server(&dovecot, &daemon, 1, "later", |i, f| !i && later_label(f)).await;
    undo(&window, "set for later").await;
    until_server(&dovecot, &daemon, 1, "back from later", |i, f| {
        i && !later_label(f)
    })
    .await;

    // Remettre dans la boîte, on a mail the user archived.
    by_the_user(&window, GestureKind::Archive, &c1).await;
    until_server(&dovecot, &daemon, 1, "archived by the user", |i, _| !i).await;
    tidy(&mcp, &daemon, "move_to_inbox", on(&c1)).await;
    until_server(&dovecot, &daemon, 1, "in the inbox", |i, _| i).await;
    undo(&window, "put back in the inbox").await;
    until_server(&dovecot, &daemon, 1, "archived again", |i, _| !i).await;

    // A label on, then off.
    let mut args = on(&c1);
    args["label"] = json!("Clients");
    tidy(&mcp, &daemon, "add_label", args).await;
    until_server(&dovecot, &daemon, 1, "labelled", |_, f| has(f, "Clients")).await;
    undo(&window, "labelled").await;
    until_server(&dovecot, &daemon, 1, "unlabelled", |_, f| {
        !has(f, "Clients")
    })
    .await;
    let mut args = on(&c2);
    args["label"] = json!("Projets");
    tidy(&mcp, &daemon, "remove_label", args).await;
    until_server(&dovecot, &daemon, 2, "unlabelled", |_, f| {
        !has(f, "Projets")
    })
    .await;
    undo(&window, "unlabelled").await;
    until_server(&dovecot, &daemon, 2, "labelled again", |_, f| {
        has(f, "Projets")
    })
    .await;

    // The mark, on and off: hocus-owl's label in the account's language.
    tidy(&mcp, &daemon, "mark_important", on(&c1)).await;
    until_server(&dovecot, &daemon, 1, "marked", |_, f| has(f, MARK)).await;
    undo(&window, "marked as important").await;
    until_server(&dovecot, &daemon, 1, "unmarked", |_, f| !has(f, MARK)).await;
    tidy(&mcp, &daemon, "unmark_important", on(&c2)).await;
    until_server(&dovecot, &daemon, 2, "unmarked", |_, f| !has(f, MARK)).await;
    undo(&window, "marked as not important").await;
    until_server(&dovecot, &daemon, 2, "marked again", |_, f| has(f, MARK)).await;

    // Nothing the agent did deleted or trashed anything.
    for command in proxy.commands() {
        for never in [
            "EXPUNGE",
            "CLOSE",
            "DELETE",
            "\\Deleted",
            "\\Trash",
            "APPEND",
        ] {
            assert!(!command.line.contains(never), "{}", command.line);
        }
    }
}

/// Travail open to agents but for what is set apart, and tidied; Perso on
/// a plain server, tidied; Lecture's right `drafts`: read and prepare
/// drafts, never tidy.
fn config() -> String {
    "version = 1\n\n[agents]\non = true\n\n\
     [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"travail@example.com\"\n\
     agents-read = \"all-but-set-apart\"\nagents-do = \"tidy\"\n\n\
     [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"perso@example.com\"\n\
     provider = \"imap\"\nagents-read = \"all\"\nagents-do = \"tidy\"\n\n\
     [[account]]\nid = \"lecture\"\nname = \"Lecture\"\naddress = \"lecture@example.com\"\n\
     agents-read = \"all\"\nagents-do = \"drafts\"\n"
        .to_owned()
}

/// Every conversation an account's inbox shows the agent, set apart ones
/// left out, page after page.
async fn every_conversation(mcp: &Mcp, account: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let mut args = json!({"account": account, "query": "in:inbox", "limit": 200});
        if !cursor.is_null() {
            args["cursor"] = cursor;
        }
        let page = mcp.answer("search", args).await;
        out.extend(
            page["conversations"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c.get("set_apart").is_none())
                .map(|c| c["conversation"].as_str().unwrap().to_owned()),
        );
        cursor = page["next_cursor"].clone();
        if cursor.is_null() {
            return out;
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn each_refusal_in_words_and_the_limits() {
    let bench = Bench::new();
    bench.write_config(&config());
    let mut travail = Seeder::open(&bench, "travail");
    for n in 1..=201 {
        travail.put(&mail(n));
    }
    let secret = travail.put(&crlf(
        "From: Ines <ines@example.com>\nTo: <travail@example.com>\nSubject: Code\n\
         Message-ID: <code@example.com>\nContent-Type: text/plain; charset=utf-8\n\n\
         Mot de passe : Pivoine-42\n",
    ));
    travail.verdicts(&bench, "travail", &[secret]);
    for account in ["perso", "lecture"] {
        let mut seeder = Seeder::open(&bench, account);
        seeder.put(&mail(1));
        seeder.verdicts(&bench, account, &[]);
    }
    let _daemon = bench.start_with(&[]).await;
    let mcp = start_mcp(&bench).await;

    // The "do" right in effect, account by account.
    let accounts = mcp.answer("list_accounts", json!({})).await;
    let right = |id: &str| {
        accounts["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id)
            .unwrap()["agents_do"]
            .clone()
    };
    assert_eq!(
        [right("travail"), right("perso"), right("lecture")],
        [json!("tidy"), json!("tidy"), json!("drafts")],
        "{accounts}"
    );

    let conversations = every_conversation(&mcp, "travail").await;
    assert_eq!(conversations.len(), 201);
    let one = json!([conversations[0]]);
    let lecture = every_conversation(&mcp, "lecture").await;
    let perso = every_conversation(&mcp, "perso").await;
    let stub = mcp
        .answer(
            "search",
            json!({"account": "travail", "query": "from:ines@example.com"}),
        )
        .await;
    let apart = stub["conversations"][0]["conversation"].clone();
    assert_eq!(stub["conversations"][0]["set_apart"], true, "{stub}");

    for (tool, args, words) in [
        (
            "mark_read",
            json!({"account": "lecture", "conversations": lecture}),
            "In \"Lecture\", the user allows agents to read and prepare drafts only; tidying \
             needs \"Aussi ranger…\" in the account's settings.",
        ),
        (
            "archive",
            json!({"account": "travail", "conversations": [conversations[1], apart]}),
            "This conversation is not for agents in Travail: it can be neither read nor tidied.",
        ),
        (
            "add_label",
            json!({"account": "perso", "conversations": perso, "label": "Clients"}),
            "Labels exist on Gmail accounts only; Perso is on another server.",
        ),
        (
            "add_label",
            json!({"account": "travail", "conversations": one, "label": "\\Trash"}),
            "\\Trash is not a label agents may set: no tool deletes or trashes.",
        ),
        (
            "add_label",
            json!({"account": "travail", "conversations": one, "label": "Trash"}),
            "\\Trash is not a label agents may set: no tool deletes or trashes.",
        ),
        (
            "remove_label",
            json!({"account": "travail", "conversations": one, "label": "\\Inbox"}),
            "\"\\Inbox\" is not a label this gesture may set or remove: system labels, Gmail's \
             own folders and Hocus Owl's own labels are done by other gestures.",
        ),
        (
            "add_label",
            json!({"account": "travail", "conversations": one, "label": "[Gmail]/Spam"}),
            "\"[Gmail]/Spam\" is not a label this gesture may set or remove: system labels, \
             Gmail's own folders and Hocus Owl's own labels are done by other gestures.",
        ),
        (
            "add_label",
            json!({"account": "travail", "conversations": one, "label": "Starred"}),
            "\"Starred\" is not a label this gesture may set or remove: system labels, Gmail's \
             own folders and Hocus Owl's own labels are done by other gestures.",
        ),
        (
            "remove_label",
            json!({"account": "travail", "conversations": one, "label": MARK}),
            "\"Marqué important\" is not a label this gesture may set or remove: system labels, \
             Gmail's own folders and Hocus Owl's own labels are done by other gestures.",
        ),
        (
            "add_label",
            json!({"account": "travail", "conversations": one, "label": "Plus tard/2030-01-07"}),
            "\"Plus tard/2030-01-07\" is not a label this gesture may set or remove: system \
             labels, Gmail's own folders and Hocus Owl's own labels are done by other gestures.",
        ),
        (
            "later",
            json!({"account": "travail", "conversations": one, "until": "2020-01-06"}),
            "until is in the past.",
        ),
        (
            "later",
            json!({"account": "travail", "conversations": one, "until": "demain"}),
            "until is not a date: give a date (\"2026-12-03\", back at 9:00) or a date and time \
             (\"2026-12-03 14:30\"), in the user's time.",
        ),
        (
            "mark_read",
            json!({"account": "travail", "conversations": ["Visite 1"]}),
            "\"Visite 1\" is not a conversation's id: give the ids search, read_conversation or \
             changes return, such as \"t1832\".",
        ),
        (
            "mark_read",
            json!({"account": "travail", "conversations": conversations}),
            "Too many at once: at most 200 conversations a gesture; this one has 201.",
        ),
    ] {
        assert_eq!(mcp.refused(tool, args).await, words, "{tool}");
    }

    // A gesture the server cannot take now waits, said after its wait: Perso
    // has no server here.
    let started = Instant::now();
    let said = mcp
        .answer(
            "mark_important",
            json!({"account": "perso", "conversations": perso}),
        )
        .await;
    let waited = started.elapsed();
    assert_eq!(said["state"], "waiting", "{said}");
    assert_eq!(
        (&said["conversations"], &said["messages"]),
        (&json!(1), &json!(1))
    );
    assert!(
        (WAIT_FOR_SERVER..WAIT_FOR_SERVER + Duration::from_secs(10)).contains(&waited),
        "{waited:?}"
    );

    // 600 conversations a minute: Perso's one, then 599 at once in three
    // gestures; the 601st is refused.
    let batch = |tool: &'static str, from: usize, to: usize| {
        let mcp = &mcp;
        let ids = json!(&conversations[from..to]);
        async move {
            mcp.answer(tool, json!({"account": "travail", "conversations": ids}))
                .await
        }
    };
    let (a, b, c) = tokio::join!(
        batch("mark_read", 0, 200),
        batch("mark_important", 0, 200),
        batch("archive", 1, 200),
    );
    assert_eq!(
        [
            &a["conversations"],
            &b["conversations"],
            &c["conversations"]
        ],
        [&json!(200), &json!(200), &json!(199)]
    );
    assert_eq!(
        mcp.refused(
            "mark_unread",
            json!({"account": "travail", "conversations": [conversations[200]]})
        )
        .await,
        "Too many gestures: at most 600 conversations a minute. Slow down and try again in a \
         minute."
    );
}

/// The "do" right as the settings sheet sets it (triage.md, section 10)
/// reaches an agent already connected at its next call: refused while the
/// user allows reading only, recorded once "Aussi ranger…" is chosen,
/// refused again when it is taken back; `list_accounts` says each.
#[tokio::test(flavor = "current_thread")]
async fn the_do_right_reaches_an_agent_at_its_next_call() {
    let bench = Bench::new();
    bench.write_config(
        "version = 1\n\n[agents]\non = true\n\n\
         [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"travail@example.com\"\n\
         agents-read = \"all\"\n",
    );
    let mut travail = Seeder::open(&bench, "travail");
    travail.put(&mail(1));
    travail.verdicts(&bench, "travail", &[]);
    let daemon = bench.start_with(&[]).await;
    let window = daemon.connect(Origin::Window, None).await;
    let mcp = start_mcp(&bench).await;
    let right = |accounts: Value| accounts["accounts"][0]["agents_do"].clone();
    let set = |agents_do| {
        Request::Settings(SettingsRequest::SetAccount {
            account: id("travail"),
            name: None,
            colour: None,
            presence: None,
            set_apart_secrets: None,
            set_apart_confidential: None,
            agents_do: Some(agents_do),
            archive_folder: None,
            display_name: None,
            signature: None,
            imap: None,
            smtp: None,
            smtp_tls: None,
            user: None,
            addresses: None,
        })
    };
    let one = json!({"account": "travail", "conversations": [conversation(&mcp, 1).await]});
    let read_only = "In \"Travail\", the user allows agents to read only; tidying needs \"Aussi \
                     ranger…\" in the account's settings.";

    assert_eq!(right(mcp.answer("list_accounts", json!({})).await), "read");
    assert_eq!(mcp.refused("mark_read", one.clone()).await, read_only);

    window.call(set(AgentsDo::Tidy)).await.unwrap();
    assert_eq!(right(mcp.answer("list_accounts", json!({})).await), "tidy");
    // No server here: recorded, and said waiting after its wait.
    let said = mcp.answer("mark_read", one.clone()).await;
    assert_eq!(said["state"], "waiting", "{said}");

    window.call(set(AgentsDo::Read)).await.unwrap();
    assert_eq!(right(mcp.answer("list_accounts", json!({})).await), "read");
    assert_eq!(mcp.refused("mark_read", one).await, read_only);
}
