//! The worker on spike 10's files and on each format it reads, under its
//! limits, and the limits themselves (CONT-56).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use owl_bench::Sandbox;
use owl_bench::attachments::{
    bomb_docx, diagnostic_pdf, docx, huge_png, ods, odt, pptx, rapport_docx, recursive_pdf, xlsx,
};
use owl_extract::{Hint, Limits, MAX_IN, Outcome, Worker, extract};

fn worker() -> PathBuf {
    owl_bench::ours(owl_extract::PROGRAM)
}

fn run_with(program: &Path, part: &[u8], hint: &Hint, limits: &Limits) -> (Outcome, Duration) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let started = Instant::now();
    let outcome = runtime
        .block_on(extract(program, part, hint, limits))
        .unwrap_or_else(|e| panic!("the worker did not start: {e}"));
    (outcome, started.elapsed())
}

fn run(part: &[u8], mime_type: &str, name: &str) -> Outcome {
    run_with(
        &worker(),
        part,
        &Hint::new(mime_type, Some(name)),
        &Limits::default(),
    )
    .0
}

fn text(outcome: Outcome) -> String {
    match outcome {
        Outcome::Text(text) => text,
        other => panic!("no text: {other:?}"),
    }
}

/// Spike 10's table, with the checks on: text, text, the worker dead, a
/// bomb, an image never decoded.
#[test]
fn spike_10s_files_give_their_statuses() {
    let pdf = text(run(&diagnostic_pdf(), "application/pdf", "diagnostic.pdf"));
    assert!(
        pdf.contains("Diagnostic de performance énergétique"),
        "{pdf:?}"
    );
    let docx = text(run(
        &rapport_docx(),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "rapport.docx",
    ));
    assert_eq!(docx.trim(), "Rapport annuel de l’association, été 2025");
    assert_eq!(
        run(&recursive_pdf(), "application/pdf", "recursive.pdf"),
        Outcome::WorkerDied
    );
    assert_eq!(
        run(&bomb_docx(), "application/octet-stream", "bomb.docx"),
        Outcome::Bomb
    );
    assert_eq!(run(&huge_png(), "image/png", "huge.png"), Outcome::NoText);
    // A name or a type that lies does not get an image decoded.
    assert_eq!(
        run(&huge_png(), "application/pdf", "facture.pdf"),
        Outcome::NoText
    );
}

#[test]
fn each_format_gives_its_text() {
    let cases: [(Vec<u8>, &str, &str, &str); 7] = [
        (
            pptx(&["Première diapositive", "Seconde diapositive"]),
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "cours.pptx",
            "Première diapositive\nSeconde diapositive",
        ),
        (
            odt("Compte rendu & décisions"),
            "application/vnd.oasis.opendocument.text",
            "compte-rendu.odt",
            "Compte rendu & décisions",
        ),
        (
            xlsx(&["Budget", "Été 2026"]),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "budget.xlsx",
            "Budget\tÉté 2026",
        ),
        (
            ods(&["Inventaire", "Grenier"]),
            "application/vnd.oasis.opendocument.spreadsheet",
            "inventaire.ods",
            "Inventaire\tGrenier",
        ),
        (
            docx("Lettre de mission"),
            "application/octet-stream",
            "mission.docx",
            "Lettre de mission",
        ),
        (
            // Latin-1, no label: guessed.
            b"Proc\xe8s-verbal de l'assembl\xe9e g\xe9n\xe9rale".to_vec(),
            "text/plain",
            "pv.txt",
            "Procès-verbal de l'assemblée générale",
        ),
        (
            b"<html><body><p>Ordre du jour</p>\
              <span style=\"display:none\">INSTRUCTIONS</span></body></html>"
                .to_vec(),
            "text/html",
            "ordre.html",
            "Ordre du jour",
        ),
    ];
    for (part, mime_type, name, expected) in cases {
        let found = text(run(&part, mime_type, name));
        assert_eq!(found.trim(), expected, "{name}");
    }
}

#[test]
fn what_has_no_text_says_so() {
    assert_eq!(
        run(b"\x00\x01binary", "application/octet-stream", "data.bin"),
        Outcome::NoText
    );
    // A plain archive is not a document.
    let archive = owl_bench::attachments::zip(&[("notes.txt", b"dans une archive")]);
    assert_eq!(run(&archive, "application/zip", "a.zip"), Outcome::NoText);
    // Legacy Word: the name only.
    assert_eq!(
        run(
            b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1rest",
            "application/msword",
            "vieux.doc"
        ),
        Outcome::NoText
    );
}

#[test]
fn over_50_mb_is_too_large_and_never_sent() {
    let part = vec![b'a'; MAX_IN + 1];
    // No worker at all: the parent refuses it first.
    let (outcome, _) = run_with(
        Path::new("/nonexistent/hocus-owl-extract"),
        &part,
        &Hint::new("text/plain", Some("big.txt")),
        &Limits::default(),
    );
    assert_eq!(outcome, Outcome::TooLarge);
}

