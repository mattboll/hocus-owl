//! How a mail lets its reader unsubscribe (gmail-misses.md section 1.2):
//! the safest way it offers, in Gmail's order. One-click (RFC 8058) only
//! where the account's own server vouches for a DKIM signature covering
//! both header fields; else by mail (RFC 6068); else the sender's page.
//! Not offered on mail the user sent, whose authentication failed or that
//! has a deceptive link: the window and the daemon add what the facts
//! cannot see (Spam, a header-only copy, a read-only account).

use serde::{Deserialize, Serialize};

/// The way, as the store keeps it (`messages.unsubscribe`, JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "way", rename_all = "snake_case")]
pub enum Unsubscribe {
    #[default]
    None,
    /// A POST of `List-Unsubscribe=One-Click` to `uri`, an `https` URI.
    OneClick { uri: String },
    /// A mail to `to`, with the URI's subject and body only.
    Mail {
        to: String,
        subject: Option<String>,
        body: Option<String>,
    },
    /// The sender's page, opened in the browser: nothing sent by us.
    Page { uri: String },
}

impl Unsubscribe {
    pub fn is_none(&self) -> bool {
        matches!(self, Unsubscribe::None)
    }

    /// The column's value: `None` for `None`.
    pub fn to_column(&self) -> Option<String> {
        if self.is_none() {
            return None;
        }
        serde_json::to_string(self).ok()
    }

    /// A column read back; anything unreadable offers nothing.
    pub fn from_column(column: Option<&str>) -> Unsubscribe {
        column
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or_default()
    }
}

/// The way `message` offers; `refused` when it is not offered at all (the
/// user sent it, its authentication failed, a deceptive link).
#[cfg(feature = "mime")]
pub(crate) fn of_message(
    message: &owl_mime::Message,
    server: &crate::Server,
    refused: bool,
) -> Unsubscribe {
    let automation = &message.automation;
    if refused || automation.unsubscribe_uris.is_empty() {
        return Unsubscribe::None;
    }
    let https = automation.unsubscribe_uris.iter().find(|u| {
        u.get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    });
    if let Some(uri) = https
        && automation.unsubscribe_one_click
        && vouched(message, server)
    {
        return Unsubscribe::OneClick { uri: uri.clone() };
    }
    let mail = automation.unsubscribe_uris.iter().find_map(|u| mailto(u));
    if let Some(mail) = mail {
        return mail;
    }
    match https {
        Some(uri) => Unsubscribe::Page { uri: uri.clone() },
        None => Unsubscribe::None,
    }
}

/// Gmail's own results say `dkim=pass` for a domain whose signature
/// covers both fields (RFC 8058 section 4). A plain server's results are
/// not trusted for this: no one-click there.
#[cfg(feature = "mime")]
fn vouched(message: &owl_mime::Message, server: &crate::Server) -> bool {
    if !matches!(server, crate::Server::Gmail) {
        return false;
    }
    let Some(found) = owl_mime::authentication_where(&message.authentication_results, |by| {
        by.eq_ignore_ascii_case(crate::auth::GMAIL)
    }) else {
        return false;
    };
    message.dkim_signatures.iter().any(|s| {
        found.dkim_passed.contains(&s.domain)
            && ["list-unsubscribe", "list-unsubscribe-post"]
                .iter()
                .all(|h| s.headers.iter().any(|signed| signed == h))
    })
}

#[cfg(feature = "mime")]
/// A `mailto:` URI's address, subject and body (RFC 6068); every other
/// field dropped. `None` without an address.
fn mailto(uri: &str) -> Option<Unsubscribe> {
    if !uri.get(..7)?.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    let rest = uri.get(7..)?;
    let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
    let to = decode(to)?;
    let to = to.trim();
    if to.is_empty() || !to.contains('@') || to.contains(',') {
        return None;
    }
    let mut subject = None;
    let mut body = None;
    for pair in query.split('&') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "subject" => subject = decode(value),
            "body" => body = decode(value),
            _ => {}
        }
    }
    Some(Unsubscribe::Mail {
        to: to.to_owned(),
        subject,
        body,
    })
}

#[cfg(feature = "mime")]
/// Percent-decoded as UTF-8; `None` when it is not.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mailto_keeps_subject_and_body_only() {
        assert_eq!(
            mailto(
                "mailto:stop%2Bme@lists.example?subject=D%C3%A9sabonner&cc=x@y.example&body=please"
            ),
            Some(Unsubscribe::Mail {
                to: "stop+me@lists.example".into(),
                subject: Some("Désabonner".into()),
                body: Some("please".into()),
            })
        );
        assert_eq!(mailto("mailto:?subject=x"), None);
        assert_eq!(mailto("mailto:a@x.example,b@x.example"), None);
    }

    #[test]
    fn a_column_reads_back() {
        let way = Unsubscribe::OneClick {
            uri: "https://news.example/u?t=1".into(),
        };
        assert_eq!(Unsubscribe::from_column(way.to_column().as_deref()), way);
        assert_eq!(Unsubscribe::None.to_column(), None);
        assert_eq!(
            Unsubscribe::from_column(Some("{garbage")),
            Unsubscribe::None
        );
    }
}
