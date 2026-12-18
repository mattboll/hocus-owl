#!/usr/bin/env python3
"""Measures the reference mails' boxes in Firefox (docs/dev/reference.md,
"The reader's reference mails").

For each mail NAME.html in this folder: the page Blitz is given for it
(`cargo run -p owl-reader --example reference-page`, the body WIDTH px
wide, its doctype the mail's mode) is laid out by a headless Firefox in a
frame WIDTH px wide, at a scale of 1; the box of each element its
`Measured:` comment names (the element holding the first text that starts
with those words, as the reader's text runs give it) is written to
NAME.boxes.json, beside it.

Firefox runs headless, on a profile made for the run in a temporary
folder, its HOME and XDG folders there too, without the session's display
or bus: never the user's profile, never a window. The pages are served on
127.0.0.1 by this script; the mails fetch nothing.

    python3 crates/owl-reader/tests/reference/measure.py [NAME...]

`cargo` comes from PATH (CARGO_TARGET_DIR is kept); FIREFOX names the
browser (default: firefox).
"""

import http.server
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
# The body's width the tests lay each mail out at (tests/common.rs, `html`).
WIDTH = 656
# How long Firefox has to measure every mail.
TIMEOUT = 120

# Each mail's elements: its last comment's `Measured:` line, names split by `|`.
MEASURED = re.compile(r"Measured:\s*(.*?)\s*-->", re.S)

# A fresh profile's prefs: a scale of 1, nothing fetched but our pages.
PREFS = {
    "layout.css.devPixelsPerPx": "1.0",
    "browser.shell.checkDefaultBrowser": False,
    "browser.startup.homepage_override.mstone": "ignore",
    "browser.startup.page": 0,
    "app.update.enabled": False,
    "app.update.auto": False,
    "app.normandy.enabled": False,
    "datareporting.policy.dataSubmissionEnabled": False,
    "datareporting.healthreport.uploadEnabled": False,
    "toolkit.telemetry.enabled": False,
    "toolkit.telemetry.unified": False,
    "browser.safebrowsing.malware.enabled": False,
    "browser.safebrowsing.phishing.enabled": False,
    "browser.safebrowsing.downloads.enabled": False,
    "browser.safebrowsing.update.enabled": False,
    "extensions.update.enabled": False,
    "extensions.getAddons.cache.enabled": False,
    "network.captive-portal-service.enabled": False,
    "network.connectivity-service.enabled": False,
    "network.dns.disablePrefetch": True,
    "network.prefetch-next": False,
    "browser.region.network.url": "",
    "browser.search.update": False,
    "media.gmp-manager.url": "",
    "services.settings.server": "http://127.0.0.1:9/",
    "network.proxy.type": 0,
}

# Lays each page out in a frame WIDTH wide, waits for its fonts, measures
# each name's element and posts the boxes back.
HARNESS = """<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0}iframe{display:block;border:0;width:%(width)dpx;height:20000px}
</style></head><body><iframe id="f"></iframe><script>
const jobs = %(jobs)s;
const frame = document.getElementById("f");
const collapse = (t) => t.split(/\\s+/).filter((w) => w).join(" ");
function boxOf(doc, name) {
  const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const tag = n.parentElement.localName;
    if (tag === "style" || tag === "script" || tag === "title") continue;
    if (collapse(n.data).startsWith(name)) {
      const r = n.parentElement.getBoundingClientRect();
      return {text: name, x: r.x, y: r.y, width: r.width, height: r.height};
    }
  }
  return {text: name, missing: true};
}
function frames() {
  return new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok)));
}
async function run() {
  const out = {};
  for (const job of jobs) {
    await new Promise((ok) => { frame.onload = ok; frame.src = job.page; });
    const doc = frame.contentDocument;
    await doc.fonts.ready;
    await frames();
    out[job.name] = {
      mode: doc.compatMode,
      viewport: frame.contentWindow.innerWidth,
      elements: job.names.map((name) => boxOf(doc, name)),
    };
  }
  await fetch("/result", {method: "POST", body: JSON.stringify(out)});
}
run().catch((e) => fetch("/result", {method: "POST", body: JSON.stringify({error: String(e)})}));
</script></body></html>
"""


def names_of(mail):
    found = MEASURED.findall(mail.read_text(encoding="utf-8"))
    if not found:
        sys.exit(f"{mail.name}: no `Measured:` comment")
    return [n.strip() for n in found[-1].split("|") if n.strip()]


