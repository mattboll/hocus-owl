//! Every message of the protocol, written and read back; the spec's
//! example lines; unknown fields, requests and events.

use std::path::PathBuf;

use owl_config::{Colour, Presence, SignInMethod};
use owl_link::{
    AccountStatus, AddAccount, Answer, AppPassword, BudgetStatus, ClientLine, CopyAction,
    CopyStatus, Event, GestureAnswer, Hello, PROTOCOL, Phase, Problem, Request, ServerLine,
    Speaker, StatusAnswer, StoreAt, SubscribeAnswer, SyncState, SyncStatus, UndoAnswer, Unread,
    VERSION, Welcome, WireStatus, answer_as, code,
};
use owl_link::{DesktopAccount, DesktopAccountsAnswer, GoogleKind, SurveyEvent};
use owl_types::{AccountId, AgentName, Gesture, GestureKind, LocalId, Reason};
use serde_json::{Value, json};

fn account(id: &str) -> AccountId {
    AccountId::try_from(id.to_owned()).unwrap()
}

fn hello(agent: Option<&str>) -> Hello {
    Hello::new(match agent {
        Some(agent) => Speaker::Mcp {
            agent: AgentName::new(agent).unwrap(),
        },
        None => Speaker::Window,
    })
}

fn requests() -> Vec<Request> {
    vec![
        Request::Status,
        Request::Gesture {
            account: account("travail"),
            gesture: Gesture {
                kind: GestureKind::Archive,
                messages: vec![LocalId(4512), LocalId(4513)],
            },
        },
        Request::Undo {
            account: account("perso"),
        },
        Request::Subscribe {
            account: account("travail"),
            after: 1204,
        },
        Request::AddAccount(AddAccount::Direct {
            name: "Perso".to_owned(),
            address: "ada@example.net".to_owned(),
            sign_in: SignInMethod::AppPassword,
            presence: Presence::OnDemand,
            app_password: Some(AppPassword::new("abcd efgh ijkl mnop")),
        }),
        Request::StartCopy {
            account: account("perso"),
        },
        Request::Copy {
            account: account("travail"),
            action: CopyAction::Pause,
        },
        Request::SetApart {
            account: account("travail"),
            conversation: "t2210".to_owned(),
            on: true,
        },
        Request::SetApartList {
            account: account("travail"),
            cursor: Some("1790007200:2".to_owned()),
        },
        // The window's (window-reading.md, section 14).
        Request::TrySignIn {
            address: "ada@example.net".to_owned(),
            sign_in: SignInMethod::AppPassword,
            goa_account: None,
            server: Some("imap.example.net:993".to_owned()),
            app_password: Some(AppPassword::new("abcd efgh ijkl mnop")),
        },
        Request::ForgetAttempt { attempt: 3 },
        Request::AddAccount(AddAccount::Attempt {
            attempt: 3,
            name: "Perso".to_owned(),
            colour: Some(Colour::try_from("#2f7d5b".to_owned()).unwrap()),
            presence: Presence::Window,
        }),
        Request::SetAccount {
            account: account("perso"),
            name: None,
            colour: None,
            presence: Some(Presence::OnDemand),
            set_apart_secrets: Some(false),
            set_apart_confidential: None,
        },
        Request::RemoveAccount {
            account: account("perso"),
            keep: true,
        },
        Request::FetchNow {
            account: account("perso"),
            message: LocalId(4512),
        },
        Request::ShowWindow { account: None },
        Request::Report,
        Request::ReaderRefused { errno: 1 },
    ]
}

/// copy.md section 10's example.
fn copying() -> SyncStatus {
    SyncStatus {
        state: SyncState::Copying,
        reason: None,
        since: None,
        checked_at: None,
        words: "Copying the last 30 days: 812 of 1,904.".to_owned(),
        copy: CopyStatus {
            phase: Phase::Recent,
            headers: [48213, 48213],
            recent: [812, 1904],
            rest: [0, 46309],
            bytes: [1240000000, 21000000000],
            days_left: Some(9),
            seconds_left: None,
        },
        budget: BudgetStatus {
            used: 1210000000,
            of: 2000000000,
            resumes_at: None,
        },
        warnings: Vec::new(),
    }
}

