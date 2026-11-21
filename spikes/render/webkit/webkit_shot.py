#!/usr/bin/env python3
"""WebKitGTK 6 screenshots, configured as decision 0003 and CONT-62 ask:
JavaScript off, no hardware acceleration, an ephemeral network session,
and a content filter that blocks every network scheme as a second layer
(the first being the cleaning step, the third the network namespace).

    webkit_shot.py light|dark JOBS.json [--no-filter]

JOBS.json: [{"page": "...html", "out": "...png"}, ...]. Prints one JSON
line per job with its timings. The product would drive WebKit through the
webkit6 crate (MIT bindings); Python's GI is just quicker for a spike.
"""
import json, sys, time, os
import gi
gi.require_version('Gtk', '4.0')
gi.require_version('WebKit', '6.0')
from gi.repository import Gtk, WebKit, GLib

theme, jobs_path = sys.argv[1], sys.argv[2]
use_filter = '--no-filter' not in sys.argv
jobs = json.load(open(jobs_path))

Gtk.init()
gs = Gtk.Settings.get_default()
if hasattr(Gtk, 'InterfaceColorScheme'):
    gs.props.gtk_interface_color_scheme = Gtk.InterfaceColorScheme.DARK if theme == 'dark' else Gtk.InterfaceColorScheme.LIGHT
else:
    gs.props.gtk_application_prefer_dark_theme = theme == 'dark'

# WebKit's content filter takes no disjunctions: one rule per scheme.
RULES = json.dumps([{"trigger": {"url-filter": f"^{s}:"}, "action": {"type": "block"}}
                    for s in ("https?", "wss?", "ftp", "file", "blob")])

loop = GLib.MainLoop()
settings = WebKit.Settings(enable_javascript=False, enable_javascript_markup=False, auto_load_images=True,
                           hardware_acceleration_policy=WebKit.HardwareAccelerationPolicy.NEVER,
                           enable_webgl=False, enable_media=False, enable_page_cache=False,
                           enable_html5_local_storage=False, enable_html5_database=False)
ucm = WebKit.UserContentManager()
session = WebKit.NetworkSession.new_ephemeral()
view = WebKit.WebView(settings=settings, user_content_manager=ucm, network_session=session)
win = Gtk.Window()
win.set_default_size(656, 900)
win.set_child(view)
win.present()

state = {'i': 0, 't0': 0.0, 'loaded': 0.0}


def next_job():
    if state['i'] >= len(jobs):
        # --linger N: stay N seconds more (a meta refresh, late loads).
        linger = int(sys.argv[sys.argv.index('--linger') + 1]) if '--linger' in sys.argv else 0
        GLib.timeout_add(linger * 1000, lambda: loop.quit() or False)
        return False
    job = jobs[state['i']]
    html = open(job['page'], encoding='utf-8').read()
    state['t0'] = time.monotonic()
    view.load_html(html, 'about:blank')
    return False


def on_load(v, ev):
    if ev == WebKit.LoadEvent.FINISHED:
        state['loaded'] = time.monotonic()
        # Let images decode and layout settle.
        GLib.timeout_add(300, snap)


def snap():
    view.get_snapshot(WebKit.SnapshotRegion.FULL_DOCUMENT, WebKit.SnapshotOptions.NONE, None, on_snap)
    return False


def on_snap(v, res):
    job = jobs[state['i']]
    try:
        tex = view.get_snapshot_finish(res)
        tex.save_to_png(job['out'])
        print(json.dumps({'engine': 'webkit', 'page': job['page'], 'load_ms': round((state['loaded'] - state['t0']) * 1000, 1),
                          'height': tex.get_height(), 'filter': use_filter}), flush=True)
    except Exception as e:
        print(json.dumps({'engine': 'webkit', 'page': job['page'], 'error': str(e)}), flush=True)
    state['i'] += 1
    GLib.idle_add(next_job)


def start_with(filter_):
    if filter_ is not None:
        ucm.add_filter(filter_)
    view.connect('load-changed', on_load)
    GLib.idle_add(next_job)


if use_filter:
    store = WebKit.UserContentFilterStore.new(os.path.join(os.environ.get('XDG_CACHE_HOME', '/tmp'), 'hocus-owl-filters'))

    def saved(s, res):
        start_with(s.save_finish(res))
    store.save('block-network', GLib.Bytes.new(RULES.encode()), None, saved)
else:
    start_with(None)

loop.run()
