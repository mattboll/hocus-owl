//! The reader as a process: its limits, a killed one restarted, nonsense
//! answered without dying; and, on purpose, its budget (section 6).

use std::time::{Duration, Instant};

use owl_reader::{ErrorCode, Event, Request, protocol};

use crate::common::{Session, fixture, html};

fn limit(pid: u32, name: &str) -> String {
    let limits = std::fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    limits
        .lines()
        .find(|l| l.starts_with(name))
        .unwrap_or_else(|| panic!("{name} in {limits}"))
        .to_owned()
}

#[test]
fn a_killed_reader_is_started_again() {
    let mut session = Session::start();
    let pid = session.reader.id().unwrap();
    assert!(
        limit(pid, "Max address space").contains("2147483648"),
        "{}",
        limit(pid, "Max address space")
    );
    // An empty environment.
    let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
    assert!(environ.is_empty(), "{}", String::from_utf8_lossy(&environ));
    session.load(html(1, &fixture("person-reply.html")));

    // Our own child, by its exact id.
    // SAFETY: kill on a process id this test started; no pointer.
    assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGKILL) }, 0);
    let reader = &mut session.reader;
    let gone = session
        .runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(10), reader.next()).await });
    assert!(matches!(gone, Ok(Err(_))), "{gone:?}");

    let mut session = Session::start();
    assert_ne!(session.reader.id(), Some(pid));
    let laid_out = session.load(html(1, &fixture("person-reply.html")));
    assert!(!session.paint_all(&laid_out).is_empty());
}

#[test]
fn nonsense_is_answered_and_the_reader_goes_on() {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let mut child = Command::new(owl_bench::ours(owl_reader::PROGRAM))
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (mut input, mut output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let mut next = || {
        let (kind, payload) = protocol::read_frame(&mut output).unwrap().unwrap();
        Event::decode(kind, &payload).unwrap()
    };
    assert!(matches!(next(), Event::Ready { .. }));
    // A frame of a kind that does not exist.
    input.write_all(&[2, 0, 0, 0, 9, 0]).unwrap();
    assert_eq!(
        next(),
        Event::Error {
            doc: None,
            code: ErrorCode::BadRequest
        }
    );
    // A mail it does not hold.
    let paint = Request::Paint {
        doc: 4,
        y: 0.0,
        height: 10.0,
    };
    input.write_all(&paint.encode().unwrap()).unwrap();
    assert_eq!(
        next(),
        Event::Error {
            doc: Some(4),
            code: ErrorCode::UnknownDoc
        }
    );
    // Then a mail, as ever.
    let load = Request::Load(html(1, &fixture("person-reply.html")));
    input.write_all(&load.encode().unwrap()).unwrap();
    assert!(matches!(next(), Event::LaidOut(_)));
    // Our own child, by its handle.
    child.kill().unwrap();
    child.wait().unwrap();
}

/// Spike 5's 300 KB newsletter: Cerberus's body nine times.
fn newsletter() -> String {
    let hybrid = fixture("cerberus/cerberus-hybrid.html");
    let (head, rest) = hybrid.split_once("<body").unwrap();
    let body = rest.split("</body>").next().unwrap();
    let inner = &body[body.find('>').unwrap() + 1..];
    let sections: String = (1..10)
        .map(|i| {
            inner.replace(
                "Praesent laoreet",
                &format!("Section {i}: praesent laoreet"),
            )
        })
        .collect();
    format!("{head}<body>{sections}</body></html>")
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Time to the first tile: a short mail under 30 ms, a 300 KB newsletter
/// under 100 ms (spike 5: 29 and 90, reader start included); each also in
/// a body of 840 px in the dark theme, where a text mail's colours are
/// rewritten (#173, #174). Run on purpose, on a release build:
/// `cargo build --release -p owl-reader && cargo nextest run --release -p
/// owl-reader process::budget --run-ignored only --no-capture`. What
/// guards it on every run, on any machine, is counted, not timed: the
/// layouts the passes add (`engine::tests`, #229).
#[test]
#[ignore = "a budget, run on purpose on a release build"]
fn budget() {
    use owl_reader::Theme;

    let newsletter = newsletter();
    assert!(newsletter.len() > 300_000, "{}", newsletter.len());
    let reply = fixture("person-reply.html");
    for (name, mail, width, theme, budget_ms) in [
        ("a person's reply", &reply, 656, Theme::Light, 30.0),
        (
            "a person's reply, wide, dark",
            &reply,
            840,
            Theme::Dark,
            30.0,
        ),
        ("a 300 KB newsletter", &newsletter, 656, Theme::Light, 100.0),
        (
            "a 300 KB newsletter, wide, dark",
            &newsletter,
            840,
            Theme::Dark,
            100.0,
        ),
    ] {
        let (mut warm, mut cold) = (Vec::new(), Vec::new());
        for run in 0..7 {
            let started = Instant::now();
            let mut session = Session::start();
            let ready = started.elapsed();
            let asked = Instant::now();
            let mut load = html(run, mail);
            (load.width, load.theme) = (width, theme);
            let laid_out = session.load(load);
            let tile = session.ask(Request::Paint {
                doc: run,
                y: 0.0,
                height: 512.0,
            });
            assert!(matches!(tile.first(), Some(Event::Tile(_))));
            let warm_ms = asked.elapsed().as_secs_f64() * 1e3;
            warm.push(warm_ms);
            cold.push(warm_ms + ready.as_secs_f64() * 1e3);
            assert!(laid_out.height > 0.0);
        }
        let (warm, cold) = (median(warm), median(cold));
        println!(
            "{name}: first tile {warm:.1} ms after its load, {cold:.1} ms with the reader's start"
        );
        assert!(warm < budget_ms, "{name}: {warm:.1} ms");
    }
}
