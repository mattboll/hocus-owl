//! Authentication (section 6's first check): what the account's own
//! server says it checked, from its `Authentication-Results` (RFC 8601).
//! Gmail's is the topmost field of `mx.google.com`; elsewhere the topmost
//! whose authserv-id names the IMAP server's domain, and only above every
//! `Received` field (the last hop added it: a sender's forged one is always
//! under a `Received`, even when the server adds none of its own). Any
//! other field is ignored.

/// SPF, DKIM and DMARC as the account's own server judged them, each its
/// result in lower case (`pass`, `fail`, `softfail`, `none`…); `None` when
/// its field does not name the method.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Auth {
    pub spf: Option<String>,
    pub dkim: Option<String>,
    pub dmarc: Option<String>,
}

/// Gmail's authserv-id.
pub const GMAIL: &str = "mx.google.com";

/// The results that say a check failed. `softfail` is SPF's "probably
/// not authorised"; `none`, `neutral` and the errors say nothing either
/// way.
const FAILING: [&str; 2] = ["fail", "softfail"];

impl Auth {
    fn methods(&self) -> [(&'static str, Option<&str>); 3] {
        [
            ("spf", self.spf.as_deref()),
            ("dkim", self.dkim.as_deref()),
            ("dmarc", self.dmarc.as_deref()),
        ]
    }

    /// The methods that failed, each with its result: what the window
    /// names.
    pub fn failing(&self) -> Vec<(&'static str, &str)> {
        self.methods()
            .into_iter()
            .filter_map(|(method, result)| Some((method, result?)))
            .filter(|(_, result)| FAILING.contains(result))
            .collect()
    }

    pub fn fails(&self) -> bool {
        !self.failing().is_empty()
    }

    /// DMARC passes for the mail's From (CONT-07: remote images "always"
    /// for its sender are offered only then).
    pub fn dmarc_passes(&self) -> bool {
        self.dmarc.as_deref() == Some("pass")
    }

    /// As the store keeps it: `spf=pass dkim=none dmarc=fail`, the
    /// methods named only.
    pub fn to_column(&self) -> String {
        self.methods()
            .into_iter()
            .filter_map(|(method, result)| Some(format!("{method}={}", result?)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// What [`Auth::to_column`] wrote; anything else in it is left out.
    pub fn from_column(column: &str) -> Auth {
        let mut auth = Auth::default();
        for (method, result) in column.split_whitespace().filter_map(|p| p.split_once('=')) {
            let slot = match method {
                "spf" => &mut auth.spf,
                "dkim" => &mut auth.dkim,
                "dmarc" => &mut auth.dmarc,
                _ => continue,
            };
            *slot = result_of(result);
        }
        auth
    }
}

/// A result as kept: a token of letters, digits and `-`, lower case.
fn result_of(written: &str) -> Option<String> {
    let token = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (!written.is_empty() && written.chars().all(token)).then(|| written.to_ascii_lowercase())
}

/// The account's own server's results in `message`.
#[cfg(feature = "mime")]
pub(crate) fn of_message(message: &owl_mime::Message, server: &crate::Server) -> Option<Auth> {
    use crate::links::registrable;

    let fields = &message.authentication_results;
    let found = match server {
        crate::Server::Gmail => {
            owl_mime::authentication_where(fields, |by| by.eq_ignore_ascii_case(GMAIL))
        }
        crate::Server::Imap { host } => {
            let ours = registrable(host);
            let on_top = fields
                .get(..message.authentication_results_on_top)
                .unwrap_or(fields);
            owl_mime::authentication_where(on_top, |by| registrable(by) == ours)
        }
    }?;
    Some(Auth {
        spf: found.spf.as_deref().and_then(result_of),
        dkim: found.dkim.as_deref().and_then(result_of),
        dmarc: found.dmarc.as_deref().and_then(result_of),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_reads_back() {
        let auth = Auth {
            spf: Some("softfail".into()),
            dkim: None,
            dmarc: Some("fail".into()),
        };
        assert_eq!(auth.to_column(), "spf=softfail dmarc=fail");
        assert_eq!(Auth::from_column(&auth.to_column()), auth);
        assert_eq!(auth.failing(), [("spf", "softfail"), ("dmarc", "fail")]);
        assert!(!auth.dmarc_passes());
        let passing = Auth::from_column("spf=pass dkim=pass dmarc=pass");
        assert!(!passing.fails());
        assert!(passing.dmarc_passes());
        assert_eq!(Auth::from_column("").to_column(), "");
    }
}
