"""Prints the AT-SPI tree of the applications on this session's
accessibility bus: role, name, states, and for links their target."""
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

def walk(node, depth, budget):
    if budget[0] <= 0 or depth > 8:
        return
    budget[0] -= 1
    try:
        role = node.get_role_name()
        name = node.get_name()
        states = [s.value_nick for s in node.get_state_set().get_states()
                  if s.value_nick in ("selected", "focused", "focusable", "selectable")]
        extra = ""
        if role == "heading":
            attrs = node.get_attributes() or {}
            extra = f" level={attrs.get('level', '?')}"
        if role == "link":
            try:
                hl = node.get_hyperlink()
                extra = f" uri={hl.get_uri(0)}" if hl else ""
            except Exception as e:
                extra = f" uri=? ({e.__class__.__name__})"
        if role in ("table",):
            try:
                t = node.get_table_iface() if hasattr(node, "get_table_iface") else None
                extra = f" rows={Atspi.Table.get_n_rows(node)} cols={Atspi.Table.get_n_columns(node)}"
            except Exception as e:
                extra = f" (table iface: {e.__class__.__name__})"
        print("  " * depth + f"{role}: {name!r}{extra} {states}")
        for i in range(node.get_child_count()):
            walk(node.get_child_at_index(i), depth + 1, budget)
    except Exception as e:
        print("  " * depth + f"! {e}")

desktop = Atspi.get_desktop(0)
for i in range(desktop.get_child_count()):
    app = desktop.get_child_at_index(i)
    if app is None:
        continue
    name = app.get_name()
    print(f"APP {name!r}")
    if "orca" in name.lower():
        continue
    walk(app, 1, [40])
