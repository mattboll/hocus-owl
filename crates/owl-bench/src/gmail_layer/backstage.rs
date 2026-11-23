//! The layer's own connection to Dovecot, behind the client's: where it
//! reads what a client's UID stands for and makes a Gmail write out of
//! Dovecot's commands. Opened for one write, then closed; never seen in
//! the proxy's record.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use super::lexer::{astring, flag_list, value_end, word_end};
use crate::dovecot::{PASSWORD, USER};

/// Long enough under load; Dovecot on 127.0.0.1 answers in milliseconds.
const PATIENCE: Duration = Duration::from_secs(10);

pub(super) struct Backstage {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
    next: u32,
}

/// A message of the mailbox selected, as `UID FETCH 1:*` gives it.
#[derive(Debug, Clone)]
pub(super) struct Message {
    pub(super) seq: u32,
    pub(super) uid: u32,
    pub(super) modseq: u64,
    pub(super) flags: Vec<String>,
    pub(super) guid: String,
    /// Its real mailbox, under All Mail.
    pub(super) mailbox: String,
}

impl Backstage {
    pub(super) fn open(target: SocketAddr) -> Result<Backstage, String> {
        let writer = TcpStream::connect_timeout(&target, PATIENCE)
            .map_err(|e| format!("cannot reach Dovecot: {e}"))?;
        writer
            .set_read_timeout(Some(PATIENCE))
            .map_err(|e| e.to_string())?;
        let reader = BufReader::new(writer.try_clone().map_err(|e| e.to_string())?);
        let mut stage = Backstage {
            writer,
            reader,
            next: 0,
        };
        let greeting = stage.line()?;
        if !greeting.starts_with("* OK") {
            return Err(format!("Dovecot greeted `{greeting}`"));
        }
        stage.run(&format!("LOGIN {USER} {PASSWORD}"))?;
        Ok(stage)
    }

    /// Sends `command`, gives its untagged lines; an error unless `OK`.
    pub(super) fn run(&mut self, command: &str) -> Result<Vec<String>, String> {
        self.next += 1;
        let tag = format!("b{}", self.next);
        self.writer
            .write_all(format!("{tag} {command}\r\n").as_bytes())
            .map_err(|e| format!("cannot send `{command}`: {e}"))?;
        let mut lines = Vec::new();
        loop {
            let line = self.line()?;
            if let Some(status) = line.strip_prefix(&format!("{tag} ")) {
                return if status.starts_with("OK") {
                    Ok(lines)
                } else {
                    Err(format!("Dovecot answered `{command}` with `{status}`"))
                };
            }
            lines.push(line);
        }
    }

    fn line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => Err("Dovecot closed the connection".to_owned()),
            Ok(_) => Ok(line.trim_end().to_owned()),
            Err(e) => Err(format!("Dovecot said nothing: {e}")),
        }
    }

    /// Selects `mailbox` (Dovecot's name): its UIDVALIDITY and every
    /// message, with its real mailbox when it is All Mail.
    pub(super) fn select(&mut self, mailbox: &str) -> Result<(u32, Vec<Message>), String> {
        let lines = self.run(&format!("SELECT \"{mailbox}\""))?;
        let validity = lines
            .iter()
            .find_map(|l| {
                let rest = l.split("[UIDVALIDITY ").nth(1)?;
                rest.split(']').next()?.parse().ok()
            })
            .ok_or_else(|| format!("no UIDVALIDITY in {mailbox}: {lines:?}"))?;
        let exists = lines
            .iter()
            .any(|l| l.ends_with(" EXISTS") && l != "* 0 EXISTS");
        if !exists {
            return Ok((validity, Vec::new()));
        }
        let items = if mailbox == crate::dovecot::ALL_MAIL {
            "UID MODSEQ FLAGS X-GUID X-MAILBOX"
        } else {
            "UID MODSEQ FLAGS X-GUID"
        };
        let lines = self.run(&format!("UID FETCH 1:* ({items})"))?;
        let messages = lines.iter().filter_map(|l| message(l, mailbox)).collect();
        Ok((validity, messages))
    }
}

/// `* N FETCH (…)`'s message; `None` for another line.
fn message(line: &str, selected: &str) -> Option<Message> {
    let rest = line.strip_prefix("* ")?;
    let (seq, rest) = rest.split_once(' ')?;
    if !rest.starts_with("FETCH (") {
        return None;
    }
    let bytes = line.as_bytes();
    let mut at = line.find('(')? + 1;
    let mut out = Message {
        seq: seq.parse().ok()?,
        uid: 0,
        modseq: 0,
        flags: Vec::new(),
        guid: String::new(),
        mailbox: selected.to_owned(),
    };
    while at < bytes.len() && bytes[at] != b')' {
        if bytes[at] == b' ' {
            at += 1;
            continue;
        }
        let name_end = word_end(bytes, at)?;
        let value = name_end + 1;
        let end = value_end(bytes, value)?;
        let text = &line[value..end];
        match line[at..name_end].to_ascii_uppercase().as_str() {
            "UID" => out.uid = text.parse().ok()?,
            "MODSEQ" => out.modseq = text.trim_matches(['(', ')']).parse().ok()?,
            "FLAGS" => {
                out.flags = flag_list(text.as_bytes())?
                    .into_iter()
                    .filter(|f| f != "\\Recent")
                    .collect();
            }
            "X-GUID" => out.guid = astring(text.as_bytes())?,
            "X-MAILBOX" => out.mailbox = astring(text.as_bytes())?,
            _ => {}
        }
        at = end;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fetch_line_is_a_message() {
        let m = message(
            "* 2 FETCH (UID 4 MODSEQ (6) FLAGS (\\Seen \\Recent foo) \
             X-GUID 17.M1.host,S=2 X-MAILBOX \"Archive\")",
            "Virtual/All",
        )
        .unwrap();
        assert_eq!((m.seq, m.uid, m.modseq), (2, 4, 6));
        assert_eq!(m.flags, ["\\Seen", "foo"]);
        assert_eq!(m.guid, "17.M1.host,S=2");
        assert_eq!(m.mailbox, "Archive");
        assert!(message("* 3 EXISTS", "INBOX").is_none());
    }
}