fn answers() -> Vec<Value> {
    let status = StatusAnswer {
        accounts: vec![AccountStatus {
            id: account("travail"),
            name: "Travail".to_owned(),
            state: "paused".to_owned(),
            words: Some("paused: disk full".to_owned()),
            messages: 3,
            size: 12_000,
            address: Some("ada@example.com".to_owned()),
            sync: Some(copying()),
            wire: Some(WireStatus {
                sent: [("UID FETCH".to_owned(), 12)].into(),
                ..WireStatus::default()
            }),
        }],
        reader_refused: Some(1),
    };
    vec![
        serde_json::to_value(&status).unwrap(),
        serde_json::to_value(GestureAnswer { journal: 88 }).unwrap(),
        serde_json::to_value(UndoAnswer {
            undone: 88,
            words: "Undone: archive by secretaire".to_owned(),
        })
        .unwrap(),
        serde_json::to_value(SubscribeAnswer { seq: 1204 }).unwrap(),
    ]
}

#[test]
fn every_client_line_reads_back() {
    for h in [hello(None), hello(Some("secretaire"))] {
        let line = ClientLine::Hello(h.clone()).to_line();
        assert_eq!(ClientLine::parse_hello(&line), Ok(h), "{line}");
    }
    for (id, request) in requests().into_iter().enumerate() {
        let id = id as u64 + 1;
        let line = ClientLine::Request {
            id,
            request: request.clone(),
        }
        .to_line();
        assert!(!line.contains('\n'));
        assert_eq!(
            ClientLine::parse_request(&line),
            Ok((id, request)),
            "{line}"
        );
    }
}

