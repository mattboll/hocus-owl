# Hocus Owl

A mail client for Linux: simple, fast, and not magic. It keeps a full
copy of each account on your computer, shows facts rather than guesses,
and offers every gesture both to you and to your own agents, through an
MCP server. Each account stays apart: there is no unified inbox. Free
and open source (MIT).

![The window, light theme](docs/screenshots/light.png)
![The window, dark theme](docs/screenshots/dark.png)

**Status: beta.** One person uses it every day on Gmail accounts. Expect
rough edges; report them (see [Reporting a problem](#reporting-a-problem)).

## What it never does

- It never deletes mail on a server and never empties a folder. The two
  exceptions are your own gestures: a draft you discard, and mail you
  move to the Trash (which it never empties).
- It never sends without your own gesture (Envoyer, or Ctrl+Enter), and
  every change is undoable right after.
- Agents never send and never delete: they read what you let them read
  and, if you allow it, tidy (archive, mark, set aside for later).
- There is no AI in the client. Remote content (images, fonts, trackers)
  is off by default.

## Installing

Hocus Owl runs on Debian, Ubuntu and their relatives, on any desktop
(GNOME, KDE, others) under Wayland. Its window speaks French or English,
following your session's language.

**From a package**: when the [releases](../../releases) offer a `.deb`,
download it and install it:

```sh
sudo apt install ./hocus-owl_*.deb
```

**From source**: install Rust with [rustup](https://rustup.rs) (the
repository names the exact toolchain; rustup fetches it on the first
build), then the build's needs, then build the package and install it:

```sh
sudo apt install build-essential pkg-config libfontconfig-dev dpkg-dev git
packaging/deb/build.sh          # prints the path of the .deb it built
sudo apt install ./target/packages/hocus-owl_*.deb
```

The package puts five programs in `/usr/libexec/hocus-owl/`, the command
`hocus-owl` on your `PATH`, an entry in your applications, and a
background process started with your session. That process keeps each
account's copy up to date and is the only one that changes anything; the
window and the MCP server ask it.

Open **Hocus Owl** from your applications, or run `hocus-owl`. `hocus-owl
status` says, in words, what the background process is doing.

## Adding an account

The window offers, in its first sheet:

- **GNOME's online accounts** (on a GNOME desktop): add your Google
  account in GNOME's Settings, Online Accounts, with mail turned on; Hocus
  Owl lists it and signs in through it. No password is stored by Hocus
  Owl.
- **Gmail with an app password** (any desktop): Gmail asks for an app
  password, not your account's password. It needs 2-Step Verification on
  the account; create one at
  [myaccount.google.com/apppasswords](https://myaccount.google.com/apppasswords)
  and paste it. Changing your Google password revokes it. Some work or
  school accounts cannot have one.
- **Another mail server** (IMAP, and SMTP to send): type your address;
  Hocus Owl looks for the servers from it and shows what it found, which
  you can correct. It signs in with your user name and a password (an app
  password where the provider offers them). Outlook and Microsoft 365
  need a Microsoft sign-in, which Hocus Owl cannot do yet.

Passwords go into your session's keyring (GNOME Keyring, KWallet or any
Secret Service), never into a file.

## Your agents

Hocus Owl's MCP server is `hocus-owl mcp --agent NAME`. Agents read what
each account's settings let them read, and do only what those settings
let them do; a new account lets them read nothing. To plug an agent in, run this
line yourself in the agent's own folder (project scope: no other Claude
Code session gets the tools); Hocus Owl never runs it and never writes
Claude Code's files:

```sh
claude mcp add hocus-owl --scope project -- /usr/bin/hocus-owl mcp --agent secretary
```

## Reporting a problem

Open an [issue](../../issues/new/choose), with what happened, what you
expected and the output of `hocus-owl status`. **Never paste a mail, an
address or a token.** A security problem goes through
[SECURITY.md](SECURITY.md), not an issue.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). How the project is designed is in
[docs/](docs/): the needs ([docs/needs.md](docs/needs.md)), the roadmap,
the decisions, a specification per sprint, and the catalogues of what
goes wrong with mail ([sync](docs/pitfalls-sync.md),
[content](docs/pitfalls-content.md)). The interactive mockup,
[mockups/index.html](mockups/index.html), opens in a browser; the
people, companies and projects in it are invented.

## Licence

MIT, see [LICENSE](LICENSE). The package lists the licences of every
library built into it in `/usr/share/doc/hocus-owl/`.