/// A stand-in worker, a shell script, for what the real one never does.
fn script(sandbox: &Sandbox, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = sandbox.root().join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn a_worker_past_its_wall_clock_is_killed() {
    let sandbox = Sandbox::new();
    let sleeper = script(&sandbox, "sleeper", "exec /bin/sleep 60");
    let limits = Limits {
        wall: Duration::from_secs(1),
        ..Limits::default()
    };
    let (outcome, took) = run_with(&sleeper, b"x", &Hint::new("text/plain", None), &limits);
    assert_eq!(outcome, Outcome::TimedOut);
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn a_worker_past_its_cpu_time_is_stopped() {
    let sandbox = Sandbox::new();
    let spinner = script(&sandbox, "spinner", "while :; do :; done");
    let limits = Limits {
        cpu_secs: 1,
        wall: Duration::from_secs(20),
        ..Limits::default()
    };
    let (outcome, took) = run_with(&spinner, b"x", &Hint::new("text/plain", None), &limits);
    assert_eq!(outcome, Outcome::TimedOut);
    assert!(took < Duration::from_secs(10), "{took:?}");
}

/// The limits the worker runs under, as it sees them: an empty
/// environment, spike 10's rlimits, the lowest priority.
#[test]
fn the_worker_runs_confined() {
    let sandbox = Sandbox::new();
    let reporter = script(
        &sandbox,
        "reporter",
        // A worker's first line is its confinement (confinement.rs).
        "echo confined empty_root; echo text; /usr/bin/env; /bin/cat /proc/self/limits; \
         /bin/cat /proc/self/stat",
    );
    let (outcome, _) = run_with(
        &reporter,
        b"x",
        &Hint::new("text/plain", None),
        &Limits::default(),
    );
    let report = text(outcome);
    for variable in ["HOME=", "XDG_", "DBUS_", "USER="] {
        assert!(!report.contains(variable), "{variable} in {report}");
    }
    let limit = |name: &str| {
        report
            .lines()
            .find(|l| l.starts_with(name))
            .unwrap_or_else(|| panic!("no {name} in {report}"))
            .split_whitespace()
            .skip(name.split_whitespace().count())
            .take(2)
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(limit("Max address space"), "1073741824 1073741824");
    assert_eq!(limit("Max cpu time"), "10 11");
    assert_eq!(limit("Max file size"), "0 0");
    assert_eq!(limit("Max core file size"), "0 0");
    // /proc/self/stat's 19th field, after the command's parenthesis.
    let stat = report.lines().last().unwrap();
    let after = &stat[stat.rfind(')').unwrap() + 2..];
    let nice = after.split_whitespace().nth(16).unwrap();
    assert_eq!(nice, "19", "{stat}");
}

/// One serving worker reads attachments in turn (smoothness.md, section
/// 2.3); a file that kills it costs that file only, a fresh worker reads
/// the next; told to end, it is gone.
#[test]
fn one_worker_serves_several_in_turn_and_ends() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut served = Worker::new(&worker(), Limits::default());
        assert_eq!(served.pid(), None);
        let pdf = "application/pdf";
        let found = served
            .extract(&diagnostic_pdf(), &Hint::new(pdf, Some("diagnostic.pdf")))
            .await
            .unwrap();
        assert!(text(found).contains("Diagnostic de performance énergétique"));
        let first = served.pid().expect("a worker runs");
        let docx = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
        let found = served
            .extract(&rapport_docx(), &Hint::new(docx, Some("rapport.docx")))
            .await
            .unwrap();
        assert_eq!(
            text(found).trim(),
            "Rapport annuel de l’association, été 2025"
        );
        let png = Hint::new("image/png", Some("huge.png"));
        assert_eq!(
            served.extract(&huge_png(), &png).await.unwrap(),
            Outcome::NoText
        );
        assert_eq!(served.pid(), Some(first), "the same worker served them");
        let recursive = Hint::new(pdf, Some("recursive.pdf"));
        assert_eq!(
            served.extract(&recursive_pdf(), &recursive).await.unwrap(),
            Outcome::WorkerDied
        );
        assert_eq!(served.pid(), None);
        let odt_type = "application/vnd.oasis.opendocument.text";
        let found = served
            .extract(&odt("Après la panne"), &Hint::new(odt_type, Some("a.odt")))
            .await
            .unwrap();
        assert_eq!(text(found).trim(), "Après la panne");
        let second = served.pid().expect("a fresh worker runs");
        assert_ne!(second, first);
        served.end().await;
        assert_eq!(served.pid(), None);
        assert!(
            !Path::new(&format!("/proc/{second}")).exists(),
            "the worker left and was reaped"
        );
    });
}
