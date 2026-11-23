//! Gmail's lines, as its documentation gives them (fixtures written by us,
//! `tests/fixtures/x-gm/`), through the library's parser and ours: the
//! `X-GM-*` items, `MODSEQ`, labels quoted, escaped, non-ASCII and nested,
//! the French special-use names, and Gmail's refusals.

use owl_imap::{Class, Credentials, Item, Kind, Role, Wire, connect};

use crate::common::{Transcript, bench_credentials, server};

fn header_fields() -> Item {
    Item::HeaderFields(vec!["Subject".to_owned(), "Message-ID".to_owned()])
}

#[tokio::test]
async fn gmail_s_items_and_labels_parse() {
    let transcript = Transcript::play("x-gm/labels-mutf7");
    let wire = Wire::default();
    let mut session = connect(&server(transcript.addr()), &bench_credentials(), &wire)
        .await
        .unwrap();
    assert!(session.is_gmail());
    assert!(session.enabled("CONDSTORE"));
    assert!(!session.utf8());

    let mailboxes = session.list().await.unwrap();
    let find = |role| mailboxes.iter().find(|m| m.role == Some(role)).unwrap();
    assert_eq!(find(Role::All).name, "[Gmail]/Tous les messages");
    assert_eq!(find(Role::Drafts).name, "[Gmail]/Brouillons");
    assert_eq!(find(Role::Sent).name, "[Gmail]/Messages envoyés");
    assert_eq!(find(Role::Sent).wire, "[Gmail]/Messages envoy&AOk-s");
    assert_eq!(find(Role::Important).name, "[Gmail]/Important");
    assert_eq!(find(Role::Junk).name, "[Gmail]/Spam");
    assert_eq!(find(Role::Trash).name, "[Gmail]/Corbeille");
    assert_eq!(find(Role::Inbox).name, "INBOX");
    let names: Vec<&str> = mailboxes.iter().map(|m| m.name.as_str()).collect();
    assert!(
        names.contains(&"Projets/Été") && names.contains(&"a/b/c"),
        "{names:?}"
    );
    let gmail = mailboxes.iter().find(|m| m.name == "[Gmail]").unwrap();
    assert!(!gmail.selectable);

    let all = find(Role::All).wire.clone();
    let examined = session.examine(&all).await.unwrap();
    assert_eq!(examined.exists, 2993);
    assert_eq!(examined.uid_validity, Some(11));
    assert_eq!(examined.uid_next, Some(3001));
    assert_eq!(examined.highest_modseq, Some(41305));

    let items = [
        Item::Flags,
        Item::InternalDate,
        Item::Size,
        Item::ModSeq,
        Item::GmMsgId,
        Item::GmThrId,
        Item::GmLabels,
        header_fields(),
    ];
    let fetched = session.uid_fetch("2998:3000", &items, None).await.unwrap();
    // The unsolicited flag change, without a UID, is not one of them.
    assert_eq!(fetched.len(), 3, "{fetched:#?}");

    let first = &fetched[0];
    assert_eq!(first.uid, 2998);
    assert_eq!(first.gm_msgid, Some(1_784_516_920_813_215_837));
    assert_eq!(first.gm_thrid, Some(1_784_516_920_813_215_837));
    assert_eq!(first.modseq, Some(41290));
    assert_eq!(first.flags.as_deref(), Some(&["\\Seen".to_owned()][..]));
    assert_eq!(first.size, Some(4812));
    assert_eq!(first.internal_date.unwrap().unix, 1_795_252_364);
    assert_eq!(
        first.gm_labels.as_deref(),
        Some(&["\\Inbox", "\\Important", "Projets/Été", "a/b/c"].map(String::from)[..])
    );
    assert_eq!(
        first.header.as_deref(),
        Some(&b"Subject: Budget\r\n\r\n"[..])
    );

    let second = &fetched[1];
    assert_eq!(second.uid, 2999);
    assert_eq!(second.gm_thrid, first.gm_thrid);
    assert_eq!(second.gm_msgid, Some(1_784_517_011_225_106_442));
    assert_eq!(second.flags.as_deref(), Some(&[][..]));
    assert_eq!(second.internal_date.unwrap().offset_minutes, 60);
    assert_eq!(
        second.gm_labels.as_deref(),
        Some(&["Muy Importante", "say \"hi\"", "\\Sent"].map(String::from)[..])
    );

    let third = &fetched[2];
    assert_eq!(third.gm_labels.as_deref(), Some(&[][..]));
    assert_eq!(
        third.flags.as_deref(),
        Some(&["\\Seen", "\\Flagged", "$Phishing"].map(String::from)[..])
    );

    session.logout().await.unwrap();
    transcript.finish();
    assert!(wire.counts().refused.is_empty());
}

