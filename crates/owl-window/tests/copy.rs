//! The window while a copy runs (smoothness.md, section 1): what each
//! kind of `changed` makes it read. Counted by the answers the reads give,
//! never by time: bodies alone read no count, no list and no outbox; a new
//! row reads them all; a row on screen still waiting for its body reads
//! the list again when bodies come.

use owl_link::{Event, Kinds};
use owl_window::link::LinkEvent;
use owl_window::theme::Scheme;
use owl_window::{Message, Window, list, sending, sidebar};
use owl_words::Lang;

use crate::common::{Bench, drive, id, travail_window};

const TRAVAIL: &str = "alex.martin@ondine.example";

/// The reads one `changed` of `kinds` started, run to their end.
#[derive(Debug, Default, PartialEq, Eq)]
struct Reads {
    places: u32,
    list: u32,
    outbox: u32,
}

async fn changed(window: &mut Window, kinds: Kinds) -> Reads {
    let task = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Changed {
        account: id("travail"),
        seq: 1,
        kinds,
    }))));
    let mut reads = Reads::default();
    drive(task, |message| {
        match &message {
            Message::Sidebar(sidebar::Message::Counted(..)) => reads.places += 1,
            Message::List(list::Message::Loaded { .. }) => reads.list += 1,
            Message::Sending(sending::Msg::Read { .. }) => reads.outbox += 1,
            _ => {}
        }
        window.update(message)
    })
    .await;
    reads
}

const CONTENT: Kinds = Kinds {
    rows: false,
    flags: false,
    content: true,
};

#[tokio::test]
async fn bodies_alone_read_nothing_a_new_row_reads_all() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let mut window = travail_window(&bench, Lang::French, Scheme::Light).await;

    assert_eq!(changed(&mut window, CONTENT).await, Reads::default());
    let rows = Kinds {
        rows: true,
        ..Kinds::default()
    };
    let all = Reads {
        places: 1,
        list: 1,
        outbox: 1,
    };
    assert_eq!(changed(&mut window, rows).await, all);
    let flags = Kinds {
        flags: true,
        ..Kinds::default()
    };
    assert_eq!(changed(&mut window, flags).await, all);
    // A background process that does not say: anything moved.
    assert_eq!(changed(&mut window, Kinds::all()).await, all);
}

#[tokio::test]
async fn bodies_read_the_list_while_a_row_on_screen_waits_for_one() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    bench.seed_reader("travail", TRAVAIL, &["inbox-25-benali.eml"]);
    let mut window = travail_window(&bench, Lang::French, Scheme::Light).await;
    assert!(
        window.list().waits_for_bodies(),
        "the mail on screen by its headers"
    );

    let read = changed(&mut window, CONTENT).await;
    assert_eq!(
        read,
        Reads {
            list: 1,
            ..Reads::default()
        }
    );
}

// The budget, on purpose (smoothness.md, sections 1.1 and 1.4): a copy of
// `OWL_COPY_MESSAGES` (8,000) invented mails on the bench, once with no
// window, once with the real window on a private Xvfb display, its CPU
// read from /proc every 2 s. Release builds:
//
//   cargo build --release --workspace --bins
//   cargo nextest run --release -p owl-window copy::the_window_during_a_copy \
//       --run-ignored only --no-capture

const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const ADDRESS: &str = "_adalovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";

/// Invented mail `n`, 2 to 42 KB, in conversations of four; one in ten
/// with a text attachment.
fn corpus_mail(n: u32) -> Vec<u8> {
    let first = n - n % 4;
    let refs = if n == first {
        String::new()
    } else {
        format!("In-Reply-To: <c{first}@example.com>\r\nReferences: <c{first}@example.com>\r\n")
    };
    let subject = if n == first { "" } else { "Re: " };
    let size = 2_000 + (n as usize * 7_919) % 40_000;
    let mut body = String::new();
    let mut line = 0;
    while body.len() < size {
        line += 1;
        body.push_str(&format!(
            "Line {line} of mail {n}: the shop's quarterly figures.\r\n"
        ));
    }
    let head = format!(
        "From: Person {p} <person{p}@example.com>\r\nTo: Ada <ada@example.com>\r\n\
         Subject: {subject}Conversation {first}\r\nMessage-ID: <c{n}@example.com>\r\n{refs}\
         MIME-Version: 1.0\r\n",
        p = n % 37
    );
    let raw = if n.is_multiple_of(10) {
        format!(
            "{head}Content-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\n{body}--b\r\n\
             Content-Type: text/plain; name=\"notes.txt\"\r\n\
             Content-Disposition: attachment; filename=\"notes.txt\"\r\n\r\n\
             Notes for mail {n}.\r\n--b--\r\n"
        )
    } else {
        format!("{head}Content-Type: text/plain; charset=utf-8\r\n\r\n{body}")
    };
    raw.into_bytes()
}

