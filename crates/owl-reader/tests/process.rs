//! The reader as a process: its limits, a killed one restarted, nonsense
//! answered without dying. Its speed is followed by hand when the reader
//! changes; what the tests guard of it is counted, not timed: the layouts
//! its passes add (`engine::tests`, #229).

use std::time::Duration;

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
