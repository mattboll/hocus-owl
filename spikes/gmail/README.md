# Spikes 6, 7, 8, 12: Gmail through IMAP, drafts, IDLE, signing in

Throwaway code. A minimal IMAP client of our own (so the transcripts show
what Gmail says), GNOME Online Accounts' token for the test account, and
the tools the reports use:

- `probe`: IMAP commands, the transcript redacted.
- `copy`, `copy-test.sh`: spike 8's budgeted, resumable first copy.
- `fill`: generated mail through APPEND.
- `gmail`: `caps`, `setup`, `snap`, `diff`, `draft-replace`,
  `labels-timing`, `token-refresh`.
- `idle`: spike 8's day of IDLE.
- `keyring`: spike 12's oo7 test, on a private bus only.

The test account's address comes from `OWL_TEST_ACCOUNT` and is never
written here; every transcript goes through `redact`.
