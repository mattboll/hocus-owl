# 0006 — Signing in: GNOME's accounts first, app passwords as the fallback, our own OAuth client before a public release

Date: 2026-11-21 · Status: **approved** by the maintainer (2026-11-21), after the spikes of Sprint 1

## Question

How does the client get the right to read and send mail for a Gmail
account (and, later, others), and where does it keep that right?

## What bears on it

- **Set up in the window, in plain words** (needs S1, S4): no terminal,
  no file to edit; an expired sign-in says which account and offers to
  sign in again, nothing queued is lost.
- **The client never sees a Google or Microsoft password** (mockup S1:
  "Courrier ne voit jamais ton mot de passe"); an app password is not the
  account's password.
- **No server of ours.** Everything happens on the user's computer.
- **Distributable**: one day, anyone installs it and signs in.
- **Secrets in the keyring**, never in a plain file when a keyring
  exists.
- **Gmail and Google Workspace first**: a Workspace's admin decides
  whether app passwords and which OAuth clients are allowed.

## Proposal

The first version offers three ways, in this order of preference, all in
the "Ajouter un compte" sheet:

1. **GNOME Online Accounts first** ("Se connecter avec Google"): the
   client asks GOA over D-Bus for an access token for the account's mail,
   and uses it with SASL XOAUTH2 on IMAP and SMTP. GOA's own Google
   client, already verified by Google, is used; we register nothing. When
   the account is not in GOA yet, the window offers to add it there
   (GNOME's own dialog). Chosen by the maintainer on 2026-11-21: an app
   password is too technical for a first sign-in.
2. **An app password, as the fallback** under "Autre méthode", for Gmail
   accounts with 2-Step Verification where GOA is absent, and for any
   other IMAP server: the window explains where to create it (a button
   opens Google's page), the user pastes it once.
3. **Our own OAuth client** (loopback redirect, PKCE S256, system
   browser, never an embedded web view; SYNC-71), **built but kept for**:
   - a Workspace account whose admin registers it as an *internal* app
     of the Workspace: internal apps are exempt from verification;
   - development and tests, as an *external* app in testing (refresh
     tokens then expire after 7 days, so not for daily use).
   Google's verification of the restricted scope is a milestone before
   any public release, not a first-version task.

Secrets (app passwords, refresh tokens) go to the Secret Service through
**oo7** (MIT), which also works inside Flatpak through the portal [?];
never
to a plain file while a keyring exists. Each account's secret is its own
item (principle 9).

Outlook and Microsoft 365 accounts are OAuth only and not in the first
version; they need an app registered with Microsoft, which comes with
the public release.

Confidence: medium. The path is safe and needs no verification now; its
weak point is that app passwords may be refused on a Workspace account
(see below), which a Workspace's admin can check in minutes.

## Why

- **Both IMAP and the Gmail API need the restricted scope**
  `https://mail.google.com/` (or `gmail.readonly` and friends, restricted
  too). A distributed OAuth client must pass Google's verification, and
  a security assessment "If you store or transmit restricted scope data
  on servers" (SYNC-71). We store data only on the user's computer; whether
  that spares the assessment is the catalogue's open question 13, to ask
  Google during verification.
- **Unverified apps are capped**: 100 new users over the project's
  lifetime (SYNC-71); external apps in testing get 7-day refresh tokens.
  Fine for a spike, not for daily use.
- **GOA already holds a Google token with the mail scope**: GOA 3.58.1's
  Google provider requests `https://mail.google.com/` and exposes a Mail
  interface with `imap.gmail.com` and `smtp.gmail.com`. On GNOME, this is
  sign-in with no work on our side and no verification burden for us.
- **App passwords work today** for IMAP and SMTP ("with the exception of
  app passwords", Google's transition note, SYNC-71) and need nothing
  registered. But Google says they "might" be unavailable on "a work,
  school, or another organization account", with Advanced Protection, or
  with 2-Step Verification by security keys only, and revokes them on a
  password change.
- **KDE's equivalent (KDE Online Accounts) is unreliable for Google
  today**: reports of Google blocking its shared client and of KMail
  losing mail access in 2025 [?: bug reports below]. Not relied on.

## What would change it

- A Workspace refuses app passwords and GOA is not used → our own OAuth
  client as an internal app of that Workspace becomes the
  first path for that account (no verification needed).
- Google withdraws app passwords for IMAP → our OAuth client (verified)
  becomes the only path for Gmail outside GNOME; verification moves into
  the first version.
- A distributor (Flathub) is targeted early → verification and a
  Microsoft app registration move earlier.

## Spikes that settle it

1. **App password on a Workspace account**: can it be created, and does
   IMAP accept it? Done by the Workspace's admin in the admin console and
   the account's settings; no mail read. (Settles path 2 for Workspace.)
2. **GOA**: on a GNOME session with a **test** Google account added, call
   `GetAccessToken` on the account's OAuth2Based interface and log in to
   `imap.gmail.com` with XOAUTH2; refresh after an hour.
3. **Loopback OAuth**: our client as an external app in testing, against
   the test account: the flow on a random port with PKCE; then the
   `admin_policy_enforced` error mapped to plain words (SYNC-71's test).
4. **oo7**: store, read and delete an item in a test keyring (a private
   D-Bus session with its own Secret Service, never the user's keyring).

## What the spikes showed (2026-11-21)

- **GOA works**: the test account's token from `GetAccessToken`, XOAUTH2
  accepted by Gmail's IMAP and SMTP. Two lessons: GOA keeps the identity
  as typed at Google's sign-in, dots included, so the client compares
  gmail.com identities with the local part's dots removed; and GNOME's
  Settings start outside GNOME only with `XDG_CURRENT_DESKTOP=GNOME`, so
  the window's "add it to GNOME's accounts" must start them that way.
  The refresh an hour later: spike 12's report.
- **oo7** stores, reads, replaces and deletes a secret in a Secret
  Service (a private one for the test), in 10 ms.
- **GOA's token does not open the Gmail API**: `users.getProfile` and
  `users.drafts.list` answer 403 `accessNotConfigured` (the API is not
  enabled in GNOME's Cloud project). With GOA the client has IMAP and
  SMTP only, which is enough: drafts stay on IMAP (decision 0002), so
  nothing waits for our own OAuth client.
- **Our own OAuth client** (loopback, PKCE) is deferred to a task shared
  with Hocuspanda, later. Until then: GOA, else an app password.

## Evidence

- App passwords: unavailable "might be" with security-key-only 2-Step
  Verification, "a work, school, or another organization account", or
  Advanced Protection; "we revoke your app passwords when you change your
  Google Account password"
  ([support 185833](https://support.google.com/accounts/answer/185833)). [V]
- IMAP, SMTP, POP with legacy passwords stopped on 14 March 2025, "with
  the exception of app passwords"; restricted-scope verification and the
  security assessment; 100-user cap for unverified apps; loopback and PKCE
  for desktop apps (SYNC-71, its links). [V]
- External apps in testing: "a publishing status of "Testing" is issued a
  refresh token expiring in 7 days"
  ([OAuth 2.0](https://developers.google.com/identity/protocols/oauth2)). [V]
- GOA 3.58.1, `src/goabackend/goagoogleprovider.c`: scopes include
  `https://mail.google.com/`; mail settings `imap.gmail.com`,
  `smtp.gmail.com`
  ([source](https://github.com/GNOME/gnome-online-accounts/blob/master/src/goabackend/goagoogleprovider.c)). [V]
- KDE Online Accounts and Google: bugs
  [507809](https://bugs.kde.org/show_bug.cgi?id=507809) (Google blocks
  login, 2025), [502433](https://bugs.kde.org/show_bug.cgi?id=502433)
  (Akonadi not granted mail access),
  [511927](https://bugs.kde.org/show_bug.cgi?id=511927). [?: read titles
  only]
- Microsoft: IMAP basic authentication off since 2022; SMTP AUTH basic off
  by default at the end of December 2026 (SYNC-71). [V]
- crates.io, 2026-11-21: oo7 0.7.2 MIT; keyring 4.2.0 and secret-service
  5.2.0 MIT OR Apache-2.0; oauth2 5.0.0 MIT OR Apache-2.0. [V]
