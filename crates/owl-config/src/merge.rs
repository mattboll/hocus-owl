//! A change of the configuration made in the file as it is now: what the
//! background process changes, from the configuration it read to the one
//! it wants, is made in the file's own text, so that what a person wrote
//! there meanwhile (another setting, comments, order) stays.

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

/// `text`, the file now, with the change from `base` to `new`, both as
/// the configuration writes itself, made in it; `None` when one of them
/// is not TOML.
pub(crate) fn merged(text: &str, base: &str, new: &str) -> Option<String> {
    let mut doc: DocumentMut = text.parse().ok()?;
    let base: DocumentMut = base.parse().ok()?;
    let new: DocumentMut = new.parse().ok()?;
    table(doc.as_table_mut(), base.as_table(), new.as_table());
    Some(doc.to_string())
}

fn table(doc: &mut Table, base: &Table, new: &Table) {
    for (key, _) in base.iter() {
        if !new.contains_key(key) {
            doc.remove(key);
        }
    }
    for (key, n) in new.iter() {
        match (base.get(key), doc.get_mut(key)) {
            (Some(b), Some(d)) => item(d, b, n),
            // Left out of the file, as a default may be: written once
            // changed.
            (Some(b), None) => {
                if !same(b, n) {
                    doc.insert(key, fresh(n));
                }
            }
            (None, _) => {
                doc.insert(key, fresh(n));
            }
        }
    }
}

fn item(doc: &mut Item, base: &Item, new: &Item) {
    if same(base, new) {
        return;
    }
    match (&mut *doc, base, new) {
        (Item::Table(d), Item::Table(b), Item::Table(n)) => table(d, b, n),
        (Item::ArrayOfTables(d), Item::ArrayOfTables(b), Item::ArrayOfTables(n)) => {
            tables(d, b, n);
        }
        // The new value where the old one was, its comment kept.
        (Item::Value(d), _, Item::Value(n)) => {
            let decor = d.decor().clone();
            *d = n.clone();
            *d.decor_mut() = decor;
        }
        _ => *doc = fresh(new),
    }
}

/// The accounts, matched by their `id`: one removed leaves the file, one
/// added is written after the others.
fn tables(doc: &mut ArrayOfTables, base: &ArrayOfTables, new: &ArrayOfTables) {
    let id = |t: &Table| t.get("id").and_then(Item::as_str).map(str::to_owned);
    let kept: Vec<Option<String>> = new.iter().map(id).collect();
    let gone: Vec<Option<String>> = base.iter().map(id).filter(|i| !kept.contains(i)).collect();
    doc.retain(|t| !gone.contains(&id(t)));
    for n in new.iter() {
        let i = id(n);
        let b = base.iter().find(|b| id(b) == i);
        let at = doc.iter().position(|d| id(d) == i);
        match (b, at.and_then(|at| doc.get_mut(at))) {
            (Some(b), Some(d)) => table(d, b, n),
            (None, Some(d)) => *d = unplaced(n.clone()),
            (_, None) => doc.push(unplaced(n.clone())),
        }
    }
}

/// Both say the same: they come from the same writer.
fn same(a: &Item, b: &Item) -> bool {
    a.to_string() == b.to_string()
}

/// `item` for another document: its tables placed after what is there.
fn fresh(item: &Item) -> Item {
    let mut item = item.clone();
    unplace(&mut item);
    item
}

fn unplaced(mut table: Table) -> Table {
    table.set_position(None);
    for (_, item) in table.iter_mut() {
        unplace(item);
    }
    table
}

fn unplace(item: &mut Item) {
    match item {
        Item::Table(t) => *t = unplaced(std::mem::take(t)),
        Item::ArrayOfTables(a) => {
            for t in a.iter_mut() {
                *t = unplaced(std::mem::take(t));
            }
        }
        Item::None | Item::Value(_) => {}
    }
}
