# Spike 8: IDLE over a day, and a first copy within a budget

Issue #8 · decision 0002 · 2026-11-21 · code: `spikes/gmail/` (`copy`,
`idle`, `fill`)

## Answer so far

- **The budgeted, resumable first copy holds.** Against a Dovecot of our
  own: 2,000 messages (64 MB), a budget scaled down to 15 MB a day, three
  crashes at chosen steps and five `kill -9` at random moments. Every
  day stayed under its budget, the copy ended with all 2,000 messages,
  each byte-identical to the server's, and **no message was fetched
  twice**.
- **A rule found on the way:** the day's byte count must come from the
  durable fetch log, not from a state saved now and then. The first
  version saved it every 50 messages: after a crash it restarted low and
  the day went over its budget (the copy then needed one day fewer than
  it should have). Fixed, then measured again (below).
- **IDLE over an evening (6 hours):** every mail noticed through IDLE,
  none missed; Gmail's IDLE notice took 1 to 46 s (median 19 s), so
  "new mail within a minute" holds, not "within seconds" (section
  "IDLE").

## The first copy

How it works (`copy`): read-only on the server (`EXAMINE`,
`BODY.PEEK[]`); messages newest first; each message written to
`tmp/UID`, fsynced, then a line in `fetch.log` (UID, size, day), then a
line in `done.log` (UID, SHA-256), then renamed to `objects/HASH`. On
start, a message in `tmp/` already in `done.log` is just renamed; one
not in it but of the size the server announced (`RFC822.SIZE`) is taken
as it is, without fetching it again; a shorter one is dropped and
fetched again. The day's bytes are summed from `fetch.log`. A change of
UIDVALIDITY stops the copy and says a new copy is needed; nothing is
deleted.

Run (`copy-test.sh`, a private Dovecot 2.4.5 on 127.0.0.1, unprivileged,
its own configuration and directories, stopped by its PID afterwards):

| Day | What happened | Bytes fetched that day | Messages left |
|---|---|---|---|
| d1 | stops at the budget; run again: stops at once | 14.97 MB | 1,536 |
| d2 | abort after the tmp write (#3), after the fetch log (#5), after the done log (#7); then to the budget | 14.90 MB | 1,079 |
| d3 | five `kill -9` at random moments; then to the budget | 14.95 MB | 611 |
| d4 | to the budget | 14.97 MB | 139 |
| d5 | complete | 4.40 MB | 0 |
| d6 | nothing to do | 0 | 0 |

Verification (a second, separate fetch of every message): server 2,000,
stored 2,000, missing 0, wrong bytes 0, **fetched twice 0**, fetches
1,999 + 2 taken from disk after a crash, nothing left in `tmp/`.

## IDLE

`idle` keeps one connection to the test account's INBOX in IDLE
(renewed every 25 minutes, a new connection with a fresh GOA token every
50), and sends a mail to the account itself every 20 minutes through
SMTP; the delay is the time from the send to IDLE's notice. Suspends
(the wall clock jumping ahead of the monotonic one), errors and
reconnections are logged. One JSON line per event, no address, no token.

The unit (started 2026-11-21 17:55, runs until stopped):

```sh
systemctl --user status owl-idle      # is it running
systemctl --user stop owl-idle        # stop it
# its log: ~/github/hocus-owl-target/spike-data/gmail/idle.jsonl
```

Results (2026-11-21, 17:55 to 23:59: 6.1 hours, not the day hoped for:
the laptop was shut down at midnight and the unit was not started
again):

- **19 mails sent, 19 noticed**, 18 by IDLE, one by the reconnection
  that followed a fresh token; none missed.
- **Delay from the send to IDLE's notice: 1.0 s to 46.5 s, median
  19 s.** Short at first (1.0 s, 4.3 s), then mostly 10 to 30 s through
  the evening: the latency is Gmail's (its IDLE notifies late), not the
  connection's, which stayed open. The keeping-up spec's "a new mail
  within a minute" holds; a client cannot promise seconds on Gmail.
- **Two suspends** (58 s and 64 s): the connection carried on after
  the first; after the second the unit reconnected with a fresh token
  and caught the mail sent meanwhile.
- **Six reconnections, each hourly, for a fresh GNOME token** (the
  50-minute renewal): each took under a second, no error, no mail lost.
- No network change happened during the run; those are covered by the
  bench's tests (copy.md section 7, `owl-sync`'s `runner::`) and by
  daily use since Sprint 3.

## Notes

- Gmail accepts APPEND at about one message a second on one connection
  (round trips); `LITERAL-` (non-synchronising literals up to 4 KB) would
  let a client pipeline small messages. Sending to itself is not a way to
  fill an account: Gmail limits sending to a few hundred mails a day.
