"""Reads the spike's editor through AT-SPI, as a screen reader would: its
role, text, caret, and the text attributes of each run."""
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi


def find(node, depth=0):
    if node is None or depth > 6:
        return None
    if node.get_role_name() in ("text", "entry", "editbar", "terminal"):
        return node
    for i in range(node.get_child_count()):
        hit = find(node.get_child_at_index(i), depth + 1)
        if hit:
            return hit
    return None


desktop = Atspi.get_desktop(0)
editor = None
for i in range(desktop.get_child_count()):
    app = desktop.get_child_at_index(i)
    if app and "orca" not in (app.get_name() or "").lower():
        editor = editor or find(app)
if editor is None:
    print("no text node found")
    raise SystemExit(1)
states = [s.value_nick for s in editor.get_state_set().get_states()]
print(f"role={editor.get_role_name()!r} name={editor.get_name()!r} states={states}")
n = Atspi.Text.get_character_count(editor)
print(f"characters={n} caret={Atspi.Text.get_caret_offset(editor)}")
print("text:", repr(Atspi.Text.get_text(editor, 0, min(n, 400))))
offset = 0
while offset < min(n, 400):
    try:
        attrs, start, end = Atspi.Text.get_attribute_run(editor, offset, False)
    except Exception as e:  # noqa: BLE001
        print(f"attribute run at {offset}: {e}")
        break
    if attrs:
        print(f"[{start},{end}) {Atspi.Text.get_text(editor, start, end)!r} {dict(attrs)}")
    offset = max(end, offset + 1)
