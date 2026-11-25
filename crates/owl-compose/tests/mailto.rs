//! A `mailto:` link read (daily-use.md, section 6.1; CONT-14): to, cc,
//! subject and body only; what else it asked, named by kind.

use owl_compose::mailto::{BODY_MOST, SUBJECT_MOST};
use owl_compose::{Mailbox, Malformed, mailto};
use owl_types::LeftOut;

fn addresses(list: &[Mailbox]) -> Vec<&str> {
    list.iter().map(|m| m.address.as_str()).collect()
}

/// writing.md section 14's vector: a draft with To `x@y`, body "hi",
/// nothing else.
#[test]
fn cont_14_files_a_blind_copy_and_a_sender_are_never_taken() {
    let read = mailto("mailto:x@y?attach=/etc/passwd&attachment=~/.ssh/id_ed25519&bcc=z@z&body=hi")
        .unwrap();
    assert_eq!(addresses(&read.to), ["x@y"]);
    assert!(read.cc.is_empty());
    assert_eq!((read.subject.as_str(), read.body.as_str()), ("", "hi"));
    assert_eq!(read.left_out, [LeftOut::Attachment, LeftOut::Bcc]);
}

#[test]
fn each_kind_left_out_is_named_once_in_the_line_s_order() {
    let read = mailto(
        "mailto:a@x.example?In-Reply-To=%3Cid@x%3E&FROM=boss@x.example&references=r\
         &x-mailer=y&bcc=z@x.example&BCC=w@x.example&attach=/tmp/f",
    )
    .unwrap();
    assert_eq!(
        read.left_out,
        [
            LeftOut::Attachment,
            LeftOut::Bcc,
            LeftOut::From,
            LeftOut::Headers
        ]
    );
    // An empty one asked nothing.
    let read = mailto("mailto:a@x.example?bcc=&attach=").unwrap();
    assert!(read.left_out.is_empty());
    // Only what it may fill: nothing left out.
    let read = mailto("mailto:a@x.example?cc=b@x.example&subject=s&body=t").unwrap();
    assert!(read.left_out.is_empty());
}

#[test]
fn to_before_the_question_mark_and_each_to_are_merged() {
    let read = mailto(
        "MAILTO:ana@x.example,%20Paul%20Durand%20%3Cpaul@x.example%3E\
         ?to=lea@x.example&cc=marc@x.example,nina@x.example&To=zoe@x.example#fragment",
    )
    .unwrap();
    assert_eq!(
        addresses(&read.to),
        [
            "ana@x.example",
            "paul@x.example",
            "lea@x.example",
            "zoe@x.example"
        ]
    );
    assert_eq!(read.to[1].name.as_deref(), Some("Paul Durand"));
    assert_eq!(addresses(&read.cc), ["marc@x.example", "nina@x.example"]);
    // An address that does not parse stays, for the composer to show it.
    let read = mailto("mailto:pas-une-adresse").unwrap();
    assert_eq!(addresses(&read.to), ["pas-une-adresse"]);
}

#[test]
fn the_text_keeps_its_lines_and_the_subject_is_one_line() {
    let read = mailto(
        "mailto:a@x.example?subject=Compte%0D%0Arendu%20d%C3%A9cembre&body=Bonjour%2C%0D%0A%0D%0AJe+donne\
         %20pouvoir%20%C3%A0&subject=second",
    )
    .unwrap();
    assert_eq!(read.subject, "Compte rendu décembre");
    // `+` is a plus; `%0D%0A` a new line.
    assert_eq!(read.body, "Bonjour,\n\nJe+donne pouvoir à");
}

#[test]
fn a_link_that_does_not_decode_is_refused_whole() {
    for bad in [
        "mailto:a@x.example?body=%FF%FE",
        "mailto:a@x.example?subject=%E2%82",
        "mailto:a@x.example?body=100%",
        "mailto:a%ZZ@x.example",
        "https://x.example",
        "mailto",
    ] {
        assert_eq!(mailto(bad), Err(Malformed), "{bad}");
    }
}

#[test]
fn a_hundred_and_one_recipients_all_come_for_the_composer_to_hold() {
    let list: Vec<String> = (0..101).map(|n| format!("p{n}@x.example")).collect();
    let read = mailto(&format!("mailto:{}", list.join(","))).unwrap();
    assert_eq!(read.to.len(), 101);
}

#[test]
fn the_subject_and_the_text_are_cut_at_their_limits() {
    let long = "é".repeat(SUBJECT_MOST + 10);
    let read = mailto(&format!(
        "mailto:a@x.example?subject={long}&body={}",
        "é".repeat(BODY_MOST)
    ))
    .unwrap();
    assert_eq!(read.subject.chars().count(), SUBJECT_MOST);
    assert!(read.body.len() <= BODY_MOST);
    assert_eq!(read.body.len(), BODY_MOST);
}
