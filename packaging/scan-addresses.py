#!/usr/bin/env python3
"""Finds mail addresses that must not become public (opening.md, section 5.2).

    packaging/scan-addresses.py [--git-dir DIR] [--head REV] [--all | --range A..B]
                                [--texts DIR]

Reads every blob of the commits it is given (each blob once), each
commit's author, committer and message, and the tags; a `.eml` blob's
bodies and headers are decoded first, since base64 and quoted-printable
hide addresses from a plain search. `--texts DIR` reads the files there
too (the issues' and pull requests' texts that packaging/scan.sh saves).

Left out: the domains no one can own (RFC 2606 and 6761: example.com,
.org and .net, `.example`, `.invalid`, `.test`, `.localhost`), and what
packaging/scan-addresses.allow names. The maintainer's own address is
allowed in two places only (choice 12): as a commit's author or
committer, and on the `Maintainer:` line of packaging/deb/build.sh,
where the scan reads it (so it is written nowhere here, and CI, which
has no `git config user.email`, knows it too). The address of whoever
runs the scan (`git config user.email`) and GitHub's own are allowed as
authors and committers.

Prints one finding a line, `address<TAB>where<TAB>head|history|-`:
`head` when REV's tree (default HEAD) holds it at that path, `history`
when only older commits do, `-` for a commit's metadata, a tag or a
text. Exits 1 when it finds any.
"""

import argparse
import email
import email.policy
import fnmatch
import re
import subprocess
import sys
from pathlib import Path

ADDRESS = re.compile(rb"[\w.%+-]+@(?:[A-Za-z0-9-]+\.)+[A-Za-z]{2,}")
# No one can own these (RFC 2606, RFC 6761).
RESERVED = re.compile(
    r"(?:^|\.)(?:example\.(?:com|org|net)|example|invalid|test|localhost)$", re.I
)
# GitHub writes these as the committer of what its web page merges.
GITHUB = re.compile(r"^(?:noreply@github\.com|[^@]+@users\.noreply\.github\.com)$", re.I)
HERE = Path(__file__).resolve().parent
BUILD = "packaging/deb/build.sh"
MAINTAINER_LINE = re.compile(rb"^Maintainer: [^<]*<([^>]+)>$")


def git(args, git_dir, data=None):
    return subprocess.run(
        ["git", f"--git-dir={git_dir}", *args],
        input=data,
        check=True,
        capture_output=True,
    ).stdout


class Allowlist:
    """packaging/scan-addresses.allow: `ADDRESS-REGEX PATH-GLOB  # why`."""

    def __init__(self, path):
        self.rules = []
        for number, line in enumerate(path.read_text().splitlines(), 1):
            line = line.split("#", 1)[0].strip()
            if not line:
                continue
            fields = line.split()
            if len(fields) != 2:
                sys.exit(f"{path}:{number}: want `ADDRESS-REGEX PATH-GLOB`")
            self.rules.append((re.compile(fields[0], re.I), fields[1]))

    def allows(self, address, where):
        return any(
            regex.fullmatch(address) and fnmatch.fnmatchcase(where, glob)
            for regex, glob in self.rules
        )


def addresses(data):
    """Each address in the bytes, with the line that holds it."""
    for line in data.splitlines():
        if b"@" not in line:
            continue
        for match in ADDRESS.finditer(line):
            address = match.group().decode("ascii").strip(".-")
            if "@" in address and not address.startswith("@"):
                yield address, line


def decoded(data):
    """A mail's headers and bodies, decoded: what a reader would see."""
    try:
        message = email.message_from_bytes(data, policy=email.policy.default)
        out = []
        for part in message.walk():
            for name, value in part.items():
                out.append(f"{name}: {value}".encode("utf-8", "replace"))
            if not part.is_multipart():
                payload = part.get_payload(decode=True)
                if payload:
                    out.append(payload)
        return b"\n".join(out)
    except Exception as error:  # a broken mail is still read raw
        print(f"scan-addresses: cannot decode a mail: {error}", file=sys.stderr)
        return b""


def maintainer():
    """The address on the package's `Maintainer:` line."""
    for line in (HERE.parent / BUILD).read_bytes().splitlines():
        match = MAINTAINER_LINE.match(line.strip())
        if match:
            return match.group(1).decode().lower()
    sys.exit(f"scan-addresses: no Maintainer: line in {BUILD}")