/// A process's CPU time so far, in clock ticks (a hundredth of a second).
fn ticks(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // After the command's closing parenthesis, utime and stime are the
    // 12th and 13th fields.
    let rest = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let field = |i: usize| {
        fields
            .get(i)
            .and_then(|f| f.parse::<u64>().ok())
            .unwrap_or(0)
    };
    field(11) + field(12)
}

/// The copy of `n` mails: how long it took, and the window's average CPU
/// (in % of one core) when one is open.
async fn copy(n: u32, window: bool) -> (std::time::Duration, Option<f64>) {
    use owl_bench::{FakeGoa, Gmail, GoaAccount, Helper, Locale, Proxy};
    use owl_config::{Presence, SignInMethod};
    use owl_link::{Client, Hello, Phase, Speaker, SyncState};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    // An hour apart: the last 30 days' first, then the rest.
    let mails: Vec<(Vec<u8>, i64)> = (1..=n)
        .map(|i| (corpus_mail(i), now - i64::from(i) * 3_600))
        .collect();
    let refs: Vec<(&[u8], i64)> = mails.iter().map(|(m, d)| (m.as_slice(), *d)).collect();
    dovecot.append("INBOX", &refs);
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let _daemon = bench.start_daemon_on(&bus, &proxy).await;
    let client = Client::connect(&bench.paths.socket(), Hello::new(Speaker::Cli))
        .await
        .unwrap();
    client
        .add_account(
            "Travail",
            ADDRESS,
            SignInMethod::Goa,
            Presence::Notify,
            None,
        )
        .await
        .unwrap();
    let sync = async || {
        client.status().await.unwrap().accounts[0]
            .sync
            .clone()
            .unwrap()
    };
    while sync().await.state != SyncState::WaitingToStart {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let display = format!(":{}", 90 + std::process::id() % 100);
    let shown = window.then(|| {
        let mut x = std::process::Command::new("Xvfb");
        x.args([
            display.as_str(),
            "-screen",
            "0",
            "1280x800x24",
            "-nolisten",
            "tcp",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        let x = Helper::spawn("Xvfb", x);
        std::thread::sleep(Duration::from_secs(1));
        let mut w = bench.sandbox.ours("hocus-owl-window");
        w.env("DISPLAY", &display)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        (x, Helper::spawn("hocus-owl-window", w))
    });
    // The window opened on the inbox, at rest.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let started = Instant::now();
    let from = shown.as_ref().map_or(0, |(_, w)| ticks(w.pid()));
    client.start_copy(id("travail")).await.unwrap();
    // Each phase's ticks and seconds, as the samples saw it.
    let mut phases: Vec<(Phase, u64, f64)> = Vec::new();
    let (mut last_ticks, mut last_at) = (from, Instant::now());
    loop {
        let s = sync().await;
        if s.state == SyncState::UpToDate && s.copy.phase == Phase::Done {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(900), "{s:?}");
        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Some((_, w)) = &shown {
            let (now_ticks, now_at) = (ticks(w.pid()), Instant::now());
            let (spent, secs) = (
                now_ticks - last_ticks,
                now_at.duration_since(last_at).as_secs_f64(),
            );
            (last_ticks, last_at) = (now_ticks, now_at);
            match phases.iter_mut().find(|(p, _, _)| *p == s.copy.phase) {
                Some((_, t, d)) => (*t, *d) = (*t + spent, *d + secs),
                None => phases.push((s.copy.phase, spent, secs)),
            }
            println!(
                "{:>5.1} s, {:?}: the window at {:.1} % of a core these 2 s, {:.1} % so far",
                started.elapsed().as_secs_f64(),
                s.copy.phase,
                spent as f64 / secs,
                (now_ticks - from) as f64 / started.elapsed().as_secs_f64(),
            );
        }
    }
    for (phase, t, d) in &phases {
        println!(
            "{phase:?}: {d:.0} s, the window at {:.1} % of a core",
            *t as f64 / d
        );
    }
    let took = started.elapsed();
    let cpu = shown
        .as_ref()
        .map(|(_, w)| (ticks(w.pid()) - from) as f64 / took.as_secs_f64());
    (took, cpu)
}

#[tokio::test]
#[ignore = "the copy's budget, run on purpose: see the comment above"]
async fn the_window_during_a_copy() {
    let n = std::env::var("OWL_COPY_MESSAGES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(8_000);
    let (closed, _) = copy(n, false).await;
    let (open, cpu) = copy(n, true).await;
    let cpu = cpu.unwrap_or_default();
    println!(
        "{n} mails: {closed:?} with no window, {open:?} with it ({:+.0} %); \
         the window at {cpu:.1} % of a core",
        (open.as_secs_f64() / closed.as_secs_f64() - 1.0) * 100.0
    );
    assert!(cpu < 5.0, "the window used {cpu:.1} % of a core");
}
