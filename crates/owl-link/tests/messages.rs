//! Every message of the protocol, written and read back; the spec's
//! example lines; unknown fields, requests and events.

use std::path::PathBuf;

use owl_config::{Colour, Presence, SignInMethod};
use owl_link::{
    AccountRequest, AccountStatus, AddAccount, Answer, AppPassword, BudgetStatus, ClientLine,
    CopyAction, CopyStatus, DraftRequest, Event, GestureAnswer, GestureEvent, GestureRequest,
    Hello, PROTOCOL, Phase, Problem, RecordState, Request, ServerLine, SettingsRequest, ShowPlace,
    ShowSheet, Speaker, StatusAnswer, StoreAt, SubscribeAnswer, SyncState, SyncStatus, UndoAnswer,
    Unread, VERSION, Welcome, WindowRequest, WireStatus, answer_as, code,
};
use owl_link::{DesktopAccount, DesktopAccountsAnswer, GoogleKind, SurveyEvent};
use owl_link::{
    DraftEvent, DraftFieldsLine, NotificationsStatus, OutboxAction, OutboxEvent, Person,
};
use owl_types::{
    AccountId, Actor, AgentName, AgentsDo, ConversationId, DraftId, DraftMode, DraftState, Gesture,
    GestureKind, LocalId, OutboxId, OutboxState, Reason, ThreadId,
};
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
        Request::Window(WindowRequest::Status),
        Request::Gesture(GestureRequest::Gesture {
            account: account("travail"),
            gesture: Gesture::on_messages(GestureKind::Archive, vec![LocalId(4512), LocalId(4513)]),
        }),
        Request::Gesture(GestureRequest::Undo {
            account: account("perso"),
        }),
        Request::Window(WindowRequest::Subscribe {
            account: account("travail"),
            after: 1204,
        }),
        Request::Account(AccountRequest::AddAccount(AddAccount::Direct {
            name: "Perso".to_owned(),
            address: "ada@example.net".to_owned(),
            sign_in: SignInMethod::AppPassword,
            presence: Presence::OnDemand,
            app_password: Some(AppPassword::new("abcd efgh ijkl mnop")),
        })),
        Request::Account(AccountRequest::StartCopy {
            account: account("perso"),
        }),
        Request::Account(AccountRequest::Copy {
            account: account("travail"),
            action: CopyAction::Pause,
        }),
        Request::Gesture(GestureRequest::SetApart {
            account: account("travail"),
            conversation: "t2210".to_owned(),
            on: true,
        }),
        Request::Settings(SettingsRequest::SetApartList {
            account: account("travail"),
            cursor: Some("1790007200:2".to_owned()),
        }),
        // The window's (window-reading.md, section 14).
        Request::Account(AccountRequest::TrySignIn {
            address: "ada@example.net".to_owned(),
            sign_in: SignInMethod::AppPassword,
            goa_account: None,
            server: Some("imap.example.net:993".to_owned()),
            app_password: Some(AppPassword::new("abcd efgh ijkl mnop")),
            smtp: Some("smtp.example.net:587".to_owned()),
            smtp_tls: Some(owl_config::SmtpTls::Starttls),
            user: Some("ada".to_owned()),
        }),
        Request::Account(AccountRequest::ForgetAttempt { attempt: 3 }),
        Request::Account(AccountRequest::AddAccount(AddAccount::Attempt {
            attempt: 3,
            name: "Perso".to_owned(),
            colour: Some(Colour::try_from("#2f7d5b".to_owned()).unwrap()),
            presence: Presence::Window,
        })),
        Request::Settings(SettingsRequest::SetAccount {
            account: account("perso"),
            name: None,
            colour: None,
            presence: Some(Presence::OnDemand),
            set_apart_secrets: Some(false),
            set_apart_confidential: None,
            agents_do: None,
            archive_folder: None,
            display_name: None,
            signature: None,
            imap: None,
            smtp: None,
            smtp_tls: None,
            user: None,
            addresses: None,
        }),
        // Sprint 9's: "Modifier les serveurs" (opening.md section 3.3).
        Request::Settings(SettingsRequest::SetAccount {
            account: account("club"),
            name: None,
            colour: None,
            presence: None,
            set_apart_secrets: None,
            set_apart_confidential: None,
            agents_do: None,
            archive_folder: None,
            display_name: None,
            signature: None,
            imap: Some("imap.fastmail.com:993".to_owned()),
            smtp: Some(String::new()),
            smtp_tls: None,
            user: Some("tresorier@club.example".to_owned()),
            addresses: None,
        }),
        // Sprint 6's (triage.md, section 12).
        Request::Gesture(GestureRequest::Gesture {
            account: account("travail"),
            gesture: Gesture::on(
                GestureKind::Later,
                vec![
                    ConversationId::Thread(ThreadId(1832)),
                    ConversationId::Message(LocalId(4512)),
                ],
            )
            .until(1_796_288_400),
        }),
        Request::Gesture(GestureRequest::Gesture {
            account: account("travail"),
            gesture: Gesture::on(
                GestureKind::AddLabel,
                vec![ConversationId::Thread(ThreadId(7))],
            )
            .with_label("revue demandée"),
        }),
        Request::Gesture(GestureRequest::Opened {
            account: account("travail"),
            conversation: ConversationId::Thread(ThreadId(1832)),
            spam: false,
        }),
        Request::Gesture(GestureRequest::Opened {
            account: account("travail"),
            conversation: ConversationId::Thread(ThreadId(1833)),
            spam: true,
        }),
        Request::Gesture(GestureRequest::Retry {
            account: account("travail"),
            record: 88,
        }),
        Request::Gesture(GestureRequest::Drop {
            account: account("travail"),
            record: 88,
        }),
        Request::Settings(SettingsRequest::SetAccount {
            account: account("perso"),
            name: None,
            colour: None,
            presence: None,
            set_apart_secrets: None,
            set_apart_confidential: None,
            agents_do: Some(AgentsDo::Tidy),
            archive_folder: Some("Archives".to_owned()),
            display_name: Some("Ada Lovelace".to_owned()),
            signature: Some("Ada\nLovelace Ltd".to_owned()),
            imap: None,
            smtp: None,
            smtp_tls: None,
            user: None,
            addresses: None,
        }),
        Request::Account(AccountRequest::RemoveAccount {
            account: account("perso"),
            keep: true,
        }),
        Request::Account(AccountRequest::FetchNow {
            account: account("perso"),
            message: LocalId(4512),
        }),
        Request::Window(WindowRequest::ShowWindow {
            account: None,
            mailto: None,
        }),
        // Sprint 8's (daily-use.md, section 1.8).
        Request::Window(WindowRequest::WindowState {
            focused: true,
            account: Some(account("travail")),
        }),
        Request::Window(WindowRequest::WindowState {
            focused: false,
            account: None,
        }),
        Request::Window(WindowRequest::Report),
        Request::Window(WindowRequest::ReaderRefused { errno: 1 }),
        // Sprint 7's (writing.md, section 12).
        Request::Draft(DraftRequest::DraftOpen {
            account: account("travail"),
            mode: DraftMode::ReplyAll,
            conversation: Some(ConversationId::Thread(ThreadId(1832))),
            message: Some(LocalId(4512)),
            draft: None,
            mailto: None,
        }),
        // Sprint 8's (daily-use.md, section 6).
        Request::Draft(DraftRequest::DraftOpen {
            account: account("perso"),
            mode: DraftMode::New,
            conversation: None,
            message: None,
            draft: None,
            mailto: Some("mailto:ada@example.com?subject=Bonjour&bcc=x@example.com".to_owned()),
        }),
        Request::Window(WindowRequest::ShowWindow {
            account: None,
            mailto: Some("mailto:ada@example.com".to_owned()),
        }),
        Request::Draft(DraftRequest::DraftSave {
            account: account("travail"),
            draft: DraftId(12),
            fields: DraftFieldsLine {
                to: vec![Person {
                    name: Some("Gérard Lenoir".to_owned()),
                    address: "gerard@example.com".to_owned(),
                }],
                subject: "Re: Compte rendu".to_owned(),
                text: "Merci, je regarde.".to_owned(),
                ..DraftFieldsLine::default()
            },
        }),
        Request::Draft(DraftRequest::DraftAttach {
            account: account("travail"),
            draft: DraftId(12),
            path: PathBuf::from("/run/user/1000/doc/4f2a/rapport.pdf"),
        }),
        Request::Draft(DraftRequest::DraftDetach {
            account: account("travail"),
            draft: DraftId(12),
            attachment: 3,
        }),
        Request::Draft(DraftRequest::DraftClose {
            account: account("travail"),
            draft: DraftId(12),
        }),
        Request::Draft(DraftRequest::DraftDiscard {
            account: account("travail"),
            draft: DraftId(12),
        }),
        Request::Draft(DraftRequest::Send {
            account: account("travail"),
            draft: DraftId(12),
        }),
        Request::Draft(DraftRequest::Outbox {
            account: account("travail"),
            entry: OutboxId(5),
            action: OutboxAction::KeepAsDraft,
        }),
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
            pruned: Some(owl_link::PrunedStatus {
                at: "2026-11-25T08:00:00Z".to_owned(),
                seconds_ago: 7_200,
                records: 1_204,
                changes: 40_000,
                drafts: 3,
                bytes: 41_000_000,
            }),
        }],
        reader_refused: Some(1),
        notifications: Some(NotificationsStatus {
            open: 2,
            server: Some("GNOME Shell 46.0".to_owned()),
        }),
        version: Some("0.1.0+202611251053.g4c6e782".to_owned()),
        program: Some("/usr/libexec/hocus-owl/hocus-owl-daemon".into()),
        service: Some("systemd".to_owned()),
        restarting: None,
    };
    vec![
        serde_json::to_value(&status).unwrap(),
        serde_json::to_value(GestureAnswer {
            journal: 88,
            state: Some(RecordState::Waiting),
            conversations: 4,
            messages: 9,
        })
        .unwrap(),
        serde_json::to_value(UndoAnswer {
            undone: 88,
            entry: None,
            words: "Undone: 4 conversations read and archived by secretaire".to_owned(),
            kind: Some(GestureKind::Archive),
            by: Some(Actor::Agent(AgentName::new("secretaire").unwrap())),
            conversations: 4,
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
            request: Box::new(request.clone()),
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
        request: Box::new(request.clone()),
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
            kinds: owl_link::Kinds::all(),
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
        ServerLine::Event(Event::Gesture(Box::new(GestureEvent {
            account: account("travail"),
            record: 88,
            kind: GestureKind::Archive,
            who: Actor::Agent(AgentName::new("secretaire").unwrap()),
            conversations: 4,
            state: RecordState::Refused,
            done: 7,
            moot: 1,
            refused: 1,
            words: Some("[CANNOT] Not now".to_owned()),
            draft: None,
        }))),
        ServerLine::Event(Event::Draft(Box::new(DraftEvent {
            account: account("travail"),
            draft: 12,
            state: DraftState::Open,
            saved_at: "2026-11-23T08:52:00Z".to_owned(),
            words: None,
            kept_here: Some(owl_link::KeptHere::Day),
            elsewhere_at: None,
        }))),
        ServerLine::Event(Event::Outbox(Box::new(OutboxEvent {
            account: account("travail"),
            entry: 5,
            draft: 12,
            state: OutboxState::Held,
            hold_ms: Some(10_000),
            words: None,
            sent_copy: Some(owl_types::SentCopy::Pending),
            from: None,
            copy_from: None,
        }))),
        ServerLine::Event(Event::Show {
            account: None,
            conversation: None,
            message: None,
            activation_token: None,
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        }),
        ServerLine::Event(Event::Show {
            account: Some(account("travail")),
            conversation: Some(ConversationId::Thread(ThreadId(1832))),
            message: None,
            activation_token: Some("gnome-shell/hocus-owl/2-12345_TIME0".to_owned()),
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        }),
        ServerLine::Event(Event::Close),
        ServerLine::Event(Event::Upgrading {
            version: "0.1.0+202611251053.g4c6e782".to_owned(),
        }),
        ServerLine::Event(Event::DesktopAccounts(DesktopAccountsAnswer {
            available: true,
            accounts: vec![DesktopAccount {
                goa_account: "account_1763000000_0".to_owned(),
                address: "_Ada.Lovelace@gmail.com".to_owned(),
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

/// Daily-use.md, section 1.8: `window_state` as the window writes it;
/// `show` as Sprint 5 wrote it still reads, and with a conversation and the
/// compositor's token; `close` (window-reading.md, section 11).
#[test]
fn the_window_s_state_and_show_lines_read() {
    assert_eq!(
        ClientLine::parse_request(
            r#"{"id": 3, "req": "window_state", "focused": true, "account": "travail"}"#
        ),
        Ok((
            3,
            Request::Window(WindowRequest::WindowState {
                focused: true,
                account: Some(account("travail")),
            })
        ))
    );
    assert_eq!(
        ServerLine::parse(r#"{"event": "show", "account": "travail"}"#),
        Ok(Some(ServerLine::Event(Event::Show {
            account: Some(account("travail")),
            conversation: None,
            message: None,
            activation_token: None,
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        })))
    );
    assert_eq!(
        ServerLine::parse(
            r#"{"event": "show", "account": "travail", "conversation": "t1832", "activation_token": "x-1"}"#
        ),
        Ok(Some(ServerLine::Event(Event::Show {
            account: Some(account("travail")),
            conversation: Some(ConversationId::Thread(ThreadId(1832))),
            message: None,
            activation_token: Some("x-1".to_owned()),
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        })))
    );
    // A notification's click: a sign-in's sheet, a stuck send's entry
    // (daily-use.md, sections 4.6 and 5.3).
    assert_eq!(
        ServerLine::parse(r#"{"event": "show", "account": "perso", "sheet": "reconnect"}"#),
        Ok(Some(ServerLine::Event(Event::Show {
            account: Some(account("perso")),
            conversation: None,
            message: None,
            activation_token: None,
            sheet: Some(ShowSheet::Reconnect),
            place: None,
            outbox: None,
            mailto: None,
        })))
    );
    let stuck = Event::Show {
        account: Some(account("travail")),
        conversation: None,
        message: None,
        activation_token: None,
        sheet: None,
        place: Some(ShowPlace::Outbox),
        outbox: Some(OutboxId(7)),
        mailto: None,
    };
    assert_eq!(
        ServerLine::Event(stuck.clone()).to_line(),
        r#"{"account":"travail","event":"show","outbox":7,"place":"outbox"}"#
    );
    assert_eq!(
        ServerLine::parse(r#"{"event": "show", "account": "x", "place": "set-apart"}"#)
            .ok()
            .flatten()
            .map(|line| matches!(
                line,
                ServerLine::Event(Event::Show {
                    place: Some(ShowPlace::SetApart),
                    ..
                })
            )),
        Some(true)
    );
    // The tray's click on a window that has the keyboard (#133).
    assert_eq!(
        ServerLine::parse(r#"{"event": "close"}"#),
        Ok(Some(ServerLine::Event(Event::Close)))
    );
    // The background process replaced by another version (daily-use.md,
    // section 3.8).
    assert_eq!(
        ServerLine::parse(r#"{"event": "upgrading", "version": "0.1.0+202611251053.g4c6e782"}"#),
        Ok(Some(ServerLine::Event(Event::Upgrading {
            version: "0.1.0+202611251053.g4c6e782".to_owned()
        })))
    );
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
            kinds: owl_link::Kinds::all(),
        })))
    );
    // What moved, when the background process says it; a kind this one
    // does not know reads as anything.
    assert_eq!(
        ServerLine::parse(
            r#"{"event": "changed", "account": "travail", "seq": 1205, "kinds": ["content"]}"#
        ),
        Ok(Some(ServerLine::Event(Event::Changed {
            account: account("travail"),
            seq: 1205,
            kinds: owl_link::Kinds {
                content: true,
                ..owl_link::Kinds::default()
            },
        })))
    );
    assert_eq!(
        ServerLine::parse(
            r#"{"event": "changed", "account": "travail", "seq": 1206, "kinds": ["rows", "moods"]}"#
        ),
        Ok(Some(ServerLine::Event(Event::Changed {
            account: account("travail"),
            seq: 1206,
            kinds: owl_link::Kinds::all(),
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

/// Sprint 6's lines (triage.md, section 12): only additions, so a line of
/// Sprint 2 still reads, and the new ones read as written.
#[test]
fn the_gesture_lines_read() {
    let travail = account("travail");
    assert_eq!(
        ClientLine::parse_request(
            r#"{"id": 11, "req": "gesture", "account": "travail",
                "gesture": {"kind": "later", "conversations": ["t1832", "m4512"],
                            "until": 1796288400}}"#
        ),
        Ok((
            11,
            Request::Gesture(GestureRequest::Gesture {
                account: travail.clone(),
                gesture: Gesture::on(
                    GestureKind::Later,
                    vec![
                        ConversationId::Thread(ThreadId(1832)),
                        ConversationId::Message(LocalId(4512)),
                    ],
                )
                .until(1_796_288_400),
            })
        ))
    );
    assert_eq!(
        ClientLine::parse_request(
            r#"{"id": 12, "req": "opened", "account": "travail", "conversation": "t1832"}"#
        ),
        Ok((
            12,
            Request::Gesture(GestureRequest::Opened {
                account: travail.clone(),
                conversation: ConversationId::Thread(ThreadId(1832)),
                spam: false,
            })
        ))
    );
    assert_eq!(
        ClientLine::parse_request(
            r#"{"id": 13, "req": "drop", "account": "travail", "record": 88}"#
        ),
        Ok((
            13,
            Request::Gesture(GestureRequest::Drop {
                account: travail.clone(),
                record: 88,
            })
        ))
    );
    assert_eq!(
        ServerLine::parse(
            r#"{"event": "gesture", "account": "travail", "record": 88, "kind": "archive",
                "who": "agent:secretaire", "conversations": 4, "state": "refused",
                "done": 7, "moot": 1, "refused": 1, "words": "[CANNOT] Not now"}"#
        ),
        Ok(Some(ServerLine::Event(Event::Gesture(Box::new(
            GestureEvent {
                account: travail,
                record: 88,
                kind: GestureKind::Archive,
                who: Actor::Agent(AgentName::new("secretaire").unwrap()),
                conversations: 4,
                state: RecordState::Refused,
                done: 7,
                moot: 1,
                refused: 1,
                words: Some("[CANNOT] Not now".to_owned()),
                draft: None,
            }
        )))))
    );
    // Sprint 2's answers still read.
    assert_eq!(
        answer_as::<GestureAnswer>(json!({"journal": 88})),
        Ok(GestureAnswer {
            journal: 88,
            state: None,
            conversations: 0,
            messages: 0,
        })
    );
    assert_eq!(
        answer_as::<UndoAnswer>(json!({"undone": 88, "words": "Undone: archive"}))
            .unwrap()
            .kind,
        None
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
        Ok((1, Request::Window(WindowRequest::Status)))
    );
    assert_eq!(
        ClientLine::parse_request(r#"{"id": 2, "req": "undo", "account": "perso", "why": "oops"}"#),
        Ok((2, requests()[2].clone()))
    );
    // In a gesture too, and in its event.
    let Ok((3, Request::Gesture(GestureRequest::Gesture { gesture, .. }))) =
        ClientLine::parse_request(
            r#"{"id": 3, "req": "gesture", "account": "travail", "batch": "x",
            "gesture": {"kind": "mark_read", "conversations": ["t1"], "toast": false}}"#,
        )
    else {
        panic!("a gesture with an unknown field was not read");
    };
    assert_eq!(gesture.conversations, [ConversationId::Thread(ThreadId(1))]);
    assert!(matches!(
        ServerLine::parse(
            r#"{"event": "gesture", "account": "travail", "record": 9, "kind": "mark_read",
                "who": "user", "conversations": 1, "state": "done", "done": 1, "moot": 0,
                "refused": 0, "origin": "window"}"#
        ),
        Ok(Some(ServerLine::Event(Event::Gesture(_))))
    ));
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
    // Sprint 7's lines too.
    let Ok((4, Request::Draft(DraftRequest::DraftSave { fields, .. }))) = ClientLine::parse_request(
        r#"{"id": 4, "req": "draft_save", "account": "travail", "draft": 12, "to": [],
            "subject": "Re: Compte rendu", "text": "Merci", "attachments": [3], "caret": 5}"#,
    ) else {
        panic!("a draft's save with an unknown field was not read");
    };
    assert_eq!(
        (fields.subject.as_str(), fields.text.as_str()),
        ("Re: Compte rendu", "Merci")
    );
    assert!(matches!(
        ClientLine::parse_request(
            r#"{"id": 5, "req": "draft_open", "account": "travail", "mode": "new",
                "mailto": "mailto:ada@example.com"}"#
        ),
        Ok((
            5,
            Request::Draft(DraftRequest::DraftOpen {
                mode: DraftMode::New,
                ..
            })
        ))
    ));
    assert!(matches!(
        ServerLine::parse(
            r#"{"event": "outbox", "account": "travail", "entry": 5, "draft": 12,
                "state": "sent", "copy": "found"}"#
        ),
        Ok(Some(ServerLine::Event(Event::Outbox(_))))
    ));
    assert!(matches!(
        ServerLine::parse(
            r#"{"event": "draft", "account": "travail", "draft": 12, "state": "closed",
                "saved_at": "2026-11-23T08:52:00Z", "versions": 3}"#
        ),
        Ok(Some(ServerLine::Event(Event::Draft(_))))
    ));
    // An event of a newer version is skipped, not an error.
    assert_eq!(ServerLine::parse(r#"{"event": "tray_clicked"}"#), Ok(None));
}

#[test]
fn an_unknown_request_is_answered_unknown_request() {
    let Err(Unread::Answer { id, problem }) =
        ClientLine::parse_request(r#"{"id": 9, "req": "send_later", "account": "travail"}"#)
    else {
        panic!("not answered");
    };
    assert_eq!(id, 9);
    assert_eq!(problem.code, "unknown_request");
    assert!(
        problem.words.contains("\"send_later\""),
        "{}",
        problem.words
    );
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
        "The background process is another version of Hocus Owl; restart it."
    );
    let not_hello = ClientLine::parse_hello(r#"{"id": 1, "req": "status"}"#).unwrap_err();
    assert_eq!(not_hello.code, "hello_first");
}
