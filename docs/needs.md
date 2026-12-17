# Needs and scenarios

Status: **draft, not approved.** Gathered with the maintainer on
2026-11-20 (Hocuspanda issue #656, three rounds). Every scenario below
becomes acceptance criteria; nothing is built before the mockups and the
spec that answer them are approved.

## 1. Who and what

One person, several mail accounts (work and personal on Gmail, and a
few accounts opened now and then), who lives in webmail tabs today and:

- no longer sees new mail quickly on the laptop, and gets no desktop
  notification (only the phone notifies);
- receives a flood of GitHub and GitLab notifications from AI agents,
  archives most of it unread, and fears missing the few that matter;
- triages in batches: about ten mails checked, then "read" or
  "archive";
- uses snooze (tomorrow, or months later for a booking), mark unread (a
  two-minute snooze), drafts kept over days;
- wants it beautiful, not a 2000s toolkit;
- does not use labels, and the calendar less and less;
- keeps the Gmail app on the phone (work and personal).

## 2. The five needs

| | Need | In his words |
|---|---|---|
| **B1** | Be told what matters, and only that | A tray icon with a blue dot for unread mail and a red dot for unread important mail is enough; a notification, if any, goes away by itself once he looks at his mail, so the bell keeps only the rest. Grouping automated mail to archive it at once is very handy. Labels such as "mentions you" or "review requested" are not needed in the client: they can be his assistant's messages |
| **B2** | "Later" at the right time | Tomorrow to handle it, or in six months when it is a booking (concert seat, hotel code); mark unread = a two-minute snooze |
| **B3** | Write in peace | A weekly report written over the week; a reply paused because interrupted or missing a fact |
| **B4** | Find again | A document by what it is, years later (an energy report from three years ago); a client back after eight years whose project he forgot. The client offers a simple search, like Gmail's; finding by meaning and summing up a story is his assistant's job, through MCP |
| **B5** | An assistant | His own assistant (the secretary, outside the client) triages, prepares replies he reviews and sends, remembers. The client gives it the means through MCP; it holds no intelligence itself |

## 3. Constraints

- **Accounts always apart.** No unified inbox; nothing mixes two
  accounts unless asked (search may offer "all accounts", explicitly).
- **The server is the truth; the phone sees everything.** Every state
  the client sets (read, archived, later, draft) is a real server state
  the Gmail app shows. Nothing exists only on the laptop, except the
  local copy itself.
- **A full local copy** of every account is wanted: it is the backup,
  the search index, and what his agents read through MCP when he allows it.
- **Free and open source.** Distributable, not tied to Hocuspanda (it
  integrates with it, it does not depend on it).
- **Gmail's web page stays the last resort**, always one click away.
- **No AI in the client** (decided 2026-11-21: "simple et beau, on
  donne la possibilité de faire"). It shows facts it can compute (headers,
  what the forge says, replies to his mails, his rules, dates in
  structured booking data, sent mails without reply) and never judges
  what a text means. Every gesture is offered to him by hand and to his
  agents through MCP: read, search, label, archive, read/unread, later,
  drafts. Agents never send and never delete. What an agent may read and
  do is set per account (S32, S33).
- **Safety before features** (section 6).

## 4. Scenarios

Each has a number used by the mockups' scenario switcher, the spec and
the tickets. "He" is the user; "the client" is this program.

### First use and accounts

- **S1. First setup.** He adds his work account. The client says what it
  will copy, where, how much space it will take, how long the first copy
  takes, and that it changes nothing on the server until he acts. The
  copy runs in the background and can be paused; he can use what has
  arrived already.
- **S2. A second account, kept apart.** He adds his personal account. It
  has its own name, colour and lists; no view mixes the two.
- **S3. A rarely used account.** An account opened now and then is added "on demand":
  copied, searchable, but it never notifies and has no place in the bar.
- **S4. A sign-in expires.** The token is refused. The client says which
  account, in plain words, and offers to sign in again; nothing queued is
  lost meanwhile.

- **S32. Manage an account.** He renames an account, changes its colour
  (the whole window follows), changes what it does (notifies, window only,
  on demand), reconnects it, and removes it. Removing never touches the
  server; he chooses whether the local copy stays, read-only, or is
  erased.
  Per account he also sets what agents may read (everything, everything
  but what is set apart, nothing) and do (read only; also prepare drafts;
  also archive, mark read, snooze). No setting lets an agent send or
  delete.
- **S33. Not for the agents.** A mail holds a password; another is under
  a non-disclosure agreement. A simple local check (patterns such as
  "mot de passe :", "confidentiel", "NDA", or a sender he names) sets
  them apart: agents reading through MCP see only their sender and date.
  When unsure, a mail is set apart. He can set any mail apart by hand.
  The rules still sort it.

- **S34. A new mail.** "New message" is always one click away, in every
  view, and on the keyboard (c, as in Gmail). It leaves from the account
  he is in, and says so. It is saved as a draft on the server as he
  types, so the phone sees it; closed, it stays in Drafts until he sends
  or deletes it.

### B1: what matters

The client says one thing about importance: a red dot. A mail is
important when a person (not an automated sender) writes to him directly
(he is in To), or when his assistant marked it through MCP (a label on
the server). His own "always/never important" rules were dropped
(2026-11-22: "complexité inutile, géré avec l'assistant"). Everything else is
ordinary mail. Rows carry no reason label; why something matters
("mentions you", "review requested", "the CI broke") is for his
assistant to say.

- **S5. A person writes to him.** A colleague writes to him directly.
  The mail has the red dot, the tray icon turns red, and one
  notification goes out. Once he looks at his mail (the client's window
  comes to the front, or he opens the notification), the client closes
  its own notifications (freedesktop `CloseNotification`): they leave
  the bubble stack and the bell, which keeps only other applications'
  notifications.
- **S6. Forge notifications.** GitHub requests his review; GitLab
  mentions him. They are ordinary mail: no notification, no label; they
  join their source's fold, and the tray dot is blue.
- **S7. Something breaks.** A CI failure or a failed deployment is
  ordinary mail, folded with its source. It becomes important only by
  his assistant's mark (here, a security alert
  the assistant flagged): then red dot and a notification.
