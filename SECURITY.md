# Security

## Reporting a vulnerability

Report it privately, through GitHub's
[private vulnerability reporting](../../security/advisories/new), never in
an issue, a pull request or a discussion: those are public. Say what you
found, how to reproduce it, and which version (`hocus-owl --version`).
Never send real mail, a real address or a token: invent them.

## What counts

Anything that could, without the user's own gesture:

- **send** mail, or let an agent send it;
- **delete** mail on a server, empty a folder, or lose mail from the
  local copy;
- **leak** mail, an address, a password or a token: to another program,
  another user of the computer, a log, the network (remote content
  fetched when it should not be, a link that is not what it says), or an
  agent reading what the account's settings do not let it read.

A mail that makes the window show something deceptive (a sender that is
not the real one, a link whose text hides its target) counts too.

Only the latest release, and `main`, get fixes.
