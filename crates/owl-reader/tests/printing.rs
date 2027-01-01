//! The print (#268, gmail-misses.md section 4): a conversation's heads and
//! bodies made a vector PDF by the reader, on the paper the dialog set up:
//! its pages and its text, read back by `pdf-extract`.

use owl_reader::{Body, ErrorCode, Event, Paper, Print, PrintMail, Request};

use crate::common::Session;

fn mail(from: &str, body: Body) -> PrintMail {
    PrintMail {
        from: from.to_owned(),
        address: "claire.dumas@exemple.example".to_owned(),
        date: "jeudi 3 décembre 2026, 14:00".to_owned(),
        lines: vec![("À".to_owned(), "Alex Martin".to_owned())],
        body,
        parts: Vec::new(),
        images: Vec::new(),
    }
}

fn print(session: &mut Session, mails: Vec<PrintMail>) -> Vec<u8> {
    let events = session.ask(Request::Print(Box::new(Print {
        job: 40,
        paper: Paper::A4,
        account: "alex.martin@exemple.example".to_owned(),
        subject: "Plan du lancement".to_owned(),
        count: "2 mails".to_owned(),
        mails,
    })));
    match events.as_slice() {
        [Event::Printed { job: 40, pdf }] => pdf.clone(),
        other => panic!("not printed: {other:?}"),
    }
}

#[test]
fn two_mails_at_a4_are_pages_of_their_heads_and_bodies_text() {
    let mut session = Session::start();
    // Sixty paragraphs: more than a page of A4.
    let long: String = (1..=60)
        .map(|i| format!("<p>Paragraphe {i} du plan, assez long pour tenir sur une ligne.</p>"))
        .collect();
    let pdf = print(
        &mut session,
        vec![
            mail("Claire Dumas", Body::Html(long)),
            mail(
                "Alex Martin",
                Body::Text("Merci, je relis ce soir.".to_owned()),
            ),
        ],
    );
    assert!(pdf.starts_with(b"%PDF-"), "a PDF");
    // To look at it: `OWL_SHOTS=DIR`.
    if let Some(dir) = std::env::var_os("OWL_SHOTS") {
        std::fs::write(std::path::Path::new(&dir).join("s59-print.pdf"), &pdf).unwrap();
    }
    let pages = pdf_extract::extract_text_from_mem_by_pages(&pdf).expect("a PDF pdf-extract reads");
    assert!(pages.len() >= 2, "{} pages", pages.len());
    let first = &pages[0];
    for words in [
        "Plan du lancement",
        "alex.martin@exemple.example",
        "2 mails",
        "Claire Dumas",
        "Paragraphe 1 du plan",
    ] {
        assert!(
            first.contains(words),
            "{words:?} on the first page: {first}"
        );
    }
    let last = pages.last().unwrap();
    assert!(
        last.contains("Merci, je relis ce soir."),
        "the second mail: {last}"
    );
    assert!(
        last.contains(&format!("{} / {}", pages.len(), pages.len())),
        "its number: {last}"
    );
    // Every paragraph once, whole: no line left out at a cut.
    let all = pages.concat();
    for i in 1..=60 {
        let line = format!("Paragraphe {i} du plan");
        assert_eq!(all.matches(&line).count(), 1, "{line}");
    }
}

#[test]
fn a_paper_out_of_range_is_refused_and_the_reader_goes_on() {
    let mut session = Session::start();
    let events = session.ask(Request::Print(Box::new(Print {
        job: 41,
        paper: Paper {
            width: f32::NAN,
            ..Paper::A4
        },
        account: String::new(),
        subject: String::new(),
        count: String::new(),
        mails: Vec::new(),
    })));
    assert!(
        matches!(
            events.as_slice(),
            [Event::Error {
                doc: None,
                code: ErrorCode::BadRequest
            }]
        ),
        "{events:?}"
    );
    let pdf = print(
        &mut session,
        vec![mail("Claire Dumas", Body::Text("Bonjour".into()))],
    );
    assert!(pdf.starts_with(b"%PDF-"));
}
