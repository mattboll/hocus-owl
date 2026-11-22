//! Just enough of IMAP's syntax for the layer to find its way in what
//! the client and Dovecot say: values, atoms, quoted strings, lists.

/// The items of a `FETCH`'s list, split at the spaces outside brackets and
/// parentheses.
pub(super) fn split_items(items: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in items.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 => {
                if i > start {
                    out.push(&items[start..i]);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < items.len() {
        out.push(&items[start..]);
    }
    out
}

/// The flags of a `FLAGS (…)` value.
pub(super) fn flag_list(value: &[u8]) -> Option<Vec<String>> {
    let inner = value.strip_prefix(b"(")?.strip_suffix(b")")?;
    let text = std::str::from_utf8(inner).ok()?;
    Some(text.split_ascii_whitespace().map(str::to_owned).collect())
}

/// Where the value that starts at `at` ends: a parenthesised list, a quoted
/// string, a literal (`{N}`, `~{N}`) with its bytes, or an atom (with the
/// `[…]` section a fetch item has).
pub(super) fn value_end(bytes: &[u8], at: usize) -> Option<usize> {
    match *bytes.get(at)? {
        b'(' => {
            let mut i = at + 1;
            loop {
                match *bytes.get(i)? {
                    b' ' => i += 1,
                    b')' => return Some(i + 1),
                    _ => i = value_end(bytes, i)?,
                }
            }
        }
        b'"' => quoted_end(bytes, at),
        b'{' | b'~' => {
            let open = if bytes[at] == b'~' { at + 1 } else { at };
            if bytes.get(open) != Some(&b'{') {
                return word_end(bytes, at);
            }
            let close = open + bytes[open..].iter().position(|b| *b == b'}')?;
            let digits = std::str::from_utf8(&bytes[open + 1..close]).ok()?;
            let len: usize = digits.trim_end_matches(['+', '-']).parse().ok()?;
            let start = close + 1 + bytes[close + 1..].iter().position(|b| *b == b'\n')? + 1;
            let end = start + len;
            (end <= bytes.len()).then_some(end)
        }
        _ => word_end(bytes, at),
    }
}

/// Where an atom that starts at `at` ends, its `[…]` section included.
pub(super) fn word_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut i = at;
    let mut in_section = false;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\r' | b'\n' => break,
            b'[' => in_section = true,
            b']' => in_section = false,
            b' ' | b'(' | b')' if !in_section => break,
            _ => {}
        }
        i += 1;
    }
    (i > at).then_some(i)
}

pub(super) fn quoted_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut i = at + 1;
    loop {
        match *bytes.get(i)? {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            b'\r' | b'\n' => return None,
            _ => i += 1,
        }
    }
}

/// An astring's text: a quoted string unescaped, a literal's bytes, or an
/// atom.
pub(super) fn astring(token: &[u8]) -> Option<String> {
    let bytes = match token.first()? {
        b'"' => {
            let inner = token.get(1..token.len().checked_sub(1)?)?;
            let mut out = Vec::with_capacity(inner.len());
            let mut escaped = false;
            for &b in inner {
                if escaped || b != b'\\' {
                    out.push(b);
                    escaped = false;
                } else {
                    escaped = true;
                }
            }
            out
        }
        b'{' | b'~' => {
            let start = token.iter().position(|b| *b == b'\n')? + 1;
            token[start..].to_vec()
        }
        _ => token.to_vec(),
    };
    String::from_utf8(bytes).ok()
}

/// `text` as a quoted string.
pub(super) fn quote(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 2);
    out.push(b'"');
    for b in text.bytes() {
        if b == b'"' || b == b'\\' {
            out.push(b'\\');
        }
        out.push(b);
    }
    out.push(b'"');
    out
}
