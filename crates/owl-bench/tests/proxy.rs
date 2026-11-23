//! Each of the proxy's faults, shown against the bench's Dovecot by a raw
//! IMAP exchange: as it is, and under the Gmail layer, which leaves the
//! faults as they were.

use std::time::{Duration, Instant};

use owl_bench::{Direction, Dovecot, Event, Gmail, Locale, Proxy, Sandbox};

use crate::raw::Raw;

#[derive(Debug, Clone, Copy)]
enum Layer {
    None,
    Gmail,
}

impl Layer {
    fn dovecot(self, sandbox: &Sandbox) -> Dovecot<'_> {
        match self {
            Layer::None => sandbox.dovecot(),
            Layer::Gmail => sandbox.gmail_dovecot(),
        }
    }

    fn proxy(self, dovecot: &Dovecot<'_>) -> Proxy {
        match self {
            Layer::None => Proxy::start(dovecot.addr()),
            Layer::Gmail => Proxy::gmail(dovecot.addr(), Gmail::new(Locale::English)),
        }
    }
}

/// A test as it is, and its twin under the Gmail layer.
macro_rules! both {
    ($($test:ident, $under_gmail:ident;)*) => {
        $(
            #[test]
            fn $test() {
                cases::$test(Layer::None)
            }

            #[test]
            fn $under_gmail() {
                cases::$test(Layer::Gmail)
            }
        )*
    };
}

both! {
    a_cut_ends_the_connection_now, a_cut_ends_the_connection_now_under_gmail;
    a_move_done_on_the_server_whose_ok_never_arrives, a_move_done_on_the_server_whose_ok_never_arrives_under_gmail;
    a_dropped_command_never_reaches_the_server, a_dropped_command_never_reaches_the_server_under_gmail;
    each_way_is_delayed, each_way_is_delayed_under_gmail;
    a_frozen_connection_stays_open_and_silent, a_frozen_connection_stays_open_and_silent_under_gmail;
    new_connections_refused_or_limited, new_connections_refused_or_limited_under_gmail;
    a_connection_is_cut_after_its_byte_budget, a_connection_is_cut_after_its_byte_budget_under_gmail;
    the_phone_acts_while_a_command_waits_on_cue, the_phone_acts_while_a_command_waits_on_cue_under_gmail;
}

mod cases {
    use super::*;

    fn closed(conn: u64) -> impl Fn(&[Event]) -> bool {
        move |record| record.contains(&Event::Closed { conn })
    }

    pub(super) fn a_cut_ends_the_connection_now(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        let proxy = layer.proxy(&dovecot);
        let mut raw = Raw::login(proxy.addr());
        proxy.cut();
        assert_eq!(raw.until_end(), Vec::<String>::new());
        let record = proxy.wait_for(closed(1));
        assert_eq!(
            record,
            [
                Event::Accepted { conn: 1 },
                Event::Cut { conn: 1 },
                Event::Closed { conn: 1 }
            ]
        );
    }

    /// SYNC-14: the server moved the message; the client never heard its OK.
    pub(super) fn a_move_done_on_the_server_whose_ok_never_arrives(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        dovecot.seed_fixture("INBOX", "three");
        let proxy = layer.proxy(&dovecot);
        let mut raw = Raw::login(proxy.addr());
        raw.command("s1", "SELECT INBOX");

        proxy.cut_after_answer("UID MOVE");
        raw.send("m1 UID MOVE 1 Archive");
        let heard = raw.until_end();
        assert!(
            !heard.iter().any(|l| l.starts_with("m1 ")),
            "the client heard the answer: {heard:?}"
        );

        // Done on the server all the same.
        assert_eq!(dovecot.uids("INBOX"), [2, 3]);
        assert_eq!(dovecot.uids("Archive"), [1]);
        let record = proxy.wait_for(closed(1));
        let Some(Event::CutAfterAnswer {
            conn: 1,
            tag,
            command,
            answer,
        }) = record.get(1)
        else {
            panic!("{record:#?}");
        };
        assert_eq!((tag.as_str(), command.as_str()), ("m1", "UID MOVE"));
        assert!(answer.starts_with("m1 OK"), "{answer}");

        // Back again, the client finds it moved.
        let mut raw = Raw::login(proxy.addr());
        let select = raw.command("s2", "SELECT Archive");
        assert!(select.contains(&"* 1 EXISTS".to_owned()), "{select:?}");
    }

    pub(super) fn a_dropped_command_never_reaches_the_server(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        dovecot.seed_fixture("INBOX", "three");
        let proxy = layer.proxy(&dovecot);
        let mut raw = Raw::login(proxy.addr());
        raw.command("s1", "SELECT INBOX");

        proxy.drop_command("UID MOVE");
        raw.send("m1 UID MOVE 1 Archive");
        let heard = raw.until_end();
        assert!(!heard.iter().any(|l| l.starts_with("m1 ")), "{heard:?}");

        assert_eq!(dovecot.uids("INBOX"), [1, 2, 3]);
        assert_eq!(dovecot.uids("Archive"), Vec::<u32>::new());
        let record = proxy.wait_for(closed(1));
        assert_eq!(
            record[1],
            Event::Dropped {
                conn: 1,
                tag: "m1".into(),
                command: "UID MOVE".into()
            }
        );
    }

