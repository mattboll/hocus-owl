//! What the proxy reads of IMAP: lines and literals framed into pieces, a
//! command's tag and name, the server's tagged answer.

/// A command line's tag and command, the command in capitals with `UID`'s
/// own: `("a3", "UID MOVE")`.
pub(crate) fn command(line: &[u8]) -> Option<(String, String)> {
    let line = std::str::from_utf8(line).ok()?;
    let mut words = line.split_ascii_whitespace();
    let tag = words.next()?.to_owned();
    let mut command = words.next()?.to_ascii_uppercase();
    if command == "UID" {
        command.push(' ');
        command.push_str(&words.next()?.to_ascii_uppercase());
    }
    Some((tag, command))
}

/// Whether a line from the server is `tag`'s tagged answer.
pub(crate) fn is_tagged(line: &[u8], tag: &str) -> bool {
    line.strip_prefix(tag.as_bytes())
        .is_some_and(|rest| rest.first() == Some(&b' '))
}

/// A piece of one way's stream: a whole line, or a part of a literal.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub(crate) bytes: Vec<u8>,
    /// A line that begins a command or an answer, not one that goes on
    /// after a literal, nor a literal's bytes.
    pub(crate) starts_line: bool,
    /// A literal's bytes.
    pub(crate) literal: bool,
    /// A line that announces no literal: the command or answer ends with
    /// it.
    pub(crate) ends: bool,
}

impl Piece {
    /// A whole command or answer, literals and all.
    pub(crate) fn whole(bytes: Vec<u8>) -> Piece {
        Piece {
            bytes,
            starts_line: true,
            literal: false,
            ends: true,
        }
    }
}

/// Cuts a way's stream into lines and literals (`{N}`, `{N+}`, `~{N}`), so
/// that a tag is looked for at the start of lines only, never in a
/// message's bytes.
#[derive(Debug)]
pub(super) struct Framer {
    line: Vec<u8>,
    starts_line: bool,
    literal: u64,
    /// Each read passed whole, as a literal's bytes are: never a line, never
    /// held back for its end (TLS, [`super::Proxy::smtp`]).
    opaque: bool,
}

impl Default for Framer {
    fn default() -> Self {
        Framer {
            line: Vec::new(),
            starts_line: true,
            literal: 0,
            opaque: false,
        }
    }
}

impl Framer {
    pub(super) fn opaque() -> Framer {
        Framer {
            opaque: true,
            ..Framer::default()
        }
    }

    /// The literal the last line announced will not come: the command was
    /// answered before its `+`. What comes next starts a line.
    pub(super) fn no_literal(&mut self) {
        self.literal = 0;
        self.starts_line = true;
    }

    pub(super) fn push(&mut self, mut data: &[u8], out: &mut Vec<Piece>) {
        if self.opaque {
            if !data.is_empty() {
                out.push(Piece {
                    bytes: data.to_vec(),
                    starts_line: false,
                    literal: true,
                    ends: false,
                });
            }
            return;
        }
        while !data.is_empty() {
            if self.literal > 0 {
                let take = data.len().min(self.literal as usize);
                out.push(Piece {
                    bytes: data[..take].to_vec(),
                    starts_line: false,
                    literal: true,
                    ends: false,
                });
                self.literal -= take as u64;
                data = &data[take..];
                continue;
            }
            match data.iter().position(|b| *b == b'\n') {
                Some(end) => {
                    self.line.extend_from_slice(&data[..=end]);
                    data = &data[end + 1..];
                    let line = std::mem::take(&mut self.line);
                    let literal = literal_len(&line);
                    out.push(Piece {
                        bytes: line,
                        starts_line: self.starts_line,
                        literal: false,
                        ends: literal.is_none(),
                    });
                    match literal {
                        Some(len) => {
                            self.literal = len;
                            self.starts_line = false;
                        }
                        None => self.starts_line = true,
                    }
                }
                None => {
                    self.line.extend_from_slice(data);
                    data = &[];
                }
            }
        }
    }
}

/// The length of the literal a line announces at its end, if it does.
fn literal_len(line: &[u8]) -> Option<u64> {
    let line = line.strip_suffix(b"\n")?;
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let inner = line.strip_suffix(b"}")?;
    let open = inner.iter().rposition(|b| *b == b'{')?;
    let digits = &inner[open + 1..];
    let digits = digits
        .strip_suffix(b"+")
        .or_else(|| digits.strip_suffix(b"-"))
        .unwrap_or(digits);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(chunks: &[&[u8]]) -> Vec<(String, bool)> {
        let mut framer = Framer::default();
        let mut out = Vec::new();
        for chunk in chunks {
            framer.push(chunk, &mut out);
        }
        out.into_iter()
            .map(|p| (String::from_utf8(p.bytes).unwrap(), p.starts_line))
            .collect()
    }

    #[test]
    fn a_tag_inside_a_literal_is_not_a_line() {
        let pieces = frame(&[
            b"* 1 FETCH (BODY[] {12}\r\na3 OK fake\r\n",
            b")\r\na3 O",
            b"K done\r\n",
        ]);
        assert_eq!(
            pieces,
            [
                ("* 1 FETCH (BODY[] {12}\r\n".to_owned(), true),
                ("a3 OK fake\r\n".to_owned(), false),
                (")\r\n".to_owned(), false),
                ("a3 OK done\r\n".to_owned(), true),
            ]
        );
    }

    #[test]
    fn literals_of_every_kind() {
        assert_eq!(literal_len(b"a1 APPEND INBOX {310}\r\n"), Some(310));
        assert_eq!(literal_len(b"a1 APPEND INBOX {310+}\r\n"), Some(310));
        assert_eq!(literal_len(b"a1 APPEND INBOX ~{7}\r\n"), Some(7));
        assert_eq!(literal_len(b"a1 APPEND INBOX {0}\r\n"), Some(0));
        assert_eq!(literal_len(b"a1 NOOP\r\n"), None);
        assert_eq!(literal_len(b"a1 LOGIN {x}\r\n"), None);
        // An empty literal: what follows goes on with the same line.
        assert_eq!(
            frame(&[b"a1 X {0}\r\n rest\r\na2 NOOP\r\n"]),
            [
                ("a1 X {0}\r\n".to_owned(), true),
                (" rest\r\n".to_owned(), false),
                ("a2 NOOP\r\n".to_owned(), true),
            ]
        );
    }

    #[test]
    fn an_opaque_way_passes_each_read_whole() {
        let mut framer = Framer::opaque();
        let mut out = Vec::new();
        // TLS's bytes: no line end held back, no literal read in them.
        framer.push(b"\x16\x03\x01{5}\r\nno end", &mut out);
        framer.push(b"", &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].bytes, b"\x16\x03\x01{5}\r\nno end");
        assert!(!out[0].starts_line && !out[0].ends);
    }

    #[test]
    fn commands_and_tagged_answers() {
        assert_eq!(
            command(b"a3 uid move 1:3 Archive\r\n"),
            Some(("a3".to_owned(), "UID MOVE".to_owned()))
        );
        assert_eq!(
            command(b"a4 NOOP\r\n"),
            Some(("a4".to_owned(), "NOOP".to_owned()))
        );
        assert!(is_tagged(b"a3 OK Move completed\r\n", "a3"));
        assert!(!is_tagged(b"a30 OK\r\n", "a3"));
        assert!(!is_tagged(b"* OK [COPYUID 1 1 1]\r\n", "a3"));
    }
}
