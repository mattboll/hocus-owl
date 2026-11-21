//! What headers give: the date and its source (SYNC-90), threading ids
//! (CONT-49), addresses; a message parsed from its header fields alone,
//! as the copy's first phase has it.

use owl_mime::{DateSource, Parsed, Role};

use crate::common::{crlf, read};

#[test]
fn without_a_date_it_is_dated_internal() {
    let m = read(&crlf("Subject: sans date\n\ncorps\n"));
    assert_eq!(
        (m.date, m.date_source),
        (1_700_000_000, DateSource::Internal)
    );
    let m = read(&crlf(
        "Subject: date cassée\nDate: le jour d'après\n\ncorps\n",
    ));
    assert_eq!(m.date_source, DateSource::Internal);
    let m = read(&crlf("Date: Tue, 14 Nov 2023 22:13:20 +0100\n\ncorps\n"));
    assert_eq!((m.date, m.date_source), (1_699_996_400, DateSource::Header));
}

#[test]
fn threading_ids_and_addresses_from_the_header_fields() {
    let m = read(&crlf(
        "From: =?utf-8?Q?Ana=C3=AFs?= <Anais@Example.com>\n\
         Sender: <secretariat@example.com>\n\
         To: Bob <bob@example.org>, Équipe: carole@example.org, <dan@example.org>;\n\
         Cc: <eve@example.net>\nReply-To: <reponses@example.com>\n\
         Subject: =?utf-8?Q?R=C3=A9union?=\n\
         Message-ID: <c@owl.example>\n\
         In-Reply-To: your message of Monday <b@owl.example>\n\
         References: <a@owl.example>\n (a comment) <b@owl.example> <broken\n\n",
    ));
    assert_eq!(m.subject, "Réunion");
    assert_eq!(m.message_id.as_deref(), Some("c@owl.example"));
    assert_eq!(m.in_reply_to.as_deref(), Some("b@owl.example"));
    assert_eq!(m.references, ["a@owl.example", "b@owl.example"]);
    assert_eq!(m.sender, "Anaïs");
    let roles: Vec<(Role, &str)> = m
        .addresses
        .iter()
        .map(|a| (a.role, a.address.as_str()))
        .collect();
    assert_eq!(
        roles,
        [
            (Role::From, "Anais@Example.com"),
            (Role::Sender, "secretariat@example.com"),
            (Role::ReplyTo, "reponses@example.com"),
            (Role::To, "bob@example.org"),
            (Role::To, "carole@example.org"),
            (Role::To, "dan@example.org"),
            (Role::Cc, "eve@example.net"),
        ]
    );
    // In-Reply-To alone still gives a parent.
    let m = read(&crlf("In-Reply-To: <p@owl.example>\n\nx\n"));
    assert_eq!(m.references, ["p@owl.example"]);
}

#[test]
fn nothing_to_parse_is_failed_not_a_panic() {
    assert_eq!(owl_mime::parse(b"", 0), Parsed::Failed);
}
