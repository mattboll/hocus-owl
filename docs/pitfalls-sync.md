# Pitfalls of syncing mail with servers

A catalogue of the ways mature mail clients have lost, hidden, duplicated or
wrongly sent mail while syncing with IMAP, SMTP and Gmail servers. Each
pitfall becomes a rule for our client and a test for our bench.

Status: research for the specs, November 2026. Nothing here is decided until
the maintainer approves it.

## How to read this

Each pitfall has the same parts:

- **What happens**: the mechanism, and when it shows up.
- **Evidence**: the source file and line, bug or document that shows it, as
  opened during this research. **[V]** means verified at a primary source
  (code, a bug report, an RFC, a provider's documentation). **[I]** means
  inferred: plausible, not verified, and to be checked.
- **Consequence**: what the user sees.
- **Mature clients**: what they do about it, described in our own words.
  Thunderbird is MPL, Geary LGPL, isync GPL and lieer GPL: we read them to
  learn and never copy or translate their code. aerc, go-imap, Pimalaya and
  imap-next are MIT or Apache, and Thunderbird for Android (K-9) is Apache 2.0.
- **Rule**: what our client does.
- **Test**: the fixture and what it asserts. "fake" means our scriptable fake
  server (see the end of this document). "dovecot" means a local Dovecot,
  which has CONDSTORE and QRESYNC.

The pitfalls are grouped by theme. The themes that lose, duplicate or
wrongly send mail come first.

### Sources and the versions read

Shallow clones, read at these commits; line links point at them:

| Project | Licence | Commit |
|---|---|---|
| Thunderbird, [mozilla/releases-comm-central](https://github.com/mozilla/releases-comm-central) `mailnews/` | MPL-2.0 | `8a2369ae` |
| Thunderbird for Android / K-9, [thunderbird/thunderbird-android](https://github.com/thunderbird/thunderbird-android) | Apache-2.0 | `2d881297` |
| Geary, [GNOME/geary](https://gitlab.gnome.org/GNOME/geary) `src/engine` | LGPL-2.1 | `86732800` |
| aerc, [rjarry/aerc](https://github.com/rjarry/aerc) (mirror of sr.ht) | MIT | `9313f0f0` |
| go-imap v2, [emersion/go-imap](https://github.com/emersion/go-imap) | MIT | `99eeae5b` |
| isync / mbsync, [sourceforge isync](https://sourceforge.net/p/isync/isync/) | GPL-2.0 | `42cfa1ad` |
| lieer, [gauteh/lieer](https://github.com/gauteh/lieer) | GPL-3.0 | `bea135a7` |
| Pimalaya core, [pimalaya/core](https://github.com/pimalaya/core) | MIT | `b3a9640a` |
| imap-next, [duesee/imap-next](https://github.com/duesee/imap-next) | MIT / Apache-2.0 | `e78f7def` |

The bug reports were opened on bugzilla.mozilla.org (its REST API),
gitlab.gnome.org and GitHub. Two trackers were out of reach: aerc's
todo.sr.ht returned errors, so there are no aerc bug reports here, only its
code. Geary's comment threads need a login, so only the issue descriptions
were read.

## Principles that come out of it

These ten principles recur across the pitfalls. The rules below apply them.

1. **The server is the master of server state.** The local store is master
   only of work the server has not yet accepted: unsent mail, and drafts not
   yet uploaded. This is RFC 4549 §2.
2. **Absence is never a deletion.** A message disappears locally only on an
   explicit signal from a complete, valid view of the server. Even then, the
   local copy becomes a tombstone before it is purged.
3. **Identity is not a header.** On Gmail a message is its `X-GM-MSGID`. On
   other servers it is (mailbox, UIDVALIDITY, UID), with a content hash for
   reconciliation. It is never its Message-ID alone.
4. **Every remote change is a durable intent.** The intent is journalled
   before it is sent, and moves through explicit states (enums, not flags).
   An ambiguous outcome is resolved by reading the server, never by
   repeating the command blindly.
5. **Send deltas, not states.** Use `+FLAGS`/`-FLAGS` and
   `+X-GM-LABELS`/`-X-GM-LABELS`, made conditional with `UNCHANGEDSINCE`
   where the server allows it.
6. **Never remove the source before the destination is confirmed.**
7. **Send at most once.** An ambiguous send is shown to the user, never
   retried silently.
8. **A checkpoint is committed with the data it covers.** HIGHESTMODSEQ,
   UIDNEXT and historyId go in the same transaction as the changes they
   account for.
9. **Accounts never share anything.** Each has its own store, tokens, queues
   and connections.
10. **Never trust names or defaults.** Use SPECIAL-USE attributes, and read
    the account's Gmail settings, because they change what a delete does.

---

## 1. Losing mail

### SYNC-01: Absence taken for deletion

- **What happens.** The client compares its local list with what the server
  just listed. Anything missing from the listing is taken as deleted, then
  deleted locally, and by a two-way syncer remotely too. The listing can be
  partial, though:
  - a sync window ("last N messages", "since date");
  - a fetch that failed halfway;
  - Gmail's per-folder size limit;
  - an empty or broken local folder;
  - lost sync state.
- **Evidence.**
  - [V] K-9 lists a window by sequence numbers (the last `visibleLimit`
    messages, or those since `earliestPollDate`). It then destroys every
    local message whose UID is not in that window
    ([ImapSync.kt L125-L205](https://github.com/thunderbird/thunderbird-android/blob/2d881297d9005af4d8035d382f078d07aaa0e079/backend/imap/src/main/java/com/fsck/k9/backend/imap/ImapSync.kt#L125-L205)).
    That is correct for a cache, and wrong for an archive.
  - [V] offlineimap
    [#349](https://github.com/OfflineIMAP/offlineimap/issues/349): the user
    emptied local folders while the sync state remained, and the syncer
    deleted "all mail" from the remote Gmail account.
  - [V] offlineimap
    [#426](https://github.com/OfflineIMAP/offlineimap/issues/426): a broken
    Maildir symlink made local look empty, and the whole remote store was
    purged.
  - [V] offlineimap [#2](https://github.com/OfflineIMAP/offlineimap/issues/2):
    an empty local INBOX wiped the remote INBOX, twice.
  - [V] offlineimap
    [#380](https://github.com/OfflineIMAP/offlineimap/issues/380): a
    truncated state file led to mail being removed.
  - [V] isync's man page: by default "mbsync will not delete any messages".
    Expunges are only propagated as `\Deleted` flags until the user turns on
    `Expunge`
    ([mbsync.1.in L814-L817](https://sourceforge.net/p/isync/isync/ci/42cfa1adbad64b71c846a12d8e26957769c6ced0/tree/src/mbsync.1.in#l814)).
- **Consequence.** Mail lost on both sides, and the phone shows the loss
  too.
- **Mature clients.**
  - Caches (K-9, Geary's prefetch window) delete local copies outside the
    window, because the server keeps them.
  - isync is conservative by default.
  - offlineimap added a `sync_deletes` switch after the incidents.
- **Rule.**
  - A message is removed locally only on one of these signals:
    - an `EXPUNGE` or `VANISHED` received in a session whose UIDVALIDITY
      matches the store;
    - a complete UID enumeration (`UID SEARCH ALL` or `UID FETCH 1:*`) that
      finished with a tagged OK, in a folder with no size limit;
    - a Gmail API `messageDeleted` history record.
  - On Gmail, "gone from a label folder" only means "label removed"; see
    SYNC-03.
  - The local removal is a tombstone: the body is kept for a grace period
    (to decide, see the open questions), so the backup survives a server
    bug.
  - Local absence never causes a remote deletion. Deleting on the server is
    always a user intent in the journal (SYNC-06).
- **Tests.**
  - (fake) A folder of 1,000 messages. The server drops the connection after
    returning 400 UIDs to `UID FETCH 1:* (FLAGS)`. Assert that no message is
    tombstoned and none is deleted remotely.
  - (fake) Same folder, with Gmail's folder size limit set to 500: the
    server shows only the newest 500. Assert that nothing is tombstoned and
    that the account reports "folder truncated by server setting".
  - (local) Delete the local store's files for one folder and sync. Assert
    that no `STORE \Deleted`, `EXPUNGE`, `MOVE` or Gmail `trash` is sent.

### SYNC-02: UIDVALIDITY changes

- **What happens.** UIDs are only valid together with the folder's
  UIDVALIDITY. When the server changes it, every cached UID is meaningless.
  This happens after a server migration, a mailbox rebuild, deleting and
  re-creating a folder, renaming a Gmail label, or at random on some servers.
  A client then either:
  - wipes the folder and downloads it again, losing local-only state and
    pending operations; or
  - keeps using the old UIDs, and acts on the wrong messages.
- **Evidence.**
  - [V] RFC 9051 §2.3.1.1: UIDs "SHOULD NOT change between sessions". If
    they do, UIDVALIDITY "MUST be greater", and an expunged UID "MUST NOT be
    reused under the same UIDVALIDITY". RFC 7162 §3.1.2.1: the client "MUST
    delete the cached value of HIGHESTMODSEQ".
  - [V] RFC 4549 §4.1: on a UIDVALIDITY change, drop the cache and the
    queued actions that refer to its UIDs, but "MUST NOT cancel any
    scheduled uploads (i.e., APPENDs)".
  - [V] Thunderbird throws the folder's database away and downloads
    everything again
    ([nsImapMailFolder.cpp L2466-L2472](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapMailFolder.cpp#L2466-L2472),
    [L2570-L2640](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapMailFolder.cpp#L2570-L2640)).
    Its offline playback deletes all pending offline operations of a folder
    whose UIDVALIDITY changed
    ([nsImapOfflineSync.cpp L765-L779](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapOfflineSync.cpp#L765-L779)).
    A TODO notes that offline deletes are keyed by local key, not by UID
    (bug 1806770,
    [L2447-L2451](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapMailFolder.cpp#L2447-L2451)).
  - [V] K-9 clears the folder's local cache
    ([ImapSync.kt L91-L99](https://github.com/thunderbird/thunderbird-android/blob/2d881297d9005af4d8035d382f078d07aaa0e079/backend/imap/src/main/java/com/fsck/k9/backend/imap/ImapSync.kt#L91-L99)).
  - [V] isync does not trust a UIDVALIDITY change. It re-validates its known
    pairs by Message-ID, and accepts the change as spurious only if nothing
    contradicts it and enough messages (20, or 80% of them) confirm it.
    Otherwise it stops the sync rather than guess. It notes this cannot work
    for a small Drafts folder
    ([sync.c L836-L890](https://sourceforge.net/p/isync/isync/ci/42cfa1adbad64b71c846a12d8e26957769c6ced0/tree/src/sync.c#l836)).
    isync's NEWS for 1.4.1 records "Fixed UIDVALIDITY change recovery
    potentially leading to data loss" [V].
  - [V] Thunderbird [bug 1584983](https://bugzilla.mozilla.org/show_bug.cgi?id=1584983):
    Office 365 changed UIDVALIDITY on many folders. Thunderbird downloaded
    everything again and kept the old copies, and profiles grew by tens of
    GB.
  - [V] Thunderbird [bug 2053352](https://bugzilla.mozilla.org/show_bug.cgi?id=2053352):
    a spurious change (0, then the real value) when a folder is created.
  - [V] aerc keys its header cache by folder, UIDVALIDITY and UID
    ([cache.go L166-L169](https://github.com/rjarry/aerc/blob/9313f0f0a413ba2a00f219a2de753c3d803eedaf/worker/imap/cache.go#L166-L169)).
- **Consequence.**
  - Pending archive or mark-read actions silently vanish.
  - The full local copy is downloaded again: gigabytes, and on Gmail a risk
    of hitting the bandwidth limit (SYNC-50).
  - Or there are duplicates in the local archive.
- **Mature clients.** Wipe and download again (Thunderbird, K-9), or verify
  and refuse (isync).
- **Rule.**
  - Store UIDs as (folder, UIDVALIDITY, UID).
  - On a change, never wipe. Re-map instead:
    - on Gmail, by `X-GM-MSGID` (`UID FETCH 1:* (X-GM-MSGID)` is cheap and
      exact);
    - elsewhere, by a content key (Message-ID plus size plus INTERNALDATE
      plus a hash of the headers), refusing ambiguous matches as RFC 4549
      §4.2.1 does.
  - Bodies already stored are re-attached, not downloaded again.
  - Pending intents are re-targeted by stable identity. Those that cannot be
    re-targeted are shown to the user, never dropped.
  - Pending APPENDs (drafts, outbox copies) are always kept.
  - Forget HIGHESTMODSEQ.
- **Tests.**
  - (fake) Sync a folder of 200 messages, with bodies stored. Queue
    "mark read" for 10 messages while offline. The server bumps UIDVALIDITY
    and renumbers the UIDs, keeping X-GM-MSGID. Reconnect. Assert:
    - no body is downloaded again;
    - the 10 messages get `\Seen` on their new UIDs;
    - there are no duplicates in the store.
  - (fake, non-Gmail) Same scenario, with two messages sharing a
    Message-ID. Assert that those two are flagged as unresolved, and that
    their pending intents are shown to the user rather than applied.

### SYNC-03: What "delete" means on Gmail depends on the folder and on the account's settings

- **What happens.** On Gmail, IMAP folders are labels. The outcome of
  `\Deleted` plus `EXPUNGE` depends on where it happens:
  - in a label folder (INBOX included), it removes that label, and the
    message stays in All Mail;
  - in `[Gmail]/Trash` or `[Gmail]/Spam`, it deletes the message for good;
  - a `COPY` or `MOVE` into Trash or Spam takes the message out of every
    folder at once; seen on the test account (spike 6), a user label
    still stays on a message moved to the Trash, and only `\Inbox` goes.

  The account's IMAP settings also change what happens: `autoExpunge` on or
  off, and `expungeBehavior` set to archive, trash or delete forever.
- **Evidence.**
  - [V] Google, ImapSettings: `autoExpunge` ("If this value is true, Gmail
    will immediately expunge a message when it is marked as deleted in
    IMAP"), and `expungeBehavior` = `archive`, `trash` or `deleteForever`
    ([ImapSettings](https://developers.google.com/workspace/gmail/api/reference/rest/v1/ImapSettings)).
    They can be read with `users.settings.getImap`.
  - [V] Google's client settings page recommends "Just mark it as
    deleted", and notes that messages deleted from an IMAP folder remain in
    All Mail ([support 78892](https://support.google.com/mail/answer/78892)).
  - [V] Thunderbird
    [bug 450376](https://bugzilla.mozilla.org/show_bug.cgi?id=450376)
    (RESOLVED INVALID, "Gmail's design"): copying or moving to Spam or Trash
    removes the message from every label folder, which "looks to be mail
    loss for user".
  - [V] Thunderbird
    [bug 1871046](https://bugzilla.mozilla.org/show_bug.cgi?id=1871046):
    with Auto-Expunge off and "move to Trash" on expunge, emptying Trash in
    the client deleted five years of mail.
  - [V] Thunderbird
    [bug 2085765](https://bugzilla.mozilla.org/show_bug.cgi?id=2085765)
    (unconfirmed, October 2026): a select-all and Delete in Gmail Trash
    emptied every other folder.
  - [V] To delete for good, Thunderbird copies to Trash, then reads the new
    UIDs from COPYUID, marks them `\Deleted` and runs `UID EXPUNGE` there. A
    comment explains that a copy to Gmail Trash acts as a move
    ([nsImapProtocol.cpp L3203-L3260](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapProtocol.cpp#L3203-L3260)).
    Geary does the same
    ([imap-engine-gmail-folder.vala L53-L97](https://gitlab.gnome.org/GNOME/geary/-/blob/86732800d5c09acc1cedcb3e4a876290201b5056/src/engine/imap-engine/gmail/imap-engine-gmail-folder.vala#L53-L97)).
  - [V] Geary archives by `MOVE` to All Mail; Gmail reports the existing
    All Mail UID and copies nothing
    ([L31-L36](https://gitlab.gnome.org/GNOME/geary/-/blob/86732800d5c09acc1cedcb3e4a876290201b5056/src/engine/imap-engine/gmail/imap-engine-gmail-folder.vala#L31-L36)).
  - [V] isync recommends configuring Gmail not to auto-expunge, and relying
    on Gmail's own trash
    ([mbsync.1.in L809-L835](https://sourceforge.net/p/isync/isync/ci/42cfa1adbad64b71c846a12d8e26957769c6ced0/tree/src/mbsync.1.in#l809)).
- **Consequence.** "Empty Trash" or a delete in the wrong place destroys
  mail everywhere, the phone included. Or an archive is taken for a delete.
- **Mature clients.** They special-case Gmail by its capability `X-GM-EXT-1`
  (Thunderbird's `is_gmail`, aerc's provider detection, Geary's
  GmailAccount).
- **Rule.**
  - On Gmail, actions are label operations, never folder expunges:
    - **archive** = `UID STORE -X-GM-LABELS (\Inbox)` on the All Mail UID;
    - **label** = `+X-GM-LABELS`;
    - **trash** = `+X-GM-LABELS (\Trash)`, or MOVE to the `\Trash`
      special-use folder;
    - **delete forever** happens only in Trash or Spam, by `UID EXPUNGE` of
      exactly the UIDs the user chose, and asks the user to confirm.
  - Never send a bare `EXPUNGE` or `CLOSE` on Gmail: they expunge whatever
    any client marked `\Deleted` (RFC 4315 §2.1). Use `UNSELECT`.
  - Read the account's IMAP settings with the API at setup, and when they
    are risky (`autoExpunge` off, `expungeBehavior` = `deleteForever`), say
    so in plain words. Our behaviour does not depend on them, because we
    never rely on `\Deleted` outside Trash.
  - "Empty Trash" acts on the UIDs listed in Trash at that moment, by
    `X-GM-MSGID`, and asks for confirmation first.
- **Tests.**
  - (fake, Gmail mode) A message in INBOX with labels `Work` and `\Inbox`.
    Archive it. Assert that the commands are `-X-GM-LABELS (\Inbox)` only,
    and that the message is still in All Mail with `Work`.
  - (fake, Gmail mode, `expungeBehavior=deleteForever`, `autoExpunge=false`)
    Empty Trash with 3 messages. Assert:
    - only 3 UIDs are expunged, with `UID EXPUNGE`;
    - All Mail keeps its other messages;
    - no bare `EXPUNGE` or `CLOSE` was sent.
  - (fake, Gmail mode) Move to Spam. Assert that the store shows the message
    in Spam only, and that no tombstone is created (it still exists).

### SYNC-04: The source removed before the destination is confirmed

- **What happens.** A move is a copy, then a removal. If the client removes
  the source, locally or remotely, before the destination has the message
  and has said so, a failure in between loses it. This shows up offline,
  under throttling, and on timeouts.
- **Evidence.**
  - [V] Thunderbird
    [bug 1787963](https://bugzilla.mozilla.org/show_bug.cgi?id=1787963)
    (FIXED 2022): a message moved from local to IMAP while offline vanished
    when the client went back online.
  - [V] Thunderbird
    [bug 1296066](https://bugzilla.mozilla.org/show_bug.cgi?id=1296066):
    during a move from local to IMAP, the server was throttling; the source
    was deleted, and the destination never received the message.
  - [V] RFC 6851 §3.3: with MOVE, each message "SHOULD either be moved or
    unaffected" and "MUST" stay in at least one of the two mailboxes. The
    UID COPY, STORE `\Deleted`, UID EXPUNGE emulation does not have the same
    semantics.
- **Consequence.** Mail lost.
- **Mature clients.** Thunderbird fixed it case by case, after the bug
  reports.
- **Rule.**
  - Use `UID MOVE` when it is offered.
  - Otherwise use `UID COPY`, then check COPYUID (or search the destination
    by `X-GM-MSGID` or the content key), and only then `STORE +FLAGS.SILENT
    \Deleted` and `UID EXPUNGE` of those UIDs.
  - Local copies are re-pointed, never deleted then re-fetched.
  - An upload from local to the server (an imported archive, a draft)
    deletes the local file only after APPENDUID, or after a search found it.
- **Test.** (fake, no MOVE) Move 5 messages. The server answers the `COPY`
  with OK, then drops the connection before the `STORE`. Reconnect. Assert:
  - both folders are consistent with the server;
  - no message is missing anywhere;
  - the pending intent resumes at "verify destination", not at "copy".

### SYNC-05: Pending changes dropped silently

- **What happens.** The queue of offline actions runs, and an action fails:
  the server says NO, a UID no longer exists, or there is a timeout. The
  client drops the action, so the user's archive or mark-read never happens,
  and nothing says so.
- **Evidence.**
  - [V] Thunderbird's offline playback clears an operation when it
    succeeded, when the server answered NO, or when a move or copy timed out
    ([nsImapOfflineSync.cpp L107-L116](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapOfflineSync.cpp#L107-L116)).
    A timed-out move is thus taken as done.
  - [V] Thunderbird for Android
    [#4450](https://github.com/thunderbird/thunderbird-android/issues/4450):
    the queue of pending commands drops commands on "permanent" failure,
    silently.
  - [V] RFC 4549 §5.1: a flag change or an expunge on a message that is
    gone is not an error.
- **Consequence.**
  - The batch triage "mark read and archive ten messages" half-happens.
  - The phone still shows mail as unread or in the inbox.
  - The user believes it is done.
- **Rule.**
  - Each intent ends in one of these states: `Done`, `Moot` (the target no
    longer exists, so nothing to do: logged), `Rejected` (the server
    refused: shown to the user, with the server's words and a retry
    button), or `Ambiguous` (see SYNC-14).
  - Only `Done` and `Moot` are removed from the journal.
- **Test.** (fake) Queue "archive" on 10 messages offline. While offline,
  the server expunges 2 of them (another client), and is scripted to answer
  `NO [LIMIT]` to the 7th STORE. Reconnect. Assert:
  - 7 are archived;
  - 2 are `Moot`;
  - 1 is `Rejected` and shown;
  - the journal holds exactly 1 intent.

### SYNC-06: Multi-step operations without a journal; a crash halfway through

- **What happens.** "Delete forever" on Gmail (copy to Trash, select Trash,
  STORE, UID EXPUNGE), a move without MOVE, and "send then save to Sent" all
  take several commands. A crash, kill or disconnection between steps leaves
  a state nobody remembers having to finish. A sync interrupted halfway also
  has to be resumable.
- **Evidence.**
  - [V] Geary's Gmail delete-forever runs its steps after the copy outside
    its replay queue. Its own TODO says that if the connection dies, "there's
    no record that Geary needs to perform the final remove"
    ([imap-engine-gmail-folder.vala L57-L60](https://gitlab.gnome.org/GNOME/geary/-/blob/86732800d5c09acc1cedcb3e4a876290201b5056/src/engine/imap-engine/gmail/imap-engine-gmail-folder.vala#L57-L60)).
  - [V] isync keeps a journal beside its sync state and replays it after an
    interruption
    ([sync_state.c L283](https://sourceforge.net/p/isync/isync/ci/42cfa1adbad64b71c846a12d8e26957769c6ced0/tree/src/sync_state.c#l283)).
  - [V] Pimalaya added a process lock, "only one synchronization can be
    performed at a time (for a same account)"
    ([CHANGELOG L841](https://github.com/pimalaya/core/blob/b3a9640a2b2e882f07655e711197b3dbd72ea176/email/CHANGELOG.md?plain=1#L841)).
- **Consequence.** Messages stuck in Trash that the user believes are
  deleted. Half-moved messages. Two sync processes racing on one store.
- **Rule.**
  - A multi-step operation is one intent with numbered steps. Each step's
    completion is committed to the journal before the next starts.
  - On startup, unfinished intents resume at their last committed step, and
    first verify server state.
  - One sync engine per account, held by a lock file that holds the process
    ID. A second instance refuses to start.
- **Test.** (fake) Run delete-forever on 3 messages, and kill the engine (a
  real SIGKILL of the test's child process) after the COPY to Trash
  succeeded. Restart. Assert that the 3 messages are expunged from Trash,
  that nothing else is, and that the journal is empty. Repeat with the kill
  placed at each step.

### SYNC-07: Sequence numbers, and the shifts caused by expunges

- **What happens.** Sequence numbers change with every expunge. A client
  that sends `STORE`, `FETCH` or `COPY` with sequence numbers, or keeps a
  sequence-to-UID map across responses, acts on the wrong message once an
  EXPUNGE arrives. That EXPUNGE may come from another client, or from its
  own MOVE. Servers even differ in the order of the EXPUNGE responses they
  send for one command.
- **Evidence.**
  - [V] RFC 9051 §7.5.1: each EXPUNGE immediately decrements the sequence
    numbers of the messages after it.
  - [V] RFC 9051 §5.5: no EXPUNGE during a FETCH, STORE or SEARCH without
    UID, but EXPUNGE is allowed during their UID forms.
  - [V] aerc needed an "expunge handler" with per-provider policies:
    - Gmail and FastMail expunge in increasing order and renumber after each
      one;
    - Office 365 expunges in decreasing order;
    - Dovecot expunges in a seemingly random order.

    ([expungehandler.go L7-L27](https://github.com/rjarry/aerc/blob/9313f0f0a413ba2a00f219a2de753c3d803eedaf/worker/imap/expungehandler.go#L7-L27)).
  - [V] Geary [#1630](https://gitlab.gnome.org/GNOME/geary/-/issues/1630):
    flags read in one folder were stored by UID on a connection selected on
    another folder, so the UIDs hit the wrong messages.
- **Consequence.** The wrong message is flagged, moved or deleted.
- **Rule.**
  - Only UID commands are sent.
  - Sequence numbers are used only to apply the server's untagged
    responses, in a per-session map that each EXPUNGE updates.
  - Every UID command is checked against the selected mailbox and its
    UIDVALIDITY, by the type system: a UID type that carries its mailbox.
- **Test.** (fake) While the client runs a batch `UID STORE` on 10 UIDs,
  the server injects EXPUNGE responses for lower-numbered messages in each
  of three orders (ascending, descending, random). Assert that exactly the
  10 intended messages changed, and that the local map equals the server's.

### SYNC-08: The local store breaks: crash, full disk, upgrade, failed authentication

- **What happens.**
  - The local database or files are left half-written by a crash, a power
    cut or a full disk.
  - An upgrade moves or resets the app's data, and with it the only copy of
    unsent mail.
  - A failed login while saving a draft discards the composition.
- **Evidence.**
  - [V] Geary [#470](https://gitlab.gnome.org/GNOME/geary/-/issues/470):
    the unsent mail in the local Outbox vanished in an upgrade (packaging
    changed), and the user only found out days later.
  - [V] Thunderbird
    [bug 250706](https://bugzilla.mozilla.org/show_bug.cgi?id=250706): the
    draft was lost when the IMAP login failed during "save draft".
  - [V] Geary [#545](https://gitlab.gnome.org/GNOME/geary/-/issues/545):
    with an expired Gmail OAuth credential, the composer disappeared and the
    draft was never saved.
  - [V] offlineimap
    [#380](https://github.com/OfflineIMAP/offlineimap/issues/380): a
    truncated state file led to the deletion of mail.
- **Consequence.** Lost drafts and lost outgoing mail: the user's own words,
  which no server holds yet.
- **Rule.**
  - What the user writes is saved locally first: a durable write, with
    fsync, through a temporary file and an atomic rename, or a database
    transaction. Only then is it uploaded. An upload's failure never touches
    the local copy.
  - The store has a schema version and a migration that is tested. It never
    deletes unknown data.
  - On a full disk:
    - sync stops downloading, at a reserve threshold, before writes fail;
    - drafts and the outbox keep a reserved margin;
    - the user is told.
  - A corrupt sync state means "start over from the server, treating
    nothing as deleted" (SYNC-01), never "the folder is empty".
- **Tests.**
  - (local) Fill a small tmpfs to the reserve threshold while syncing.
    Assert that the sync pauses with a clear state, that a draft can still
    be saved, and that nothing is corrupt after a restart.
  - (local) Truncate the sync-state file and restart. Assert that there are
    no remote deletions and no local tombstones, only a fresh comparison.
  - (local) Make authentication fail during a draft save. Assert that the
    draft is on disk and in the outbox of uploads.

---

## 2. Duplicating mail

### SYNC-10: One Gmail message, many folders

- **What happens.**
  - On Gmail, a message with three labels appears in INBOX, each label
    folder and All Mail, each with its own UID. A folder-by-folder client
    stores it several times, counts it several times, and notifies it
    several times.
  - Moving a message between label folders looks like a deletion in one
    folder and a new message in the other.
- **Evidence.**
  - [V] Google: `X-GM-MSGID` identifies "a unique message across multiple
    folders"
    ([IMAP extensions](https://developers.google.com/gmail/imap/imap-extensions)).
    RFC 6154: `\All` "is almost certain to represent a virtual mailbox".
  - [V] Thunderbird fetches `X-GM-MSGID X-GM-THRID X-GM-LABELS` with the
    headers on Gmail
    ([nsImapProtocol.cpp L3779](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapProtocol.cpp#L3779)).
    It stores the IDs on each header
    ([nsImapMailFolder.cpp L3065-L3075](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapMailFolder.cpp#L3065-L3075)).
    A "Gmail hack" reads a body already stored in another folder by its
    X-GM-MSGID instead of downloading it again
    ([L9023](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapMailFolder.cpp#L9023)).
  - [V] Thunderbird
    [bug 540424](https://bugzilla.mozilla.org/show_bug.cgi?id=540424): each
    Gmail message is notified twice, from Inbox and from All Mail.
  - [V] Thunderbird
    [bug 1875681](https://bugzilla.mozilla.org/show_bug.cgi?id=1875681):
    search shows each message from All Mail and from its labels.
- **Consequence.**
  - Twice the storage and the downloads, which counts against the
    2,500 MB/day limit.
  - Duplicate notifications and duplicate search hits.
  - The assistant reads every mail several times.
- **Rule.**
  - On Gmail, the store holds one message per `X-GM-MSGID`, with its label
    set.
  - Bodies are downloaded once, from All Mail.
  - Label folders are views computed from labels, never stored separately.
  - Notifications are keyed by `X-GM-MSGID`, and the rule on what to notify
    is decided by INBOX membership and importance.
- **Test.** (fake, Gmail mode) 50 messages, 20 with 2–4 labels. Run the
  initial sync. Assert:
  - 50 rows and 50 bodies;
  - each body fetched once;
  - one notification per new INBOX message, even when it arrives in three
    folders at once.

### SYNC-11: Sent mail saved twice

- **What happens.** After SMTP, a client APPENDs a copy to Sent. Gmail
  already saves every message sent through its SMTP into Sent, and so do
  Outlook.com and others. The result is two copies. With Message-ID
  rewriting (Outlook), deduplication by Message-ID misses.
- **Evidence.**
  - [V] Google: "Sent messages are automatically copied to the Gmail/Sent
    folder if your email client uses SMTP"
    ([support 78892](https://support.google.com/mail/answer/78892)).
  - [V] Geary's Gmail account sets `save_sent = false`
    ([imap-engine-gmail-account.vala L21](https://gitlab.gnome.org/GNOME/geary/-/blob/86732800d5c09acc1cedcb3e4a876290201b5056/src/engine/imap-engine/gmail/imap-engine-gmail-account.vala#L21)).
  - [V] himalaya
    [#693](https://github.com/pimalaya/himalaya/issues/693) (fixed in v2):
    "message send duplicates emails on Gmail (SMTP + IMAP APPEND)".
  - [V] Thunderbird for Android
    [#9663](https://github.com/thunderbird/thunderbird-android/issues/9663)
    and [#2736](https://github.com/thunderbird/thunderbird-android/issues/2736):
    Outlook.com auto-copies too, and in #2736 it rewrites the Message-ID, so
    deduplication misses.
  - [V] RFC 6154: for `\Sent`, the server may save copies itself, or the
    client may be expected to.
- **Consequence.**
  - Two copies in Sent, on the phone too.
  - Duplicates in the local archive.
  - The himalaya reporter also claimed that the APPENDed copy was delivered;
    [I] this is doubtful, and to check (open questions).
- **Rule.**
  - The account's profile says whether the server auto-saves sent mail:
    `ServerSaves` or `ClientSaves`.
    - Gmail and Workspace through `smtp.gmail.com` are `ServerSaves`.
    - For unknown servers, detect it once: send a test to the user, wait,
      and search Sent by Message-ID. Or ask.
  - With `ServerSaves`, never APPEND. Instead, wait for the message to
    appear in Sent (by `X-GM-RAW "rfc822msgid:<id>"` on Gmail), and link it
    to the outbox entry.
- **Test.** (fake, Gmail mode, the server copies submitted mail into Sent)
  Send one message. Assert:
  - no APPEND to Sent was sent;
  - exactly one Sent message with that Message-ID, after the server's
    auto-copy;
  - the local outbox entry is linked to it and closed.

### SYNC-12: Drafts pile up on the server

- **What happens.** Saving a draft over IMAP means APPENDing the new
  version, then marking the old one `\Deleted`. On Gmail, a `\Deleted`
  message in Drafts is not auto-expunged, unlike other folders, and the web
  interface and the phone still show it. Every autosave adds a visible
  draft.
- **Evidence.**
  - [V] Thunderbird
    [bug 1974867](https://bugzilla.mozilla.org/show_bug.cgi?id=1974867)
    (FIXED 2025), "Drafts saved to Gmail via IMAP are not removed when
    superseded and build up".
    - Comment 8 explains Gmail's behaviour in Drafts.
    - The fix (comment 17) runs `UID EXPUNGE` on the superseded draft.
    - It supersedes [bug 618553](https://bugzilla.mozilla.org/show_bug.cgi?id=618553)
      (95 comments).
  - [V] Thunderbird
    [bug 562748](https://bugzilla.mozilla.org/show_bug.cgi?id=562748):
    superseded Gmail drafts show up in Trash.
  - [V] Thunderbird
    [bug 1843680](https://bugzilla.mozilla.org/show_bug.cgi?id=1843680): the
    same build-up on Microsoft 365.
  - [V] Geary [#1641](https://gitlab.gnome.org/GNOME/geary/-/issues/1641)
    (open), "Composing email spams drafts in GMail".
  - [V] Geary [#649](https://gitlab.gnome.org/GNOME/geary/-/issues/649):
    drafts not discarded on send reappear.
  - [V] K-9 APPENDs the new draft first and deletes the old one afterwards,
    the safe order
    ([DraftOperations.kt L54-L89](https://github.com/thunderbird/thunderbird-android/blob/2d881297d9005af4d8035d382f078d07aaa0e079/legacy/core/src/main/java/com/fsck/k9/controller/DraftOperations.kt#L54-L89)).
- **Consequence.** Dozens of copies of one draft on the phone. A draft that
  was sent still sits in Drafts.
- **Rule.**
  - Autosave writes locally often, and uploads rarely: when the composer
    closes, after a pause in typing (a few minutes, to decide), and before
    sending. Never at every keystroke tick.
  - To replace a draft: APPEND the new version and get its UID (APPENDUID),
    then `UID STORE +FLAGS.SILENT (\Deleted)` and `UID EXPUNGE` on the old
    UID only.
  - On Gmail, consider the Gmail API's drafts instead (SYNC-13).
  - After a send, the draft is removed the same way, once the send is
    `Done`.
- **Test.** (fake, Gmail mode: `\Deleted` in Drafts is never auto-expunged,
  and the "phone view" lists every non-expunged message) Edit a draft over
  30 minutes with 10 uploads, then send it. Assert:
  - at every point, the phone view shows at most one draft;
  - after the send, it shows none.

### SYNC-13: The same draft edited on the computer and the phone

- **What happens.** The user starts a draft on the computer and goes on with
  it on the phone, days later. The phone replaces the draft with a new
  message, with a new UID and a new X-GM-MSGID, and the old one vanishes.
  The computer's composer still holds the old version. When it saves, it
  APPENDs a third version and deletes the "old" UID, which is already gone.
  The result is two drafts, and one side's edits are hidden in the other.
  Flags such as the star are lost in the replacement.
- **Evidence.**
  - [V] Gmail API: a draft ID is stable, but "the underlying message IDs
    change every time the message is replaced". `drafts.update` "Replaces a
    draft's content". `drafts.send` deletes the draft and creates a new
    message
    ([drafts guide](https://developers.google.com/gmail/api/guides/drafts),
    [drafts.update](https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/update)).
  - [V] lieer skips a message whose ID does not match the local file, "this
    can happen if a draft is edited remotely and is synced before it is
    sent"
    ([remote.py L618-L626](https://github.com/gauteh/lieer/blob/bea135a7a9e2bff36282a92854fe930f71ef781a/lieer/remote.py#L618-L626)).
  - [V] Thunderbird for Android
    [#6652](https://github.com/thunderbird/thunderbird-android/issues/6652):
    a draft edit is a delete plus an APPEND, so the star is lost unless it
    is copied over.
  - [I] IMAP has no way to say "this new message replaces that draft".
    Matching a phone's new version to ours needs a heuristic: same thread,
    same `In-Reply-To`, same Message-ID if the phone keeps it. To be checked
    on a real account (open questions).
- **Consequence.** Duplicate drafts, a lost edit, or the wrong version sent:
  "wrongly sent".
- **Rule.**
  - A local draft records the server identity it was based on: its
    X-GM-MSGID, or its Gmail API draft ID.
  - Before uploading and before sending, the client checks that this base
    still exists unchanged. If the base is gone and a successor appeared
    (same thread, a recent draft), it stops and shows both versions: "Edited
    on another device. Keep this one / keep the other / keep both."
  - The client never sends a draft whose base changed on the server without
    the user choosing.
  - Flags and labels of the old draft are carried over to the new one.
  - Gmail first: drafts through the Gmail API (`drafts.create`,
    `drafts.update`, `drafts.send`), whose stable draft ID makes the
    succession explicit. Over IMAP for other providers. This is a decision
    for the maintainer (end of the document).
- **Test.** (fake, Gmail mode) Draft D1 uploaded by the client. A "phone"
  script replaces it with D2 (same thread, new text). The client, offline,
  edits D1 and then reconnects. Assert:
  - nothing is uploaded or sent automatically;
  - a conflict is raised that holds both texts;
  - after "keep mine", the server holds exactly one draft, the client's.

### SYNC-14: A retry repeats an operation that had worked

- **What happens.** An APPEND, COPY or MOVE times out, or the connection
  drops before the tagged response. The server may have done it. Retrying
  creates a second copy; giving up may lose it (SYNC-05). Without APPENDUID,
  finding what was appended by searching its Message-ID can pick the wrong
  message.
- **Evidence.**
  - [V] Thunderbird
    [bug 2063253](https://bugzilla.mozilla.org/show_bug.cgi?id=2063253)
    (NEW, September 2026): a second move re-sends the first, which is still
    in flight, so the destination gets three messages for two moves. It was
    found on Thunderbird's fake server with a slow COPY.
  - [V] Geary [#543](https://gitlab.gnome.org/GNOME/geary/-/issues/543):
    saving a large sent message to Sent failed and was retried without end,
    leaving about 5 GB of copies in Sent.
  - [V] RFC 4549 §5.1: after a lost connection, the client "MUST make sure
    that the interrupted command was indeed not executed" before replaying
    it.
  - [V] RFC 4549 §4.2.1: without UIDPLUS, find an appended message by
    searching its headers. If several UIDs match, use none.
  - [V] K-9, without APPENDUID, searches `HEADER MESSAGE-ID` and takes the
    first UID returned
    ([RealImapFolder.kt L1113-L1127](https://github.com/thunderbird/thunderbird-android/blob/2d881297d9005af4d8035d382f078d07aaa0e079/mail/protocols/imap/src/main/java/com/fsck/k9/mail/store/imap/RealImapFolder.kt#L1113-L1127)).
    [I] Successive drafts often share a Message-ID, so that first UID can be
    the wrong one.
  - [V] isync gives each message it uploads a temporary unique ID (TUID)
    header, journals it, and after an interruption matches the uploaded
    message by that TUID
    ([sync_state.c L566-L614](https://sourceforge.net/p/isync/isync/ci/42cfa1adbad64b71c846a12d8e26957769c6ced0/tree/src/sync_state.c#l566)).
- **Consequence.** Duplicates on the server, and unbounded growth. Or, with
  a wrong match, the deletion of the wrong message.
- **Rule.**
  - Every upload gets a unique marker of ours, recorded in the journal
    before the APPEND: an `X-<app>-Upload-Id` header, or a unique
    Message-ID for drafts we create.
  - After an ambiguous outcome, the next step is a search by that marker,
    or by `X-GM-MSGID` or the content key for COPY and MOVE:
    - found once: `Done`;
    - not found: retry, with bounded attempts and backoff;
    - found several times: keep one and remove the others by UID.
  - Retries have a ceiling, after which the intent is shown to the user as
    `Rejected`.
  - There is never a second command for the same intent while the first is
    in flight.
- **Test.** (fake) The APPEND is accepted, then the connection is dropped
  before the tagged OK. Reconnect. Assert:
  - one search by marker;
  - no second APPEND;
  - one message on the server.

  The same test runs with the APPEND not accepted: assert exactly one retry.

### SYNC-15: Message-ID taken as a unique key

- **What happens.** Message-ID is set by the sender. It can be missing,
  duplicated (a mailing-list copy and your own copy, a sent copy and the
  received copy of a message to yourself, resends), or rewritten by the
  server. A sync keyed by Message-ID merges different messages, or fails to
  match the same one.
- **Evidence.**
  - [V] Pimalaya's sync builds its four-way comparison (local, local cache,
    remote, remote cache) keyed by Message-ID
    ([sync/mod.rs L73](https://github.com/pimalaya/core/blob/b3a9640a2b2e882f07655e711197b3dbd72ea176/email/src/email/sync/mod.rs#L73),
    [patch.rs L33-L43](https://github.com/pimalaya/core/blob/b3a9640a2b2e882f07655e711197b3dbd72ea176/email/src/email/sync/patch.rs#L33-L43)).
    On a conflict it keeps the side where the message exists, "in order not
    to lose data"
    ([patch.rs L84-L92](https://github.com/pimalaya/core/blob/b3a9640a2b2e882f07655e711197b3dbd72ea176/email/src/email/sync/patch.rs#L84-L92)).
  - [V] lieer's comments on duplicates explain that "there might be
    duplicate messages across gmail accounts with the same message id"
    ([remote.py L600-L609](https://github.com/gauteh/lieer/blob/bea135a7a9e2bff36282a92854fe930f71ef781a/lieer/remote.py#L600-L609)).
  - [V] Thunderbird for Android
    [#2736](https://github.com/thunderbird/thunderbird-android/issues/2736):
    Outlook rewrites the Message-ID of sent mail.
  - [V] isync refuses to re-validate messages without a Message-ID
    (sync.c, see SYNC-02).
- **Consequence.** Two mails shown as one, so one is hidden. Or the same
  mail stored twice.
- **Rule.**
  - Message-ID is used for threading and as one input to a content key, and
    never alone.
  - Identity: `X-GM-MSGID` on Gmail; (folder, UIDVALIDITY, UID) elsewhere.
  - A match by Message-ID is accepted only when it is unique and the size
    and date agree.
- **Test.** (fake) Two different messages with the same Message-ID (a sent
  copy, and the copy received from a list, with different bodies), and one
  message with none. Assert three distinct rows, and that a later flag
  change on one does not touch the other.

---

## 3. Sending wrongly: twice, never, or as the wrong person

### SYNC-20: The outcome of the SMTP submission is unknown

- **What happens.** The client sends `DATA`, the message, and the final
  `.`, and then the connection drops or times out before the `250`. The
  server may have queued the message. A retry may send it twice. A failure
  report may make the user send it again.
- **Evidence.**
  - [V] Thunderbird for Android
    [#9558](https://github.com/thunderbird/thunderbird-android/issues/9558)
    (open), in a contributor's analysis: when the connection drops while
    waiting for the reply to DATA's final dot, the client marks the error
    permanent so it never sends twice, then leaves the message stuck in the
    Outbox as "Unable to send message". The user is not told that it may
    already have gone.
  - [V] Thunderbird's SMTP client retries on a new connection only for a
    4xx reply to `MAIL` or `RCPT`, never after `DATA`
    ([SmtpClient.sys.mjs L603-L621](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/compose/src/SmtpClient.sys.mjs#L603-L621)).
  - [V] Thunderbird for Android
    [#10010](https://github.com/thunderbird/thunderbird-android/issues/10010)
    (open): a mail sent twice through Outlook, per the user.
- **Consequence.** The recipient gets the mail twice (a bank, a client), or
  the user believes it failed and resends it. Both are "wrongly sent".
- **Rule.** Each outgoing message is a state machine, persisted at every
  transition: `Queued → Submitting → Accepted | Rejected(permanent) |
  Deferred(temporary) | Unknown`.
  - Retry automatically only from a state where the server has certainly
    not accepted the message: a connection error before `DATA`, or a 4xx
    reply to `MAIL`/`RCPT`/`DATA` (the command, not the final dot).
  - Losing the connection after the final dot means `Unknown`. On Gmail,
    resolve it by searching Sent for our Message-ID (`X-GM-RAW
    "rfc822msgid:…"` or the API) over a few minutes:
    - found: `Accepted`;
    - not found after the wait: ask the user, saying it "may have been
      sent", with the choice to send again.
    Never resend `Unknown` automatically.
  - The Message-ID is generated once, when the message enters the outbox,
    and never changes. This makes the Sent search and the recipients'
    deduplication work.
  - At startup, an entry found in `Submitting` is `Unknown`, not `Queued`.
- **Tests.**
  - (fake SMTP) Drop the connection after receiving the final dot, with the
    message queued server side and copied to Sent. Assert that the state is
    `Unknown`, that it resolves to `Accepted` through Sent, and that there
    was a single submission.
  - Same test, but the server did not queue the message. Assert that there
    is no automatic resend, and that the user is asked.
  - Kill the process during `Submitting`. Assert that it is `Unknown` on
    restart.

### SYNC-21: Sent twice from the interface or the outbox

- **What happens.** A double click on Send. A "send again" from the outbox
  that composes a new message (a new Message-ID). A sending worker started
  twice (two windows, a restart while a send is running).
- **Evidence.**
  - [V] Thunderbird
    [bug 42194](https://bugzilla.mozilla.org/show_bug.cgi?id=42194)
    (FIXED): clicking Send twice sent the mail twice.
  - [V] Thunderbird for Android #4527, a duplicate of
    [#4491](https://github.com/thunderbird/thunderbird-android/issues/4491):
    "send again" from the Outbox makes a new message, so it is sent twice.
- **Consequence.** Duplicate mail to the recipients.
- **Rule.**
  - Send moves the draft into the outbox in one transaction, and the
    composer closes. A second click has nothing to send.
  - Exactly one sender per account, held by the same lock as sync (SYNC-06).
  - A retry from the outbox reuses the same entry and Message-ID.
- **Test.** (local) Fire "send" twice within 10 ms, and start two engine
  instances. Assert one submission at the fake SMTP server.

### SYNC-22: A failed copy to Sent treated as a failed send

- **What happens.** SMTP accepted the message, but saving the copy to Sent
  failed: a timeout, quota, or the folder is missing. If the client reports
  "send failed", the user sends it again. If it drops the copy, the only
  record of what was sent is gone.
- **Evidence.**
  - [V] Thunderbird
    [bug 28211](https://bugzilla.mozilla.org/show_bug.cgi?id=28211) (FIXED
    2022): after a sent message failed to copy to Sent, only "Retry" or
    "Cancel" were offered, and Cancel lost the only copy.
  - [V] Thunderbird
    [bug 406929](https://bugzilla.mozilla.org/show_bug.cgi?id=406929) (NEW,
    115 comments): "sent but copying to Sent failed" after an IMAP timeout.
  - [V] Thunderbird now offers, after such a failure, to retry, save to
    local folders, or skip; the message is not sent again
    ([MessageSend.sys.mjs L950-L1010](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/compose/src/MessageSend.sys.mjs#L950-L1010)).
- **Consequence.** Double sends, or a lost record of the sent mail.
- **Rule.**
  - "Sent" and "saved to Sent" are two separate intents.
  - The copy is kept locally until it is confirmed on the server: by
    APPENDUID, or, with `ServerSaves`, by finding it.
  - The interface says "sent", and separately "copy not yet saved".
- **Test.** (fake, `ClientSaves` mode) SMTP accepts the message, and the
  APPEND to Sent fails with `NO [OVERQUOTA]`. Assert:
  - the state is `Accepted`;
  - the copy is pending;
  - nothing is resubmitted;
  - the copy is uploaded once the quota frees up.

### SYNC-23: A message stuck in the outbox, unseen

- **What happens.**
  - A permanent rejection (5xx: content blocked, a recipient refused, too
    large) is shown as a vague "account problem".
  - A temporary error is retried without end.
  - One bad message blocks the queue for all the others.
  - Daily sending limits are hit.
- **Evidence.**
  - [V] Geary [#1077](https://gitlab.gnome.org/GNOME/geary/-/issues/1077):
    Gmail answered `552-5.7.0 … blocked` (permanent). Geary showed a generic
    "Account problem", and Retry left the message in the Outbox for good.
  - [V] Geary [#1482](https://gitlab.gnome.org/GNOME/geary/-/issues/1482):
    a 450 is retried silently and blocks the whole outbox, and the user
    learns when people complain.
  - [V] Geary [#1597](https://gitlab.gnome.org/GNOME/geary/-/issues/1597)
    (open), on the same outbox behaviour.
  - [V] Google's limits: 2,000 messages a day for paid Workspace and 500 for
    personal and trial accounts, over a rolling 24 hours and across all
    clients, with at most 100 recipients per SMTP message
    ([imap-smtp](https://developers.google.com/gmail/imap/imap-smtp)).
- **Consequence.** The user believes the mail left, and it did not.
- **Rule.**
  - Classify replies by their enhanced status code:
    - 5xx is `Rejected`, shown at once with the server's text in plain
      words;
    - 4xx is `Deferred`, with backoff and a visible "not sent yet,
      retrying" after a few minutes;
    - at most a day of retries, then `Rejected`.
  - Each message is retried on its own, so one never blocks another.
  - Check the recipient count and the size before submitting.
  - A message waiting in the outbox for more than a few minutes is always
    visible.
- **Test.** (fake SMTP) Queue three messages:
  - message A gets `552 5.7.0`;
  - message B gets `451 4.3.0` twice, then 250;
  - message C gets 250.

  Assert:
  - A is `Rejected` and shown;
  - B is `Accepted` after backoff;
  - C is `Accepted` without waiting for B.

### SYNC-24: Sent from the wrong account, or as the wrong identity

- **What happens.** With several accounts kept apart, a reply goes out
  through another account's SMTP. Or the From header names an address the
  authenticated account does not own, and it gets rewritten or rejected.
  Or a token is used for the wrong account.
- **Evidence.**
  - [I] We found no bug report documenting this in the clients read. The
    risk follows from the multi-account design and from what the user asked
    for ("always kept apart").
  - [I] Gmail is known to rewrite From to the authenticated address unless
    it is a configured "Send mail as" alias. Not verified at a Google page;
    see the open questions.
- **Consequence.** Mail sent as the wrong person, a leak between work and
  private accounts, and replies landing in the wrong mailbox.
- **Rule.**
  - A draft belongs to one account from its creation. A reply belongs to
    the account that holds the message it answers.
  - Sending uses only that account's transport and token. Every layer's
    types carry the account ID, and no code path takes a default account.
  - The From addresses offered are those of the account, including its Send
    As aliases, read through the API.
- **Test.** (fake, two accounts A and B) Reply to a message of A while B is
  the selected account in the interface. Assert that the SMTP session
  authenticates as A, and that the From is A's.

---

## 4. Hiding mail and missing changes

### SYNC-30: Mail hidden by server settings: folder size limit, "Show in IMAP"

- **What happens.** Two Gmail settings shrink what IMAP shows:
  - the per-account setting "Limit IMAP folders to contain no more than this
    many messages" (`maxFolderSize`);
  - the per-label "Show in IMAP" switch.

  A client that wants the full local copy gets a partial one without any
  error, and SYNC-01 then turns that gap into deletions.
- **Evidence.**
  - [V] Google's "Add Gmail to another email client" page documents the
    folder size limit, and advises 10,000 messages or fewer when clients
    struggle
    ([support 7126229](https://support.google.com/mail/answer/7126229)).
  - [V] `maxFolderSize`, "An optional limit on the number of messages that
    an IMAP folder may contain"
    ([ImapSettings](https://developers.google.com/workspace/gmail/api/reference/rest/v1/ImapSettings)).
  - [I] The "Show in IMAP" switch per label is documented only by third
    parties: no current Google page was found.
- **Consequence.** The backup, the search and the assistant all miss old
  mail, silently.
- **Rule.**
  - At setup and daily, read `maxFolderSize`.
  - Compare the labels listed by the API with the folders listed by IMAP.
  - If either hides mail, tell the user in plain words, with what to change
    in Gmail's settings. Never treat the hidden part as deleted.
- **Test.** (fake, Gmail mode: `maxFolderSize=1000`, All Mail holds 5,000
  messages, and a label is hidden from IMAP) Assert:
  - the account shows a warning naming both causes;
  - there are no tombstones.

### SYNC-31: Changes from the phone missed: CONDSTORE without QRESYNC, and expunges

- **What happens.**
  - `FETCH … (CHANGEDSINCE m)` reports flag changes since mod-sequence m,
    but not expunges. Only QRESYNC's `VANISHED` reports those.
  - A client that relies on CHANGEDSINCE alone keeps showing messages the
    phone deleted or archived.
  - Some servers' CONDSTORE has bugs.
  - Gmail is believed not to offer QRESYNC.
- **Evidence.**
  - [V] RFC 7162 §3.2.5, §3.2.10: QRESYNC adds `VANISHED (EARLIER)` and
    replaces EXPUNGE once enabled. §6: disconnected clients "SHOULD use
    QRESYNC".
  - [V] Thunderbird ships CONDSTORE turned off, "in case client or server
    has bugs in condstore implementation"
    ([mailnews.js L584-L585](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/mailnews.js#L584-L585)).
    When CONDSTORE is on, after a CHANGEDSINCE fetch it compares message
    counts to detect "some other client may have done an expunge", and falls
    back to a full flag fetch. One comment admits an infinite loop seen in
    the field
    ([nsImapProtocol.cpp L4346-L4380](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapProtocol.cpp#L4346-L4380)).
  - [V] Thunderbird
    [bug 1123094](https://bugzilla.mozilla.org/show_bug.cgi?id=1123094) and
    [bug 1124569](https://bugzilla.mozilla.org/show_bug.cgi?id=1124569)
    (Gmail): with CONDSTORE, EXPUNGEs from another client are ignored, and
    deleted mail stays in the list.
  - [I] Gmail's capability list (no QRESYNC, no NOTIFY): no primary Google
    page lists it. To check on a real account.
- **Consequence.** Mail the phone archived still shows in our inbox, so it
  gets triaged twice. Or mail read on the phone shows as unread, and is
  notified again.
- **Rule.**
  - With QRESYNC: `ENABLE QRESYNC` and `SELECT … (QRESYNC (uidvalidity
    modseq known-uids))`.
  - Without it, which is Gmail's case: in each sync of a folder,
    `UID FETCH 1:* (FLAGS) (CHANGEDSINCE m)` for changes, plus a UID
    enumeration (`UID SEARCH ALL`, ESEARCH when offered) compared with the
    stored UIDs for expunges.
  - On Gmail, run that on All Mail and INBOX only; labels come from
    `X-GM-LABELS`, see SYNC-32. Or use the API's history, which reports
    everything.
  - A server whose CONDSTORE misbehaves goes on a list, and is synced
    without it.
- **Test.** (dovecot, then fake in Gmail mode without QRESYNC) Another
  client expunges 3 messages and flags 2. Assert that after one sync, the
  store matches the server, by comparing the full UID and flag sets.

### SYNC-32: Gmail label changes not seen

- **What happens.** The phone adds or removes a label, or archives (removes
  `\Inbox`). Over IMAP this shows only as an EXPUNGE in one folder and a new
  UID in another, or as a change of `X-GM-LABELS` on the All Mail UID. A
  client that reads labels only when it first fetches a message never sees
  later changes.
- **Evidence.**
  - [V] Thunderbird
    [bug 798667](https://bugzilla.mozilla.org/show_bug.cgi?id=798667):
    X-GM-LABELS is read only at the first header fetch, so later label
    changes are never seen. The bug proposes fetching labels together with
    FLAGS.
  - [V] Google: X-GM-LABELS can be fetched and stored. System labels appear
    as `\Inbox`, `\Sent` and so on, and `Important` without a backslash
    ([IMAP extensions](https://developers.google.com/gmail/imap/imap-extensions)).
  - [I] Whether a label change bumps the message's MODSEQ on Gmail, which
    would let `CHANGEDSINCE` catch label changes on All Mail: to check.
- **Consequence.** Archived mail stays in our inbox, and "later" labels are
  out of date.
- **Rule.**
  - On Gmail, label state is read from All Mail:
    `UID FETCH 1:* (FLAGS X-GM-LABELS) (CHANGEDSINCE m)`, if label changes
    bump MODSEQ.
  - Otherwise use a periodic full label fetch, which is cheap: one line per
    message.
  - Or use the API's history (`labelAdded`/`labelRemoved`).
  - INBOX is not trusted as a separate folder: membership comes from
    `\Inbox` in the label set.
- **Test.** (fake, Gmail mode) The phone removes `\Inbox` from 4 messages
  and adds `Later` to 2. Assert that after one sync, the local labels equal
  the server's for all 6.

### SYNC-33: A checkpoint saved before its data, and history that expires

- **What happens.** The client saves the new HIGHESTMODSEQ, UIDNEXT or
  historyId, and then crashes before applying the changes. The changes are
  never fetched again. Or the stored historyId is too old (history is kept
  for about a week, sometimes only hours), so `history.list` answers 404,
  and the client either loops or treats the 404 as "nothing changed".
- **Evidence.**
  - [V] Gmail API: history is "typically valid for at least a week, but in
    some rare circumstances may be valid for only a few hours". On 404, do a
    full sync. Store the response's `historyId` once there is no
    `nextPageToken`. History IDs are "not contiguous"
    ([history.list](https://developers.google.com/gmail/api/reference/rest/v1/users.history/list),
    [sync guide](https://developers.google.com/gmail/api/guides/sync)).
  - [V] lieer falls back to a full pull on a 404
    ([gmailieer.py L678-L681](https://github.com/gauteh/lieer/blob/bea135a7a9e2bff36282a92854fe930f71ef781a/lieer/gmailieer.py#L678-L681)).
    It also fixed an infinite request of an empty page by always following
    the page token
    ([remote.py L264-L266](https://github.com/gauteh/lieer/blob/bea135a7a9e2bff36282a92854fe930f71ef781a/lieer/remote.py#L264-L266)).
  - [V] lieer [#301](https://github.com/gauteh/lieer/issues/301) (open) and
    #203: a loop of "historyId is too old, full sync", because the state
    went back to the bad historyId after each full sync.
  - [V] RFC 7162 §3.1.2.1 and §6: forget HIGHESTMODSEQ when UIDVALIDITY
    changes, and update it whenever the server sends one.
- **Consequence.** Changes missed for good (the phone's archive never
  reaches us), or an endless loop of full syncs that eats the bandwidth
  budget.
- **Rule.**
  - A checkpoint is written in the same database transaction as the changes
    it covers, never before.
  - A full resync is an explicit state with its own checkpoint (SYNC-40),
    and on success it writes the new historyId atomically.
  - A 404 on history means a full resync, and is logged as such. It is never
    "no changes".
  - Every paginated loop has a progress check: a page token that repeats
    stops the loop.
- **Tests.**
  - (fake API) Kill the engine between fetching a history page and applying
    it. Restart. Assert that the changes are applied once.
  - (fake API) The history answers 404. Assert one full resync, then partial
    syncs again (no loop), with the new historyId stored.

### SYNC-34: Conversations and messages: the phone acts on threads

- **What happens.** The Gmail app and the web interface archive, mark read
  and label whole conversations. IMAP acts per message. If our triage
  archives only the selected message of a conversation, the phone still
  shows the conversation in the inbox (other messages keep `\Inbox`). A new
  reply to an archived conversation brings it back into the inbox.
- **Evidence.**
  - [I] The conversation-level behaviour of the Gmail interface is common
    knowledge, but was not verified at a Google page during this research.
  - [V] The Gmail API has `threads.modify` (its quota costs are listed on
    the [quota page](https://developers.google.com/gmail/api/reference/quota)).
  - [V] `X-GM-THRID` is the thread ID shared by the messages of a thread
    ([IMAP extensions](https://developers.google.com/gmail/imap/imap-extensions)).
- **Consequence.** Triage does not "stick" on the phone. Mail the user
  thought done reappears.
- **Rule.**
  - On Gmail, triage actions (archive, mark read, label, "later") apply to
    every message of the thread that carries the affected label, by
    `X-GM-THRID`, as the phone does.
  - The interface shows conversations.
  - An incoming message in an archived thread is treated as new inbox mail,
    as Gmail does: no local rule keeps it out.
- **Test.** (fake, Gmail mode) A thread of 3 messages, all in INBOX. Archive
  it from the client. Assert that all 3 lose `\Inbox`. Then a 4th message
  arrives in the thread: assert that the thread is back in the inbox
  locally, with only the 4th message carrying `\Inbox`.

### SYNC-35: "Later" has no server-side snooze

- **What happens.** Gmail's native snooze cannot be reached through any
  API. A "later" made of a label plus our own reminder only brings the mail
  back when our client is running. The phone sees a label, not a snooze.
- **Evidence.**
  - [V] lieer [#291](https://github.com/gauteh/lieer/issues/291): snooze is
    not exposed by the Gmail API (it cites Google issue tracker 109952618).
- **Consequence.** A "later" mail never comes back if the computer is off
  on the day. Or it comes back twice, if two instances (two computers) run
  the reminder.
- **Rule.**
  - "Later" is stored on the server, so it survives a reinstall and is
    shared between computers:
    - a label (for example `Later`), which removes `\Inbox`;
    - the due time, in a place the server keeps. Where exactly is a design
      choice: a label name with the date, a small draft, or local only.
  - On the due time, the client re-adds `\Inbox` and removes the label. The
    operation is idempotent: if `\Inbox` is already there, it does nothing.
  - On startup, it catches up on reminders that are overdue.
  - The interface tells the user that "later" comes back only when the
    computer is on.
- **Test.** (fake, Gmail mode) Snooze until T. Stop the client before T and
  start it at T+2h. Assert that the message is back in INBOX once, and that
  two clients started together produce one `+X-GM-LABELS (\Inbox)` effect
  and no flapping.

---

## 5. Conflicts with another client

### SYNC-40: Lost updates from writing a whole state

- **What happens.** The client sends a message's whole flag or label set
  (`STORE FLAGS (…)`, or a push of "local labels" as replacement). That
  overwrites whatever the phone changed in the meantime: the phone starred
  a message, our "mark read" replaced the flag set, and the star is gone.
- **Evidence.**
  - [V] RFC 4549 §4.2.3: use `+FLAGS.SILENT`/`-FLAGS.SILENT`. The `FLAGS`
    form "MUST NOT be used", because it overwrites other clients' changes.
  - [V] RFC 7162 §3.1.3: with `UNCHANGEDSINCE`, a STORE on a message that
    changed "MUST NOT be performed", the server returns `[MODIFIED …]`, and
    the client "SHOULD retry".
  - [V] lieer computes a label diff, but before pushing it checks the
    message's historyId. If the remote changed after the last pull, it does
    not push, and the next pull wins
    ([remote.py L674-L683](https://github.com/gauteh/lieer/blob/bea135a7a9e2bff36282a92854fe930f71ef781a/lieer/remote.py#L674-L683);
    issues [#290](https://github.com/gauteh/lieer/issues/290),
    [#112](https://github.com/gauteh/lieer/issues/112)).
  - [V] aerc applies labels on Gmail with `+X-GM-LABELS`/`-X-GM-LABELS`
    ([flags.go L170-L178](https://github.com/rjarry/aerc/blob/9313f0f0a413ba2a00f219a2de753c3d803eedaf/worker/imap/flags.go#L170-L178)).
  - [V] lieer [#297](https://github.com/gauteh/lieer/issues/297): a resumed
    pull plus a push re-added INBOX to about 200 messages that Gmail filters
    had kept out of the inbox.
- **Consequence.** The phone's changes are silently undone. Mail is
  re-inboxed, or a star lost.
- **Rule.**
  - Every change is a delta: add or remove one flag or label, recorded as
    the user's intent ("mark read"), not as a state.
  - Where `UNCHANGEDSINCE` is offered, it is used. On `[MODIFIED]`, the
    client re-reads the message and re-applies the delta only if it still
    makes sense: the intent wins on the field it touches, and the server
    wins on all others.
  - The client never pushes state derived from a possibly stale local copy.
- **Test.** (fake) Local: "mark read" queued offline on message M. Server
  meanwhile: the phone adds `\Flagged` and a label to M. Reconnect. Assert
  that M is `\Seen`, `\Flagged`, and still carries the label.

### SYNC-41: Offline actions chained on the same message

- **What happens.** Offline, the user archives a message, then labels it,
  then moves it again. Replaying each action against the UID known at the
  time it was recorded fails: after the first move the UID is different.
  Only the first action applies, or the wrong one does.
- **Evidence.**
  - [V] Thunderbird
    [bug 567716](https://bugzilla.mozilla.org/show_bug.cgi?id=567716)
    (Gmail): of several offline moves, only the first was played back, and
    the message was lost from its final folder.
  - [V] RFC 4549 §3: replay the actions in their order. §5: never send
    temporary (fake) UIDs to the server.
  - [V] Thunderbird
    [bug 2063253](https://bugzilla.mozilla.org/show_bug.cgi?id=2063253):
    interleaved moves duplicate messages (see SYNC-14).
- **Consequence.** Lost or duplicated mail; the wrong final state.
- **Rule.**
  - Intents target the stable identity (X-GM-MSGID, or a local ID resolved
    to a UID at replay time), never a UID recorded earlier.
  - Before replay, the queue is coalesced per message: archive then
    unarchive cancels out, and moves compose into one move to the final
    place.
  - Replay is ordered per message and can run in parallel across messages.
- **Test.** (fake, no MOVE, Gmail mode and plain mode) Offline: archive M,
  label it `X`, move it to `Y`, mark it unread. Reconnect. Assert:
  - one final state (in `Y`, with `X`, unread, not in INBOX);
  - no duplicate;
  - at most one copy operation.

---

## 6. Scale, limits and throttling

### SYNC-50: The initial sync of 100k+ messages, and resuming it

- **What happens.** A full local copy of a large Gmail account is tens of
  GB. Gmail allows 2,500 MB a day of IMAP download. Going over it suspends
  the account for 1 to 24 hours, on the phone too. A naive client downloads
  in mailbox order, restarts from zero after a crash, or downloads the same
  message once per label.
- **Evidence.**
  - [V] Google's bandwidth limits: IMAP download 2,500 MB a day, upload
    500 MB a day. They "may change without notice". Going over gives a
    suspension that "typically lasts for 1 hour, but can last up to 24
    hours"
    ([Gmail bandwidth limits](https://knowledge.workspace.google.com/admin/gmail/gmail-bandwidth-limits)).
  - [V] Thunderbird
    [bug 806760](https://bugzilla.mozilla.org/show_bug.cgi?id=806760)
    (FIXED, 108 comments) and
    [bug 805830](https://bugzilla.mozilla.org/show_bug.cgi?id=805830):
    Thunderbird 16 re-downloaded messages without end, so Gmail locked
    accounts for 24 hours ("account exceeded command or bandwidth limits").
  - [V] lieer [#11](https://github.com/gauteh/lieer/issues/11): an initial
    pull of about 557k messages is throttled, and cancelling it means the
    whole list must be fetched again. #233: the initial pull never
    completes. #240: about 425k messages take hours of metadata on each full
    sync.
  - [V] isync mentions limiting pipelining because "GMail may require this
    if you have a very fast connection"
    ([mbsync.1.in L483-L488](https://sourceforge.net/p/isync/isync/ci/42cfa1adbad64b71c846a12d8e26957769c6ced0/tree/src/mbsync.1.in#l483)).
- **Consequence.**
  - The account is locked, the phone included.
  - Days of sync that start over.
  - Search and the assistant are useless meanwhile.
- **Rule.**
  - The initial sync is a resumable state machine with checkpoints per
    folder and per UID range, committed with the data (SYNC-33).
  - Order:
    1. the headers and labels of everything (small);
    2. bodies of the last 30 days;
    3. older bodies, newest first.

    Search works on headers from the first hour.
  - Bodies are fetched once per `X-GM-MSGID`, from All Mail.
  - A per-account download budget, kept in a persistent ledger, stays below
    Google's limit with a margin (for example 2,000 MB a day). The interface
    says "full copy in about N days".
  - Use `COMPRESS=DEFLATE` when offered (RFC 4978); it saves bandwidth, but
    [I] whether Gmail counts compressed or uncompressed bytes against the
    limit is unknown.
  - If the server says it is limited, stop the whole account until the
    window passes, never retry in a tight loop.
- **Tests.**
  - (fake) 100,000 small messages, a download budget of 10 MB. Assert that
    the sync stops at the budget, and resumes after the window without
    fetching anything twice.
  - Kill the engine at random points 20 times. Assert that the total bytes
    fetched are at most 1.05 times the mailbox size.

### SYNC-51: Connection limits, and stale connections

- **What happens.** Gmail allows 15 IMAP clients at a time per account,
  shared with the phone and any other device. One IDLE connection per
  folder, plus fetch workers, plus connections left behind after a network
  change, reach the limit. The error is "Too many simultaneous
  connections". Then the phone stops syncing too.
- **Evidence.**
  - [V] Google: "You can add Gmail to up to 15 email clients at a time per
    account", and the error "Too many simultaneous connections"
    ([support 7126229](https://support.google.com/mail/answer/7126229)).
  - [V] Thunderbird
    [bug 2064062](https://bugzilla.mozilla.org/show_bug.cgi?id=2064062)
    (2026): after switching networks (Wi-Fi, cellular, Wi-Fi), stale
    connections led to that error.
  - [V] Thunderbird bug 806760 (above): Google support blamed its 10
    connections.
  - [V] offlineimap
    [#56](https://github.com/OfflineIMAP/offlineimap/issues/56): hangs after
    suspend and resume, on dead TCP connections.
- **Consequence.** Sync stops on every device. The account may be locked.
- **Rule.**
  - At most 3 connections per Gmail account: one IDLE on INBOX, one for
    commands, and one for bulk fetch during the initial sync.
  - On a network change or resume from suspend, close every connection
    (the socket, not `LOGOUT` on a dead link) before opening new ones.
  - On "Too many simultaneous connections", back off and use one
    connection.
- **Test.** (fake, limit 4 connections per account) Run the initial sync,
  then simulate 3 network changes. Assert that the server never saw more
  than 3 connections from us, and that no connection is left open after a
  change.

### SYNC-52: Throttling and errors that mean "retry later"

- **What happens.** The server answers `NO [UNAVAILABLE]`, `[LIMIT]` or
  `[OVERQUOTA]`, Gmail's limit messages, or HTTP 403/429 on the API. A
  client that retries at once makes the throttling worse. A client that
  treats every NO the same drops actions (SYNC-05).
- **Evidence.**
  - [V] RFC 5530: UNAVAILABLE and INUSE are temporary, so retry later;
    AUTHENTICATIONFAILED, EXPIRED, CANNOT and CONTACTADMIN mean retrying is
    pointless; OVERQUOTA and LIMIT come without retry guidance.
  - [V] Gmail API quotas: 6,000 units a minute per user per project
    (messages.get costs 20, or 60 in raw form; history.list 2;
    batchModify 50, with up to 1,000 IDs). On errors, Google asks for
    truncated exponential backoff with jitter. A batch holds at most 100
    calls, and no more than 50 is recommended
    ([quota](https://developers.google.com/gmail/api/reference/quota),
    [batch](https://developers.google.com/gmail/api/guides/batch),
    [batchModify](https://developers.google.com/gmail/api/reference/rest/v1/users.messages/batchModify)).
  - [V] lieer doubles its delay on 403 or 429 and halves it after each
    batch that succeeds; it starts with batches of 50
    ([remote.py L105-L110, L380-L436](https://github.com/gauteh/lieer/blob/bea135a7a9e2bff36282a92854fe930f71ef781a/lieer/remote.py#L380-L436)).
  - [V] lieer [#232](https://github.com/gauteh/lieer/issues/232): an
    undocumented per-user limit of about 15k `messages.get` a minute is
    hit during the initial sync.
- **Consequence.** Locked accounts, actions dropped, or a sync that crawls.
- **Rule.**
  - Every error is classified into an enum (`Retry(after)`, `Reauth`,
    `UserAction(message)`, `Moot`, `Bug`) from the response code, the
    status and the text.
  - Backoff is exponential with jitter, measured on the monotonic clock,
    and per account, so one throttled account never slows another.
  - Batch triage uses one `UID STORE` with a UID set, or one `batchModify`.
    It never sends ten commands, and never one per message.
- **Test.** (fake) The server answers `NO [UNAVAILABLE]` to 3 commands in a
  row, then OK. Assert that the delays grow, that the intent succeeds, and
  that a second account, unaffected, keeps syncing meanwhile.

---

## 7. Connections and push

### SYNC-60: IDLE dies silently, and sessions are cut

- **What happens.**
  - A NAT or a firewall drops an idle TCP connection without telling either
    side. The client waits in IDLE forever and gets no new mail.
  - Servers end IDLE after about 30 minutes.
  - Gmail ends IMAP sessions after about 24 hours.
  - With OAuth, Gmail closes the session when the access token expires,
    usually after an hour.
- **Evidence.**
  - [V] RFC 2177: the client should "re-issue it at least every 29
    minutes". RFC 3501 §5.4: the autologout timer "MUST be at least 30
    minutes".
  - [V] go-imap restarts IDLE every 28 minutes
    ([idle.go L9, L19-L20](https://github.com/emersion/go-imap/blob/99eeae5b37d84f322b5f7b9b42bd95c92a0eaab1/imapclient/idle.go#L9-L20)).
  - [V] Thunderbird sets TCP keepalive on its IMAP sockets, and has a
    100-second read and write timeout (`mailnews.tcptimeout`,
    [mailnews.js L120](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/mailnews.js#L120)).
  - [V] Google: IMAP sessions last at most about 24 hours, and an OAuth
    session about as long as the token. The client then reconnects
    ([imap-smtp](https://developers.google.com/gmail/imap/imap-smtp)).
- **Consequence.** No notifications for hours, the user misses important
  mail, and the phone is ahead.
- **Rule.**
  - IDLE is restarted every 25 minutes.
  - TCP keepalive is on.
  - A periodic `NOOP` heartbeat runs on the command connection. If there is
    no answer within a timeout, the connection is dead: reconnect, and run a
    catch-up sync (SYNC-31) before trusting IDLE again.
  - Reconnecting is a normal path, tested, and never an error shown to the
    user unless it lasts.
  - The access token is refreshed before it expires, using the monotonic
    clock with a margin.
- **Test.** (fake) Freeze the IDLE connection: the server stops answering
  without closing. Deliver a new message. Assert that the client detects the
  dead link within the heartbeat timeout, reconnects, and shows the message.
  A second scenario: the server closes the session at a token's expiry, and
  the client must resume without any visible error.

### SYNC-61: Watching more than one mailbox

- **What happens.** IDLE watches only the selected mailbox. Changes in other
  folders (Sent from the phone, Drafts, labels) are not reported. NOTIFY
  (RFC 5465) solves this, but is rarely offered: [I] Gmail is believed not
  to offer it.
- **Evidence.**
  - [V] RFC 2177: during IDLE, the server reports changes to the selected
    mailbox only.
  - [V] RFC 5465: NOTIFY reports events in other mailboxes, and may stop
    with `NOTIFICATIONOVERFLOW`.
  - [V] Gmail API push: `watch` must be renewed "at least once every 7
    days", sends at most one notification a second per user, and
    notifications "might be delayed or dropped", so periodic `history.list`
    is still needed ([push](https://developers.google.com/gmail/api/guides/push)).
    [I] Push goes through Google Cloud Pub/Sub, which a desktop client can
    only consume through a pull subscription in a Cloud project.
- **Consequence.** A draft edited on the phone, or a label change, appears
  late. The conflicts in SYNC-13 become more likely.
- **Rule.**
  - On Gmail: IDLE on INBOX for new mail, plus a periodic light sync of All
    Mail (labels and flags since the last MODSEQ, or `history.list`) every
    1–5 minutes while the app is in the foreground.
  - Opening the composer on an existing draft triggers an immediate check
    of that draft.
  - Elsewhere, use NOTIFY when offered, else IDLE on INBOX plus polling.
- **Test.** (fake, Gmail mode) The phone edits a draft while the client
  idles on INBOX. Assert that the change is seen within the poll interval,
  and at once when the draft is opened.

---

## 8. Authentication

### SYNC-70: Tokens expire or are revoked in the middle of work

- **What happens.**
  - The access token expires during a sync or a draft save.
  - The refresh token is revoked: the password changed (for Gmail scopes),
    it went 6 months unused, the user revoked it, an admin policy, more than
    100 tokens for one client ID (the oldest goes silently), or 7 days in a
    Google project still in "Testing".
  - The client then loops on failed logins, or drops the work in progress.
- **Evidence.**
  - [V] Google's OAuth documentation lists these causes of refresh-token
    expiry, including the 7 days for "Testing" projects with external users
    and the 100-token limit
    ([oauth2, refresh token expiration](https://developers.google.com/identity/protocols/oauth2)).
  - [V] XOAUTH2: on failure, the server sends a base64 JSON challenge
    (`{"status":"401",…}`). The client must answer with an empty response,
    and then gets `NO`, or `535 5.7.1` on SMTP
    ([xoauth2-protocol](https://developers.google.com/gmail/imap/xoauth2-protocol)).
  - [V] Geary [#545](https://gitlab.gnome.org/GNOME/geary/-/issues/545):
    an expired credential made the draft disappear.
  - [V] Thunderbird's SMTP client retries an OAuth failure with a new access
    token, since "A new password can't help with OAuth2"
    ([SmtpClient.sys.mjs L962](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/compose/src/SmtpClient.sys.mjs#L962)).
- **Consequence.** Lost drafts, a stuck outbox, a locked account (repeated
  failed logins), or the user nagged in a loop.
- **Rule.**
  - On an authentication failure:
    1. refresh the access token once;
    2. if the refresh fails with `invalid_grant`, the account goes to
       `NeedsSignIn`;
    3. all network work for that account stops;
    4. local work goes on: drafts are saved locally, the outbox keeps its
       mail;
    5. a single clear prompt is shown.
  - Never retry a login in a loop.
  - Tokens live in the system keyring, one entry per account, never in a
    config file.
- **Test.** (fake OAuth and IMAP) Revoke the refresh token during an
  initial sync while a draft is being edited. Assert:
  - one refresh attempt;
  - the state is `NeedsSignIn`;
  - the draft is on disk;
  - no further login attempts are made until the user signs in;
  - after signing in, the sync resumes from its checkpoint.

### SYNC-71: What Google and Microsoft accept in 2026

- **What happens.** Password authentication is gone, or going, at the big
  providers. A client built on passwords, or on an unverified OAuth project,
  stops working for its users.
- **Evidence.**
  - Google:
    - [V] Since March 14, 2025, IMAP, SMTP and POP no longer work with
      legacy passwords, "with the exception of app passwords"
      ([transition](https://knowledge.workspace.google.com/admin/sync/transition-from-less-secure-apps-to-oauth)).
      Workspace: since May 1, 2025, a username and password alone are not
      supported
      ([recommendations](https://knowledge.workspace.google.com/admin/sync/recommendations-for-setting-up-imap)).
    - [V] App passwords need 2-Step Verification, "aren't recommended", are
      unavailable on work and school accounts and with Advanced Protection,
      and are revoked by a password change
      ([support 185833](https://support.google.com/accounts/answer/185833)).
    - [V] The scope `https://mail.google.com/`, which IMAP and SMTP require,
      is Restricted
      ([scopes](https://developers.google.com/gmail/api/auth/scopes)).
    - [V] Restricted scopes need verification, except for personal use, for
      apps internal to a Workspace organization, and in development. A
      security assessment is needed "If you store or transmit restricted
      scope data on servers"
      ([restricted scope verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification)).
    - [V] Unverified apps: "a 100 new-user cap" over the project's lifetime
      ([support 13463817](https://support.google.com/cloud/answer/13463817)).
    - [V] Desktop apps use a loopback redirect, PKCE with S256, and are
      public clients that cannot keep secrets; the copy-and-paste flow is
      gone
      ([native-app](https://developers.google.com/identity/protocols/oauth2/native-app);
      [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252.html) §7.3, §8.1,
      §8.12).
  - Microsoft:
    - [V] Exchange Online: basic authentication for IMAP and POP has been
      disabled since October 1, 2022
      ([deprecation](https://learn.microsoft.com/en-us/exchange/clients-and-mobile-in-exchange-online/deprecation-of-basic-authentication-exchange-online)).
    - [V] SMTP AUTH with basic authentication is disabled by default for
      existing tenants at the end of December 2026; admins can re-enable it
      until a final date to be announced in the second half of 2027
      ([Exchange blog, 27 January 2026](https://techcommunity.microsoft.com/blog/exchange/updated-exchange-online-smtp-auth-basic-authentication-deprecation-timeline/4489835)).
    - [V] Outlook.com and Hotmail: basic authentication has been unavailable
      since September 16, 2024
      ([Microsoft support](https://support.microsoft.com/en-us/topic/c5d65390-9676-4763-b41f-d7986499a90d)).
- **Consequence.** A distributable client needs a verified Google project
  (the restricted scope) and a registered Microsoft app. Until then it works
  only for a few users (100 for life) or with app passwords.
- **Rule.**
  - OAuth 2.0 with PKCE through the system browser and a loopback redirect.
    Never an embedded webview, and never a password field for Google or
    Microsoft.
  - SASL `XOAUTH2`, and `OAUTHBEARER` where it is advertised.
  - App passwords are offered only as a fallback for other providers, or
    on request.
  - Workspace admins can restrict which OAuth clients are allowed: an
    `admin_policy_enforced` error is explained in plain words.
  - Verification is a project milestone, not an afterthought (see the open
    questions).
- **Test.** (fake OAuth) A complete loopback flow with PKCE: the code
  verifier is checked, the redirect works on a random port, and a request
  without a verifier is rejected. `admin_policy_enforced` maps to a clear
  account state.

---

## 9. Names, encodings, threading, time and quotas

### SYNC-80: Folder names: localized, encoded, and nested

- **What happens.**
  - Gmail's system folders are called `[Gmail]/…`, or `[Google Mail]/…` in
    some countries, and their names are localized.
  - Folder names travel in modified UTF-7 unless `UTF8=ACCEPT` is enabled.
  - Label names contain `/` (Gmail's nesting) and other characters that are
    awkward on a file system.
  - Labels unknown to the client appear.

  A client that finds Sent, Trash or Drafts by name gets the wrong folder:
  "delete" goes to a folder that is not Trash, and "save to Sent" creates a
  new folder.
- **Evidence.**
  - [V] Google: system labels live under "[Gmail]" or "[GoogleMail]", and
    SPECIAL-USE attributes are always present: `\All`, `\Sent`, `\Junk`,
    `\Flagged`, `\Drafts`, `\Trash`, and the Gmail-only `\Important`
    ([IMAP extensions](https://developers.google.com/gmail/imap/imap-extensions)).
  - [V] Thunderbird: "GMail gives us a localized name for the inbox but
    doesn't let us select that localized name", so it forces `INBOX`
    ([nsImapIncomingServer.cpp L1189-L1192](https://github.com/mozilla/releases-comm-central/blob/8a2369aeffe02957ef32ab7c160279208b03e68d/mailnews/imap/src/nsImapIncomingServer.cpp#L1189-L1192)).
  - [V] aerc encodes labels in UTF-7 before `STORE X-GM-LABELS`
    ([flags.go L180-L187](https://github.com/rjarry/aerc/blob/9313f0f0a413ba2a00f219a2de753c3d803eedaf/worker/imap/flags.go#L180-L187)).
    Google's page says "UTF-7", not "modified UTF-7": [I] to check with a
    non-ASCII label.
  - [V] Pimalaya URL-encodes Maildir folder names "to fix path collisions,
    for eg `[Gmail]/Sent`"
    ([CHANGELOG L840](https://github.com/pimalaya/core/blob/b3a9640a2b2e882f07655e711197b3dbd72ea176/email/CHANGELOG.md?plain=1#L840)).
  - [V] lieer stops when Gmail returns a label it has no record of
    ([remote.py L633-L637](https://github.com/gauteh/lieer/blob/bea135a7a9e2bff36282a92854fe930f71ef781a/lieer/remote.py#L633-L637),
    issue [#48](https://github.com/gauteh/lieer/issues/48)).
  - [V] RFC 6855: without `ENABLE UTF8=ACCEPT`, the server "MUST reject"
    an APPEND with 8-bit headers, and may hide messages that need SMTPUTF8.
- **Consequence.** The wrong folder is used for delete or Sent. Mail with
  UTF-8 headers is hidden. The sync crashes on a new label.
- **Rule.**
  - Roles come only from SPECIAL-USE (`\Sent`, `\Trash`, `\Drafts`, `\All`,
    `\Junk`), and are checked again at every LIST.
  - The interface shows names; the store keys folders by an ID, never by
    their name on disk.
  - `ENABLE UTF8=ACCEPT` when offered, with a modified UTF-7 codec
    otherwise.
  - A label unknown to the client is created locally from LIST, never an
    error.
  - Renaming a label means a renamed folder with a new UIDVALIDITY
    (SYNC-02), never "every message deleted and re-added".
- **Test.** (fake, Gmail mode in German: `[Google Mail]/Gesendet`, with
  labels `Projets/Été` and `a/b/c`) Assert that roles are found by
  attributes, that labels round-trip through STORE and FETCH, and that
  renaming `Projets/Été` produces no tombstones.

### SYNC-85: Gmail threads and RFC threading disagree

- **What happens.** Gmail groups messages into conversations by its own
  rules (`X-GM-THRID`). Local threading by `References` and `In-Reply-To`
  groups differently. A reply that lacks those headers, or changes the
  subject, lands in a new conversation on the phone.
- **Evidence.**
  - [V] `X-GM-THRID` ([IMAP extensions](https://developers.google.com/gmail/imap/imap-extensions)).
  - [V] Gmail API: for a message to join a thread it needs the `threadId`,
    `References` and `In-Reply-To` conformant to RFC 2822, and a matching
    `Subject`
    ([threads guide](https://developers.google.com/gmail/api/guides/threads)).
  - [V] aerc expands a selection to whole threads with X-GM-EXT-1
    ([fetch.go L51-L52](https://github.com/rjarry/aerc/blob/9313f0f0a413ba2a00f219a2de753c3d803eedaf/worker/imap/fetch.go#L51-L52)).
- **Consequence.** Conversations shown differently on the computer and the
  phone, and triage by thread (SYNC-34) acts on the wrong set.
- **Rule.**
  - On Gmail, conversations are `X-GM-THRID`. Elsewhere, use
    References-based threading (RFC 5256's REFERENCES algorithm, done
    locally).
  - Our replies always carry `In-Reply-To` and `References`, and keep the
    subject (with "Re:").
- **Test.** (fake, Gmail mode) Three messages whose References chain them,
  but which the server puts in two X-GM-THRIDs. Assert two conversations.
  A reply sent by the client carries the right headers, and the fake API
  places it in the original thread.

### SYNC-90: Dates, time zones and the clock

- **What happens.**
  - `INTERNALDATE` (when the server got the message) and the `Date` header
    (set by the sender, sometimes wrong or missing) differ.
  - An APPEND without a date gets "now", so imported mail or re-uploaded
    drafts sort to the top.
  - "Later" due times cross daylight-saving changes.
  - Backoff and token expiry computed on the wall clock jump when the clock
    changes (NTP, suspend).
- **Evidence.**
  - [V] isync has a `CopyArrivalDate` option, and its NEWS records a fix
    for "CopyArrivalDate failing on some date strings" (NEWS, isync 1.4).
  - [I] The rest is standard practice. Our desktop's own rule is "monotonic
    time for everything except what the user reads".
- **Consequence.** Mail misordered, "later" firing an hour off, retries
  storming after a resume from suspend.
- **Rule.**
  - Sort by INTERNALDATE, and show the Date header.
  - APPEND always passes the original INTERNALDATE.
  - Due times are stored as an instant plus the user's zone, and computed
    in that zone.
  - Timeouts, backoff and refresh margins use the monotonic clock.
  - Received dates are parsed leniently, and stored with their source
    (header, internal, guessed).
- **Test.** (fake) Upload a draft and an imported message. Assert that
  INTERNALDATE is kept. Snooze across a DST change: assert that the mail
  returns at the local wall time chosen. Jump the wall clock by an hour
  during a backoff: assert that the retry time is unchanged.

### SYNC-95: Quotas and size limits

- **What happens.**
  - The account is full: APPEND (drafts, Sent copies) fails with
    `[OVERQUOTA]`, and incoming mail bounces at the sender.
  - A message bigger than the server accepts fails late, after its upload.
- **Evidence.**
  - [V] RFC 9051 §7.1 and RFC 5530 define `OVERQUOTA` and `LIMIT`.
  - [V] isync NEWS: "Improved error handling when attempting to store too
    big messages on f.ex. GMail". Its TODO notes APPENDLIMIT (RFC 7889),
    which "fastmail & gmail" advertise.
  - [I] Gmail's 25 MB attachment limit is widely documented, but was not
    opened during this research.
- **Consequence.** Drafts not saved on the server (the phone does not see
  them), unseen bounces of incoming mail, and failures after long uploads.
- **Rule.**
  - Read `QUOTA`/`STATUS` (or the API's profile) daily, and warn at 90%.
  - On `[OVERQUOTA]`, the draft stays local and pending, and the warning
    says why the phone does not see it.
  - Check the size against `APPENDLIMIT` and the SMTP `SIZE` before
    uploading or sending.
- **Test.** (fake) Quota full. Save a draft: assert that it is local,
  pending and flagged with the quota warning; free the quota and assert one
  upload. Send a message over `SIZE`: assert that it is refused before
  `DATA`, with a clear message.

---

## What the test bench must simulate

*2026-11-21: the roadmap chose existing tools over a fake of our own:
Dovecot for standard IMAP, a fault-injecting proxy (toxiproxy) for the
network, the Gmail test account for Gmail's behaviour, and a small
scripted responder only for a case nothing else reproduces. The list
below remains the checklist of what the bench must make testable.*

A fake IMAP, SMTP and Gmail API server, scriptable per test, in-process,
with no network. imap-next and imap-codec (MIT/Apache) can parse and emit
the protocol. A local Dovecot covers standard CONDSTORE/QRESYNC behaviour.
The fake must be able to do the following.

**IMAP core**
1. UIDs per mailbox, UIDVALIDITY, and UIDVALIDITY bumps that renumber the
   UIDs (keeping X-GM-MSGID in Gmail mode).
2. Untagged EXPUNGE at any allowed point (during UID commands and IDLE), in
   ascending, descending or random order.
3. CONDSTORE (MODSEQ, CHANGEDSINCE, UNCHANGEDSINCE and `[MODIFIED]`), with
   QRESYNC and VANISHED switchable on and off per test.
4. UIDPLUS (APPENDUID, COPYUID) switchable; MOVE switchable;
   `UID EXPUNGE`.
5. IDLE with a server-side end after a timeout, and SPECIAL-USE, ESEARCH,
   ENABLE, UTF8=ACCEPT and COMPRESS=DEFLATE advertised or not.
6. Response codes on demand: `NO [UNAVAILABLE]`, `[LIMIT]`, `[OVERQUOTA]`,
   `[TRYCREATE]`, `[ALREADYEXISTS]`, `[NONEXISTENT]`.
7. A second client acting concurrently (the "phone"): flags, labels,
   expunges, draft replacements, run from a script with timing.

**Faults**
1. Drop the connection before or after a command is executed, before its
   tagged response (for APPEND, COPY, MOVE, STORE, EXPUNGE).
2. Freeze a connection: it stays open and silent.
3. A maximum number of concurrent connections per account.
4. A download byte budget per window, with a lockout after it.
5. A slow command (seconds), to exercise in-flight states.

**Gmail mode**
1. A virtual `[Gmail]/All Mail`, with label folders as views; the same
   message has a UID per folder and one X-GM-MSGID.
2. X-GM-LABELS (FETCH, STORE + and −), X-GM-THRID, and an `X-GM-RAW`
   subset: `rfc822msgid:`, `in:`, `label:`.
3. Copy or move to Trash takes `\Inbox` away and keeps the user's labels
   (spike 6); a `\Deleted` plus
   EXPUNGE in a label folder removes the label only; in Trash or Spam it
   deletes.
4. `autoExpunge` on or off, `expungeBehavior` (archive, trash,
   deleteForever), and `maxFolderSize`.
5. Drafts: `\Deleted` is never auto-expunged in Drafts, and a "phone view"
   lists what the web and the app would show.
6. SMTP submission copies the message into Sent (`ServerSaves`).
7. Localized system folder names (`[Google Mail]`, German), and labels with
   `/` and non-ASCII characters.
8. "Too many simultaneous connections" past N connections.

**SMTP**
1. Replies on demand at each step (greeting, EHLO, AUTH, MAIL, RCPT,
   DATA, the final dot): 2xx, 4xx and 5xx, with enhanced codes.
2. A drop after the final dot, with the message queued or not.
3. SIZE, and the 100-recipient limit.

**Gmail API, if adopted**
1. `history.list` with paging, a 404 once the history is too old, and
   non-contiguous IDs.
2. Messages, threads, labels and drafts (stable draft ID, the message ID
   changing on update), plus `batchModify` and 403/429 rate limiting.

**OAuth**
1. Access-token expiry with the server closing the session, refresh, and
   `invalid_grant` (a revoked token).
2. `admin_policy_enforced`, and a loopback PKCE flow.

**Local**
1. A tmpfs that fills up.
2. SIGKILL of the engine at each journal step.
3. A truncated or corrupt state file.
4. Two engine instances started at once.

## Open questions only a real Gmail test account can answer

To answer on dedicated test accounts, one gmail.com and one Workspace, with
the Gmail app on a test phone. Never on the user's own accounts.

1. **The capabilities.** The exact CAPABILITY list before and after
   authentication on gmail.com and on Workspace: QRESYNC? NOTIFY? ESEARCH?
   COMPRESS? APPENDLIMIT and its value? OAUTHBEARER?
2. **MODSEQ and labels.** Does a label change (including `\Inbox` removed by
   the phone's archive) bump the message's MODSEQ on All Mail, so that
   `CHANGEDSINCE` there catches every label change? Does a change made on
   the phone become visible through IMAP within seconds?
3. **X-GM-MSGID stability.** Does it survive a move to Trash and back, a
   restore, and a UIDVALIDITY change? Can UIDVALIDITY change on a label
   rename (expected), and does it on a big account in practice?
4. **Drafts edited on the phone.** Does the Gmail app keep the Message-ID
   when it replaces a draft? Is X-GM-THRID kept? Is there any header that
   links the versions? This decides how reliably SYNC-13 can match
   versions.
5. **Sent copies.** With `smtp.gmail.com`, does the auto-copy to Sent keep
   our Message-ID, and how long until it shows through IMAP and the API?
   Through a Send-As alias with an external SMTP, is the copy still made? Is
   an APPENDed copy ever delivered (the himalaya #693 claim)?
6. **From rewriting.** What does Gmail do with a From address that is
   neither the account nor a verified alias: rewrite, reject, or send?
7. **Thread rules.** What exactly do the app and the web do when the user
   archives or marks read a conversation, and when a new reply arrives in
   an archived conversation? Do conversations split on subject changes?
   Which messages do the app's actions touch (those in the inbox only, or
   all)?
8. **Bandwidth.** Do COMPRESS=DEFLATE bytes count against the 2,500 MB a
   day, compressed or not? What does Gmail send when the limit is near and
   when it is hit (the exact response text, BYE or NO), and does the Gmail
   API's download share that budget?
9. **The connection limit.** Is the limit 15 connections, or 15 clients?
   Do IDLE connections count? What does the error look like?
10. **Hidden settings.** Can the per-label "Show in IMAP" setting be read
    through the API (as the labels' `labelListVisibility`, or another
    field)? What are the defaults of `autoExpunge` and `expungeBehavior` on
    new gmail.com and Workspace accounts in 2026?
11. **Delete in Drafts.** Is a draft deleted by `UID EXPUNGE` in
    `[Gmail]/Drafts` gone, or moved to Trash (Thunderbird bug 562748 says
    superseded drafts show up in Trash)?
12. **Snooze.** How do mail snoozed in the Gmail app (native snooze) look
    through IMAP and the API: which labels, does `\Inbox` go away, and does
    it come back? Our "later" must not fight the phone's own snooze.
13. **OAuth.** Does a desktop client that stores mail only on the user's
    machine need the CASA security assessment for the restricted scope, or
    only verification ("If you store or transmit restricted scope data on
    servers")? To ask Google during the verification process. How long does
    a Workspace session-control policy let a refresh token live?
    *The first part answered (2026-11-27,
    [opening.md](spec/opening.md) section 9.1): yes, every year; local
    desktop clients were asked for it.*

## A decision this catalogue puts to the maintainer

**IMAP or the Gmail API for Gmail accounts.** Both need the same restricted
scope, so they carry the same verification burden. The Gmail API answers
several pitfalls by construction:

- an account-wide change feed with labels (`history.list`: SYNC-31, SYNC-32,
  SYNC-61);
- stable draft IDs (SYNC-12, SYNC-13);
- `batchModify` of up to 1,000 messages (batch triage);
- a send whose result can be checked by ID.

It brings its own problems:

- per-minute quotas (SYNC-52);
- history expiry (SYNC-33);
- [I] an unclear share of the bandwidth budget;
- a second protocol to maintain beside IMAP, which other providers need
  anyway.

A middle path is IMAP for mail and bodies, with the API for history,
drafts and settings. To decide before the sync spec.