class Scan:
    def __init__(self, allow, maintainer, committers):
        self.allow = allow
        self.maintainer = maintainer
        self.committers = {maintainer, *committers}
        self.found = {}

    def check(self, address, where, line=b"", metadata=False, blob=None):
        lower = address.lower()
        domain = lower.rsplit("@", 1)[1]
        if RESERVED.search(domain):
            return
        if metadata and (lower in self.committers or GITHUB.match(lower)):
            return
        if lower == self.maintainer:
            if where == BUILD and MAINTAINER_LINE.match(line.strip()):
                return
        elif self.allow.allows(address, where):
            return
        self.found.setdefault((address, where), set()).add(blob)

    def blob(self, data, where, sha=None):
        for address, line in addresses(data):
            self.check(address, where, line, blob=sha)
        if where.lower().endswith(".eml"):
            for address, line in addresses(decoded(data)):
                self.check(address, where, line, blob=sha)


def blobs(git_dir, revs):
    """Each blob the revisions reach, once, with the first path it had."""
    listed = git(["rev-list", "--objects", *revs], git_dir).decode("utf-8", "replace")
    paths = {}
    for entry in listed.splitlines():
        sha, _, path = entry.partition(" ")
        if path:
            paths.setdefault(sha, path)
    if not paths:
        return
    kinds = git(
        ["cat-file", "--batch-check=%(objectname) %(objecttype)"],
        git_dir,
        "\n".join(paths).encode() + b"\n",
    ).decode()
    shas = [line.split()[0] for line in kinds.splitlines() if line.endswith(" blob")]
    with subprocess.Popen(
        ["git", f"--git-dir={git_dir}", "cat-file", "--batch"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as cat:
        for sha in shas:
            cat.stdin.write(sha.encode() + b"\n")
            cat.stdin.flush()
            header = cat.stdout.readline().split()
            size = int(header[2])
            data = cat.stdout.read(size)
            cat.stdout.read(1)
            yield sha, paths[sha], data
        cat.stdin.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--git-dir", default=None)
    parser.add_argument("--head", default="HEAD")
    which = parser.add_mutually_exclusive_group()
    which.add_argument("--all", action="store_true")
    which.add_argument("--range")
    parser.add_argument("--texts")
    parser.add_argument("--allow", default=str(HERE / "scan-addresses.allow"))
    args = parser.parse_args()

    git_dir = args.git_dir or subprocess.run(
        ["git", "rev-parse", "--absolute-git-dir"], check=True, capture_output=True, text=True
    ).stdout.strip()
    runner = subprocess.run(
        ["git", "config", "user.email"], capture_output=True, text=True
    ).stdout.strip()
    scan = Scan(Allowlist(Path(args.allow)), maintainer(), [runner.lower()] if runner else [])

    revs = ["--all"] if args.all else [args.range] if args.range else []
    at_head = set()
    if revs:
        for sha, path, data in blobs(git_dir, revs):
            scan.blob(data, path, sha)
        # A finding is the head's when the head's own blob at that path
        # holds it; else only older commits do.
        tree = git(["ls-tree", "-r", "--full-tree", args.head], git_dir).decode()
        for line in tree.splitlines():
            at_head.add(line.split("\t", 1)[0].split()[2])

        log = git(
            ["log", "-z", "--format=%H%x00%ae%x00%ce%x00%B", *revs], git_dir
        ).split(b"\0")
        for i in range(0, len(log) - 3, 4):
            commit, author, committer, body = log[i : i + 4]
            commit = commit.strip().decode()[:12]
            for who in (author, committer):
                for address, line in addresses(who):
                    scan.check(address, f"commit {commit} (author or committer)", line, True)
            for address, line in addresses(body):
                scan.check(address, f"commit {commit} (message)", line)
        tags = git(
            ["for-each-ref", "refs/tags", "--format=%(refname:short)%00%(taggeremail)%00%(contents)%00"],
            git_dir,
        ).split(b"\0")
        for i in range(0, len(tags) - 2, 3):
            tag = tags[i].strip().decode()
            for address, line in addresses(tags[i + 1] + b"\n" + tags[i + 2]):
                scan.check(address, f"tag {tag}", line)

    if args.texts:
        for path in sorted(Path(args.texts).rglob("*")):
            if path.is_file():
                scan.blob(path.read_bytes(), f"text {path.relative_to(args.texts)}")

    for (address, where), shas in sorted(scan.found.items(), key=lambda f: (f[0][0].lower(), f[0][1])):
        place = "head" if shas & at_head else "history"
        if not revs or where.startswith(("commit ", "tag ", "text ")):
            place = "-"
        print(f"{address}\t{where}\t{place}")
    return 1 if scan.found else 0


if __name__ == "__main__":
    sys.exit(main())