/// An app password crosses the link to the background process, which keeps
/// it: it is never printed on the way.
#[test]
fn an_app_password_is_never_printed() {
    let request = &requests()[4];
    let printed = format!("{request:?}");
    assert!(printed.contains("AppPassword(…)"), "{printed}");
    assert!(!printed.contains("abcd"), "{printed}");
    let line = ClientLine::Request {
        id: 1,
        request: request.clone(),
    }
    .to_line();
    assert!(
        line.contains(r#""app_password":"abcd efgh ijkl mnop""#),
        "{line}"
    );
    assert!(line.contains(r#""sign_in":"app-password""#), "{line}");
}

#[test]
fn every_server_line_reads_back() {
    let mut lines = vec![
        ServerLine::Welcome(Welcome {
            protocol: PROTOCOL,
            version: VERSION.to_owned(),
            accounts: vec![StoreAt {
                id: account("travail"),
                store: PathBuf::from("/data/hocus-owl/travail/store.sqlite"),
            }],
        }),
        ServerLine::Refused(Problem::protocol()),
        ServerLine::Answer(Answer {
            id: 8,
            outcome: Err(Problem::new("nothing_to_undo", "Nothing to undo in Perso.")),
        }),
        ServerLine::Event(Event::Changed {
            account: account("travail"),
            seq: 1204,
        }),
        ServerLine::Event(Event::Sync {
            account: account("travail"),
            sync: Box::new(copying()),
        }),
        ServerLine::Event(Event::Sync {
            account: account("perso"),
            sync: Box::new(SyncStatus {
                state: SyncState::NeedsSignIn,
                reason: Some(Reason::PasswordRefused),
                since: Some("2026-11-22T08:31:00Z".to_owned()),
                checked_at: Some("2026-11-22T08:30:12Z".to_owned()),
                words: "Gmail refused the app password of ada@example.net.".to_owned(),
                ..copying()
            }),
        }),
        ServerLine::Event(Event::Survey(Box::new(SurveyEvent {
            attempt: 3,
            facts: None,
            problem: Some(Problem::new("survey_failed", "Looking at Perso failed.")),
        }))),
        ServerLine::Event(Event::DesktopAccounts(DesktopAccountsAnswer {
            available: true,
            accounts: vec![DesktopAccount {
                goa_account: "account_1763000000_0".to_owned(),
                address: "Ada.Lovelace@gmail.com".to_owned(),
                kind: GoogleKind::Gmail,
                added: Some(account("perso")),
            }],
        })),
    ];
    lines.extend(answers().into_iter().enumerate().map(|(i, value)| {
        ServerLine::Answer(Answer {
            id: i as u64,
            outcome: Ok(value),
        })
    }));
    for message in lines {
        let line = message.to_line();
        assert!(!line.contains('\n'));
        assert_eq!(ServerLine::parse(&line), Ok(Some(message)), "{line}");
    }
    // Each answer reads as the type its request gives.
    let [status, gesture, undo, subscribe]: [Value; 4] = answers().try_into().unwrap();
    assert_eq!(
        answer_as::<StatusAnswer>(status).unwrap().accounts[0].messages,
        3
    );
    assert_eq!(answer_as::<GestureAnswer>(gesture).unwrap().journal, 88);
    assert_eq!(answer_as::<UndoAnswer>(undo).unwrap().undone, 88);
    assert_eq!(answer_as::<SubscribeAnswer>(subscribe).unwrap().seq, 1204);
}

#[test]
fn the_spec_s_example_lines_read() {
    assert_eq!(
        ClientLine::parse_hello(
            r#"{"hello": {"protocol": 1, "client": "mcp", "agent": "secretaire"}}"#
        ),
        Ok(hello(Some("secretaire")))
    );
    // An MCP server names its agent; the user's programs never do (an
    // agent beside them is not read).
    assert_eq!(
        ClientLine::parse_hello(r#"{"hello": {"protocol": 1, "client": "mcp"}}"#)
            .unwrap_err()
            .code,
        code::AGENT_UNNAMED
    );
    assert_eq!(
        ClientLine::parse_hello(r#"{"hello": {"protocol": 1, "client": "window"}}"#),
        Ok(hello(None))
    );
    assert_eq!(
        serde_json::to_value(hello(Some("secretaire"))).unwrap(),
        json!({"protocol": 1, "client": "mcp", "agent": "secretaire"})
    );
    assert_eq!(
        ServerLine::parse(
            r#"{"welcome": {"protocol": 1, "version": "0.1.0", "accounts": [{"id": "travail", "store": "/…/travail/store.sqlite"}]}}"#
        )
        .unwrap()
        .unwrap(),
        ServerLine::Welcome(Welcome {
            protocol: 1,
            version: "0.1.0".to_owned(),
            accounts: vec![StoreAt {
                id: account("travail"),
                store: PathBuf::from("/…/travail/store.sqlite"),
            }],
        })
    );
    assert_eq!(
        ClientLine::parse_request(
            r#"{"id": 7, "req": "gesture", "account": "travail", "gesture": {"kind": "archive", "messages": [4512, 4513]}}"#
        ),
        Ok((7, requests()[1].clone()))
    );
    assert_eq!(
        ServerLine::parse(r#"{"id": 7, "ok": {"journal": 88}}"#),
        Ok(Some(ServerLine::Answer(Answer {
            id: 7,
            outcome: Ok(json!({"journal": 88})),
        })))
    );
    assert_eq!(
        ClientLine::parse_request(r#"{"id": 8, "req": "undo", "account": "perso"}"#),
        Ok((8, requests()[2].clone()))
    );
    assert_eq!(
        ServerLine::parse(
            r#"{"id": 8, "error": {"code": "nothing_to_undo", "words": "Nothing to undo in Perso."}}"#
        ),
        Ok(Some(ServerLine::Answer(Answer {
            id: 8,
            outcome: Err(Problem::new("nothing_to_undo", "Nothing to undo in Perso.")),
        })))
    );
    assert_eq!(
        ServerLine::parse(r#"{"event": "changed", "account": "travail", "seq": 1204}"#),
        Ok(Some(ServerLine::Event(Event::Changed {
            account: account("travail"),
            seq: 1204,
        })))
    );
    let sync = r#"{"state": "copying", "words": "Copying the last 30 days: 812 of 1,904.",
 "copy": {"phase": "recent", "headers": [48213, 48213], "recent": [812, 1904],
          "rest": [0, 46309], "bytes": [1240000000, 21000000000], "days_left": 9},
 "budget": {"used": 1210000000, "of": 2000000000, "resumes_at": null}, "warnings": []}"#;
    assert_eq!(serde_json::from_str::<SyncStatus>(sync).unwrap(), copying());
    assert_eq!(
        ServerLine::parse(&format!(
            r#"{{"event": "sync", "account": "travail", "sync": {}}}"#,
            sync.replace('\n', "")
        )),
        Ok(Some(ServerLine::Event(Event::Sync {
            account: account("travail"),
            sync: Box::new(copying()),
        })))
    );
}

#[test]
fn unknown_fields_are_ignored() {
    assert_eq!(
        ClientLine::parse_hello(
            r#"{"hello": {"protocol": 1, "client": "window", "theme": "dark"}, "sent": 3}"#
        ),
        Ok(hello(None))
    );
    assert_eq!(
        ClientLine::parse_request(r#"{"id": 1, "req": "status", "verbose": true}"#),
        Ok((1, Request::Status))
    );
    assert_eq!(
        ClientLine::parse_request(r#"{"id": 2, "req": "undo", "account": "perso", "why": "oops"}"#),
        Ok((2, requests()[2].clone()))
    );
    assert!(matches!(
        ServerLine::parse(
            r#"{"welcome": {"protocol": 1, "version": "0.2.0", "accounts": [], "tray": true}}"#
        ),
        Ok(Some(ServerLine::Welcome(_)))
    ));
    assert_eq!(
        ServerLine::parse(r#"{"id": 3, "ok": {"seq": 4}, "took_ms": 2}"#),
        Ok(Some(ServerLine::Answer(Answer {
            id: 3,
            outcome: Ok(json!({"seq": 4})),
        })))
    );
    assert_eq!(
        answer_as::<SubscribeAnswer>(json!({"seq": 4, "oldest": 1})),
        Ok(SubscribeAnswer { seq: 4 })
    );
    assert!(matches!(
        ServerLine::parse(r#"{"event": "changed", "account": "travail", "seq": 5, "by": "sync"}"#),
        Ok(Some(ServerLine::Event(_)))
    ));
    // An event of a newer version is skipped, not an error.
    assert_eq!(ServerLine::parse(r#"{"event": "tray_clicked"}"#), Ok(None));
}

#[test]
fn an_unknown_request_is_answered_unknown_request() {
    let Err(Unread::Answer { id, problem }) =
        ClientLine::parse_request(r#"{"id": 9, "req": "send", "account": "travail"}"#)
    else {
        panic!("not answered");
    };
    assert_eq!(id, 9);
    assert_eq!(problem.code, "unknown_request");
    assert!(problem.words.contains("\"send\""), "{}", problem.words);
    // A known request whose fields do not read is answered too.
    let Err(Unread::Answer { problem, .. }) =
        ClientLine::parse_request(r#"{"id": 10, "req": "undo"}"#)
    else {
        panic!("not answered");
    };
    assert_eq!(problem.code, "bad_request");
    // A line with no id cannot be answered: it closes the connection.
    assert!(matches!(
        ClientLine::parse_request(r#"{"req": "status"}"#),
        Err(Unread::Fatal(_))
    ));
}

#[test]
fn another_protocol_number_is_refused_in_plain_words() {
    let refused =
        ClientLine::parse_hello(r#"{"hello": {"protocol": 2, "client": "window"}}"#).unwrap_err();
    assert_eq!(refused.code, "protocol");
    assert_eq!(
        refused.words,
        "The background process is another version of hocus-owl; restart it."
    );
    let not_hello = ClientLine::parse_hello(r#"{"id": 1, "req": "status"}"#).unwrap_err();
    assert_eq!(not_hello.code, "hello_first");
}
