# Spike 12: signing in

Issue #12 · decision 0006 · 2026-11-21 · code: `spikes/gmail/`
(`src/lib.rs` `goa`, `keyring`, `gmail token-refresh`)

## Answer so far

- **GNOME Online Accounts works end to end.** The test account added in
  GOA; the client finds its object, checks Mail is on, asks
  `GetAccessToken` on `OAuth2Based`, and logs in with SASL XOAUTH2 to
  `imap.gmail.com:993` and `smtp.gmail.com:465` (IMAP read, APPEND,
  CREATE, and SMTP sending all accepted). We register nothing with
  Google; the token never leaves memory.
- **Two things learnt about GOA:**
  - The identity GOA stores is the address as the user typed it at
    Google's sign-in, dots included. Gmail ignores dots in gmail.com
    addresses, so the client must compare identities with the dots of
    the local part removed (and lower-cased), or it will not find the
    account the user expects.
  - GNOME's Settings (`gnome-control-center`) refuse to start outside
    GNOME; the maintainer started them with `XDG_CURRENT_DESKTOP=GNOME`
    under Hocuspanda. A window button "add it to GNOME's accounts" must
    start them that way, or explain.
- **The token's refresh:** the first token, already cached by GOA, had
  52 minutes left (`expires_in` 3,124 s); a second one, asked an hour
  later, was a new token (49 minutes left) and logged in at once: GOA
  renews it by itself, the client only asks again (section "Token
  refresh").
- **oo7 and the Secret Service:** store, read back, replace and delete
  an item: all correct, 10 ms in all, on a private D-Bus session with its
  own gnome-keyring (never the maintainer's keyring). Replacing an item
  with the same attributes keeps one item.
- **App password:** not tried (it needs the maintainer to create one on
  the test account); decision 0006 keeps it as the fallback.
- **Our own OAuth client (loopback, PKCE):** deferred to a task shared
  with Hocuspanda, later.

## Token refresh

```
round 0: expires_in 3124 s, login ok
round 1 (an hour later): expires_in 2963 s, a new token (another fingerprint), login ok
```

Run as `systemd-run --user --unit=owl-token …` (`gmail token-refresh
3700`); its output: `~/github/hocus-owl-target/spike-data/gmail/token-refresh.jsonl`
(a token's fingerprint is its SHA-256's first 8 hex digits, never the
token).

## How the keyring test runs

```sh
K=…/spike-data/keyring
env -i PATH=/usr/bin:/bin HOME=$K/home XDG_RUNTIME_DIR=$K/run \
  dbus-run-session -- bash -c '
    export OWL_PRIVATE_BUS="$DBUS_SESSION_BUS_ADDRESS"
    echo -n pass | gnome-keyring-daemon --unlock --components=secrets --daemonize
    …/release/keyring'
# {"read_back":true,"replaced":true,"items_after_replace":1,"left_after_delete":0,"ms":10}
```

The program refuses to run unless its bus is the private one it was
told about.
