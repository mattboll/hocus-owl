#!/usr/bin/env python3
"""Writes THIRD-PARTY.md: the licence of every crate built into the five
programs (opening.md, section 5.5), on standard output.

    packaging/deb/third-party.py

cargo-about (`cargo install --locked cargo-about --features cli`) reads
each program's dependencies from Cargo.lock, as the release build takes
them (no dev- or build-dependency, none of our own crates), and finds
each crate's licence texts in its sources. The licences it accepts are
deny.toml's: its `allow` list and its exceptions'. Run by build.sh, after
the build; never committed, since it follows Cargo.lock.
"""

import json
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

TOP = Path(__file__).resolve().parents[2]
PROGRAMS = ["owl-cli", "owl-daemon", "owl-window", "owl-reader", "owl-extract"]


def main():
    deny = tomllib.loads((TOP / "deny.toml").read_text())["licenses"]
    accepted = list(deny["allow"])
    for exception in deny.get("exceptions", []):
        accepted += [id for id in exception["allow"] if id not in accepted]
    targets = tomllib.loads((TOP / "deny.toml").read_text())["graph"]["targets"]

    licences = {}  # (id, text) -> {"name", "crates"}
    with tempfile.TemporaryDirectory() as work:
        config = Path(work) / "about.toml"
        config.write_text(
            "accepted = " + json.dumps(accepted) + "\n"
            "targets = " + json.dumps(targets) + "\n"
            "ignore-dev-dependencies = true\n"
            "ignore-build-dependencies = true\n"
            "private = { ignore = true }\n"
        )
        for program in PROGRAMS:
            out = Path(work) / f"{program}.json"
            subprocess.run(
                [
                    "cargo", "about", "generate", "--offline", "--locked", "--fail",
                    "--format", "json", "-c", str(config),
                    "-m", str(TOP / "crates" / program / "Cargo.toml"),
                    "-o", str(out),
                ],
                check=True,
                stdout=sys.stderr,
            )
            for licence in json.loads(out.read_text())["licenses"]:
                key = (licence["id"], licence["text"].strip())
                entry = licences.setdefault(key, {"name": licence["name"], "crates": set()})
                for use in licence["used_by"]:
                    crate = use["crate"]
                    entry["crates"].add((crate["name"], crate["version"]))

    print("# Third-party licences\n")
    print(
        "Hocus Owl's five programs are built with these crates, from crates.io,\n"
        "each under the licence that follows its name. The program itself is\n"
        "under the MIT licence (`copyright`, beside this file).\n"
    )
    for (id, text), entry in sorted(licences.items(), key=lambda kv: (kv[0][0], sorted(kv[1]["crates"]))):
        crates = ", ".join(f"{name} {version}" for name, version in sorted(entry["crates"]))
        print(f"## {entry['name']} ({id})\n")
        print(f"Used by: {crates}.\n")
        print("```text")
        print(text.replace("```", "'''"))
        print("```\n")


if __name__ == "__main__":
    main()