    pub(super) fn each_way_is_delayed(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        let proxy = layer.proxy(&dovecot);
        let mut raw = Raw::login(proxy.addr());
        let delay = Duration::from_millis(300);

        proxy.delay(Direction::ToServer, delay);
        let start = Instant::now();
        raw.command("n1", "NOOP");
        assert!(start.elapsed() >= delay, "{:?}", start.elapsed());

        proxy.delay(Direction::ToServer, Duration::ZERO);
        proxy.delay(Direction::ToClient, delay);
        let start = Instant::now();
        raw.command("n2", "NOOP");
        assert!(start.elapsed() >= delay, "{:?}", start.elapsed());
    }

    /// SYNC-60: open, and silent both ways.
    pub(super) fn a_frozen_connection_stays_open_and_silent(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        let proxy = layer.proxy(&dovecot);
        let mut raw = Raw::login(proxy.addr());

        proxy.freeze();
        raw.send("f1 NOOP");
        assert!(raw.silent_for(Duration::from_millis(500)));
        proxy.thaw();
        assert!(raw.line().starts_with("f1 OK"));
        assert_eq!(
            proxy.record(),
            [
                Event::Accepted { conn: 1 },
                Event::Frozen { conn: 1 },
                Event::Thawed { conn: 1 }
            ]
        );
    }

    /// SYNC-51: no new connection, then no more than one.
    pub(super) fn new_connections_refused_or_limited(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        let proxy = layer.proxy(&dovecot);

        proxy.refuse(true);
        let mut refused = Raw::connect(proxy.addr());
        assert_eq!(refused.until_end(), Vec::<String>::new(), "no greeting");

        proxy.refuse(false);
        proxy.limit(Some(1));
        let mut first = Raw::login(proxy.addr());
        let mut over = Raw::connect(proxy.addr());
        assert_eq!(over.until_end(), Vec::<String>::new(), "no greeting");
        first.command("o1", "LOGOUT");
        first.until_end();
        proxy.wait_for(closed(2));
        let mut again = Raw::login(proxy.addr());
        again.command("o2", "NOOP");

        let record = proxy.record();
        assert_eq!(
            record[..5],
            [
                Event::Refused { conn: 1 },
                Event::Accepted { conn: 2 },
                Event::OverLimit { conn: 3, limit: 1 },
                Event::Closed { conn: 2 },
                Event::Accepted { conn: 4 },
            ]
        );
    }

    /// SYNC-50: a message cut short.
    pub(super) fn a_connection_is_cut_after_its_byte_budget(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        dovecot.seed_fixture("INBOX", "three");
        let proxy = layer.proxy(&dovecot);
        let mut raw = Raw::login(proxy.addr());
        raw.command("s1", "SELECT INBOX");

        proxy.cut_after_bytes(Some(100));
        raw.send("b1 UID FETCH 2 BODY[]");
        let bytes = raw.bytes_until_end();
        assert_eq!(bytes.len(), 100, "{}", String::from_utf8_lossy(&bytes));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("* 2 FETCH"), "{text}");
        assert!(!text.contains("b1 OK"), "{text}");
        let record = proxy.wait_for(closed(1));
        assert_eq!(
            record[1],
            Event::BudgetSpent {
                conn: 1,
                bytes: 100
            }
        );
    }

    /// S29's tool: the next `UID MOVE` waits before the server while "the
    /// phone" acts, then goes on; once only.
    pub(super) fn the_phone_acts_while_a_command_waits_on_cue(layer: Layer) {
        let sandbox = Sandbox::new();
        let dovecot = layer.dovecot(&sandbox);
        dovecot.seed_fixture("INBOX", "three");
        let proxy = layer.proxy(&dovecot);
        let mut raw = Raw::login(proxy.addr());
        raw.command("s1", "SELECT INBOX");

        proxy.hold("UID MOVE", "");
        raw.send("m1 UID MOVE 1 Archive");
        let held = proxy.held();
        assert_eq!((held.tag.as_str(), held.verb.as_str()), ("m1", "UID MOVE"));
        assert!(raw.silent_for(Duration::from_millis(300)));
        assert_eq!(dovecot.uids("INBOX"), [1, 2, 3], "not on the server yet");
        dovecot.phone().flag("INBOX", 1, "\\Flagged");
        proxy.release();
        let answer = raw.command("n1", "NOOP");
        assert!(answer.iter().any(|l| l.starts_with("m1 OK")), "{answer:?}");
        assert_eq!(dovecot.flags("Archive", 1).unwrap(), ["\\Flagged"]);

        let answer = raw.command("m2", "UID MOVE 2 Archive");
        assert!(answer.last().unwrap().starts_with("m2 OK"), "{answer:?}");
        assert_eq!(
            proxy.record(),
            [
                Event::Accepted { conn: 1 },
                Event::Held {
                    conn: 1,
                    tag: "m1".into(),
                    command: "UID MOVE".into()
                },
                Event::Released { conn: 1 },
            ]
        );
    }
}