#[tokio::test]
async fn with_utf8_accept_names_and_labels_travel_in_utf8() {
    let transcript = Transcript::play("x-gm/labels-utf8");
    let mut session = connect(
        &server(transcript.addr()),
        &bench_credentials(),
        &Wire::default(),
    )
    .await
    .unwrap();
    assert!(session.utf8());
    let mailboxes = session.list().await.unwrap();
    let sent = mailboxes
        .iter()
        .find(|m| m.role == Some(Role::Sent))
        .unwrap();
    assert_eq!(sent.wire, "[Gmail]/Messages envoyés");
    assert_eq!(sent.name, sent.wire);
    // In UTF-8, `&-` is just what it says.
    assert!(mailboxes.iter().any(|m| m.name == "A &- B"));
    assert!(mailboxes.iter().any(|m| m.name == "Projets/Été"));

    let wire = sent.wire.clone();
    session.examine(&wire).await.unwrap();
    let fetched = session
        .uid_fetch("1:*", &[Item::GmLabels], None)
        .await
        .unwrap();
    assert_eq!(
        fetched[0].gm_labels.as_deref(),
        Some(&["\\Inbox", "Projets/Été", "a/b/c", "Important"].map(String::from)[..])
    );
    session.logout().await.unwrap();
    transcript.finish();
}

#[tokio::test]
async fn a_label_list_the_parser_cannot_read_is_an_error_not_no_labels() {
    let transcript = Transcript::play("x-gm/labels-literal");
    let mut session = connect(
        &server(transcript.addr()),
        &bench_credentials(),
        &Wire::default(),
    )
    .await
    .unwrap();
    session.examine("INBOX").await.unwrap();
    let error = session
        .uid_fetch("1", &[Item::GmLabels], None)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &Kind::Unreadable);
    assert_eq!(error.class(), Class::Bug);
    drop(session);
    transcript.finish();
}

#[tokio::test]
async fn a_refused_token_is_answered_once_then_needs_sign_in() {
    let transcript = Transcript::play("x-gm/xoauth2-refused");
    let credentials = Credentials::XOAuth2 {
        user: "owl@example.com",
        token: "ya29.not-a-real-token",
    };
    let wire = Wire::default();
    let error = connect(&server(transcript.addr()), &credentials, &wire)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &Kind::AuthenticationFailed);
    assert_eq!(error.class(), Class::Reauth);
    assert_eq!(error.during(), "AUTHENTICATE");
    transcript.finish();
    let counts = wire.counts();
    assert_eq!(counts.sent.keys().collect::<Vec<_>>(), ["AUTHENTICATE"]);
    assert!(counts.refused.is_empty());
}

#[tokio::test]
async fn too_many_connections_at_the_greeting_is_a_slow_retry() {
    let transcript = Transcript::play("x-gm/crowded");
    let error = connect(
        &server(transcript.addr()),
        &bench_credentials(),
        &Wire::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind(), &Kind::TooManyConnections);
    assert!(
        matches!(error.class(), Class::Retry { after } if after.as_secs() == 120),
        "{error}"
    );
    transcript.finish();
}

#[tokio::test]
async fn the_bandwidth_limit_stops_for_an_hour_at_least() {
    let transcript = Transcript::play("x-gm/bandwidth");
    let mut session = connect(
        &server(transcript.addr()),
        &bench_credentials(),
        &Wire::default(),
    )
    .await
    .unwrap();
    let error = session.examine("INBOX").await.unwrap_err();
    assert_eq!(error.kind(), &Kind::Limited);
    assert!(
        matches!(error.class(), Class::Limited { at_least } if at_least.as_secs() == 3600),
        "{error}"
    );
    // The connection is gone: nothing more is sent on it.
    assert_eq!(session.noop().await.unwrap_err().kind(), &Kind::Limited);
    drop(session);
    transcript.finish();
}