- **S8. The activity, archived at once.** Forty automated mails arrive:
  no notification. They are grouped by source and counted ("12
  notifications from Sentry"; for a forge, a plain count by kind), and
  one gesture reads and archives a whole group. An important mail is
  never folded.
- **S9. A comment on his merge request.** An ordinary mail in its
  source's fold, opened with one click. If it matters, his assistant
  can mark it.
- **S10. Important or not.** In an important mail, one plain line says
  where the dot comes from ("writes to you directly", "marked by
  <agent>"). On a marked mail, "Pas important" removes the mark. No
  other explanation in the client, and no rules of his own (dropped
  2026-11-22).
- **S11. Quiet hours and focus.** Dropped (2026-11-25): the desktop's
  do-not-disturb does it for every application, keeping hocus-owl's
  notifications in its bell without a bubble; the tray dot still shows
  the state. Mail clients leave it to the desktop too.

### B2: later

- **S12. Tomorrow morning.** He snoozes a mail to tomorrow 9:00. It
  leaves the inbox on the laptop and on the phone, and comes back unread
  at 9:00, at the top, marked "back".
- **S13. In six months.** He snoozes a concert ticket to the day before
  the concert. It comes back that day, even if the laptop was off for
  weeks in between (it comes back at the next start at the latest, and
  says it is late).
- **S14. Two minutes.** He marks a mail unread to come back to it right
  after a call: it stays at the top, unread, with no other ceremony.
- **S15. Snoozed elsewhere.** He snoozed a mail with Gmail's own snooze
  (on the phone or in a browser). The client only sees it leave the
  inbox; it cannot tell why or from where, and does not pretend to. When
  Gmail puts it back, it is back here too, with no conflict. (How
  Gmail's snooze looks through IMAP is to be checked on a test account.)

### B3: writing

- **S16. The weekly report.** He starts a draft on Monday, adds to it
  every day, on the laptop and once on the phone, and sends it on Friday.
  No version is lost; no duplicate draft appears.
- **S17. A paused reply.** He starts a reply, is interrupted, and closes
  the window. The draft is kept, attached to its conversation, and the
  conversation shows "draft in progress".
- **S18. No completion.** No grey suggestion while typing (decided
  2026-11-22): either a real autocomplete later, which knows by itself
  what to suggest, or nothing. Not worth development time for a small
  gain.
- **S19. Attachments and replies.** He replies to all with a PDF; the
  recipients, the quoted text and the threading are right in Gmail and
  in Outlook on the other end.
- **S20. Sending safely.** He sends; the network drops. The mail is
  neither lost nor sent twice; he sees "waiting to send" and then "sent".
  For a few seconds after sending, he can undo.

### B4: finding again

- **S21. Search, simply.** One field at the top, like Gmail's: words,
  and `from:`, `to:`, `subject:`, `has:attachment`, `is:unread`,
  `before:`, `after:`. Results show in the list, newest first, grouped
  by year for old ones; Escape goes back to the inbox. It searches the
  current account, or all accounts when he picks it. "The energy report
  of the house" without knowing its words is a search by meaning: his
  assistant's, through MCP.
- **S22. A client back after eight years.** He searches the client's
  name: every mail of theirs and to them, by year, with attachments.
  The client stops there; what the project was, summed up, his
  assistant says through MCP. The MCP server offers the same search
  (same operators) and full reading, so the assistant can search by
  meaning and summarise on its side.
- **S23. Offline.** On a train, without network, search and reading work
  on everything copied.

### B5: agents through MCP

- **S24. An agent tidies for him.** His assistant, through MCP, archives
  four newsletters and snoozes a reminder to tomorrow. These are his own
  gestures, done by it: the window and the phone follow, and undo works
  the same. It can neither send nor delete.
- **S25. A draft prepared by an agent.** His assistant prepares a reply
  through MCP. It is an ordinary Gmail draft, attached to its
  conversation and marked "prepared by an agent". He reviews, edits and
  sends it himself; an agent has no send.
- **S26. Dropped (2026-11-22): "what am I waiting for?"** Nothing in a
  mail says a reply is expected; a rule would only guess. Useful
  follow-ups are the assistant's job, through MCP.

### Triage and safety

- **S27. The morning batch.** He selects ten mails and marks them read
  and archived in one gesture; the phone shows the same within seconds.
- **S28. Undo.** Right after a batch, he undoes it: all ten are back as
  they were.
- **S29. The phone acts at the same time.** He archives on the phone
  while the laptop marks the same conversation read. Both end up as he
  meant: archived and read; nothing comes back by mistake.
- **S30. A crash mid-sync.** The laptop loses power during the first
  copy or during a batch. At the next start the copy resumes, the batch
  is either done or not done, never half, and nothing is lost.
- **S31. A suspicious mail.** A phishing mail with a link whose text
  differs from its target and remote images: images stay off, the link's
  real target is shown, nothing is fetched until he asks. Two fixed,
  local checks, no AI: the account's own server's
  `Authentication-Results` (SPF/DKIM/DMARC) failing; a link whose text is
  itself an address or a domain and whose target's domain differs. The
  "suspect" label and the warning box show only when both hold (decided
  2026-11-22); one alone is a plain line of information in the mail.

## 5. Ideas to explore, not decided

- **A view of what is pending** rather than a list by date: what waits
  for him, what comes back, and the rest as a searchable memory. To be tried in the mockups beside a
  classic list.
- **Where "later" lives on the server**: a label (`Later/2026-12-03`?)
  the phone sees, and who brings it back when the laptop is off (the
  client at its next start; or a small script in the user's own Google
  account). The maintainer accepts a label.
- **The levels of what matters**: important (the red dot) or not.
  "Ce qui attend" shows Important, Tu attends, Revient, Replié, Le reste,
  without explanations. No "Urgent" level (decided 2026-11-21: too
  specific to a developer). Reason labels removed (2026-11-21): they are
  the assistant's messages.
- **Rules** (S10): dropped (2026-11-22): importance is "written to
  you directly" or the assistant's mark; anything finer is the
  assistant's job.
- **Notifications** (decided direction 2026-11-21): the client's
  presence in the desktop is a tray icon (StatusNotifierItem) with a dot,
  blue for unread, red for unread important, none when all is read; a
  notification only for important mail, closed by the client itself
  once he looks at his mail. Hocuspanda's side (an application's
  notifications that show but do not stay in the bell, or leave it when
  the application is opened, e.g. Slack) is a desktop feature, to be
  discussed in Hocuspanda.
- **The assistant is outside** (decided 2026-11-21): the client holds no
  model; the user's own assistant does triage, summaries and search by
  meaning through the MCP server.
- **Hocuspanda integration**: the bar's mail group, notifications with
  "Later" on them, agents over MCP; through public interfaces
  only.

## 6. Safety rules (non-negotiable)

1. **Read-only first.** The first layer copies and indexes; it changes
   nothing on any server.
2. **Only reversible actions** afterwards (read, unread, archive, label,
   later), each undoable right after (a few seconds, "Annuler" or z),
   and each kept in a local record with what was asked and what the
   server answered, for crash recovery and the offline queue. The record
   is not shown as a journal; the window says in place what waits.
3. **Never delete** on the server, never empty a folder. Two exceptions,
   both the user's own gestures, never an agent's: a draft he deletes
   (undoable for a few seconds), and moving mail to the Trash (decided
   2026-11-22: after a search, "Tout cocher" then "Corbeille" on a whole
   sender's mail), confirmed with the count when it is asked on
   conversations checked (the one open in the reader goes without the
   question, decided 2026-12-17, #241), undoable at once, recoverable
   from the Trash for 30 days. hocus-owl never empties the Trash.
   Reporting mail as spam is treated as the Trash (decided 2026-12-08,
   #223: Gmail deletes Spam after 30 days): the user's own gesture
   only, never an agent's, a journal record, undoable at once and with
   z, and "Pas un spam" brings it back for 30 days. hocus-owl never
   empties Spam ([spam.md](spec/spam.md)).
4. **Never send without an explicit gesture** of the user; agents
   prepare drafts, they never send.
5. **A test account before a real one** for every layer; every pitfall
   of the catalogues (pitfalls-sync.md, pitfalls-content.md) has a test
   before the feature that meets it ships.
6. **Remote content off by default** (images, fonts, tracking).

## 7. Open questions

- The project's name and GitHub repository.
- Providers beyond Gmail for the first version (any IMAP with an app
  password? Fastmail? Outlook needs OAuth only).
- How the user signs in: app password (works today, no review by
  Google), our own OAuth client (Google's yearly review), or GNOME Online
  Accounts where it exists.
- The UI technique (decided after the mockups).
- What the MCP server offers exactly (tools, how agents are named in
  the window, how a user grants an agent to an account).