def page_of(mail):
    """The page Blitz is given, from the reader's own cleaning."""
    run = subprocess.run(
        ["cargo", "run", "--quiet", "-p", "owl-reader", "--example", "reference-page",
         "--", str(mail), str(WIDTH)],
        cwd=ROOT, check=True, capture_output=True, text=True)
    return run.stdout


def firefox_version(firefox):
    run = subprocess.run([firefox, "--version"], capture_output=True, text=True)
    return run.stdout.strip()


def main():
    wanted = set(sys.argv[1:])
    mails = sorted(p for p in HERE.glob("*.html") if not wanted or p.stem in wanted)
    if not mails:
        sys.exit("no mail to measure")
    firefox = os.environ.get("FIREFOX", "firefox")
    if shutil.which(firefox) is None:
        sys.exit(f"{firefox}: not found; set FIREFOX")
    version = firefox_version(firefox)

    scratch = Path(tempfile.mkdtemp(prefix="owl-reference-"))
    try:
        site = scratch / "site"
        site.mkdir()
        jobs = []
        for mail in mails:
            (site / f"{mail.stem}.html").write_text(page_of(mail), encoding="utf-8")
            jobs.append({"name": mail.stem, "page": f"/{mail.stem}.html", "names": names_of(mail)})
        (site / "index.html").write_text(
            HARNESS % {"width": WIDTH, "jobs": json.dumps(jobs)}, encoding="utf-8")

        result = {}
        done = threading.Event()

        class Handler(http.server.SimpleHTTPRequestHandler):
            def __init__(self, *args, **kwargs):
                super().__init__(*args, directory=str(site), **kwargs)

            def do_POST(self):
                length = int(self.headers.get("Content-Length", 0))
                result.update(json.loads(self.rfile.read(length)))
                self.send_response(204)
                self.end_headers()
                done.set()

            def log_message(self, *args):
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        port = server.server_address[1]

        profile = scratch / "profile"
        profile.mkdir()
        (profile / "user.js").write_text(
            "".join(f"user_pref({json.dumps(k)}, {json.dumps(v)});\n" for k, v in PREFS.items()))
        home = scratch / "home"
        env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / "config"),
            "XDG_DATA_HOME": str(home / "data"),
            "XDG_CACHE_HOME": str(home / "cache"),
            "XDG_RUNTIME_DIR": str(home / "run"),
            "TMPDIR": str(scratch),
            "LANG": "C.UTF-8",
            "TZ": "UTC",
            "MOZ_HEADLESS": "1",
            "MOZ_CRASHREPORTER_DISABLE": "1",
        }
        for d in ("config", "data", "cache", "run"):
            (home / d).mkdir(parents=True)
        os.chmod(home / "run", 0o700)
        browser = subprocess.Popen(
            [firefox, "--headless", "--no-remote", "--profile", str(profile),
             f"http://127.0.0.1:{port}/index.html"],
            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            if not done.wait(TIMEOUT):
                sys.exit(f"Firefox measured nothing in {TIMEOUT} s")
        finally:
            # Only the browser this script started, by its own PID.
            browser.terminate()
            try:
                browser.wait(20)
            except subprocess.TimeoutExpired:
                browser.kill()
                browser.wait()
            server.shutdown()
    finally:
        shutil.rmtree(scratch, ignore_errors=True)

    if "error" in result:
        sys.exit(f"Firefox: {result['error']}")
    for mail in mails:
        measured = result[mail.stem]
        missing = [e["text"] for e in measured["elements"] if e.get("missing")]
        if missing:
            sys.exit(f"{mail.name}: not found in Firefox: {missing}")
        if measured["viewport"] != WIDTH:
            sys.exit(f"{mail.name}: a viewport of {measured['viewport']} px, not {WIDTH}")
        boxes = {
            "browser": version,
            "width": WIDTH,
            "mode": measured["mode"],
            "elements": [
                {k: (round(v, 2) if isinstance(v, float) else v) for k, v in e.items()}
                for e in measured["elements"]
            ],
        }
        out = mail.with_suffix(".boxes.json")
        out.write_text(json.dumps(boxes, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"{out.relative_to(ROOT)}: {len(boxes['elements'])} boxes ({measured['mode']})")


if __name__ == "__main__":
    main()
