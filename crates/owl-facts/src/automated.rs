//! Automated mail (section 14): a program or a list sent it, by standard
//! headers only. `Auto-Submitted` other than `no` (RFC 3834), a `List-Id`
//! (RFC 2919), a `List-Unsubscribe` (RFC 2369), `Precedence` bulk, list or
//! junk, or a no-reply local part (`no-reply.txt`). Its fold is its list,
//! else its sender.

const NO_REPLY: &str = include_str!("no-reply.txt");

/// `Precedence` values that mean many recipients, or a program.
#[cfg(feature = "mime")]
const BULK: [&str; 3] = ["bulk", "list", "junk"];

/// Whether `automation`'s fields, or the sender's address `from`, say a
/// program or a list sent the mail.
#[cfg(feature = "mime")]
pub(crate) fn automated(automation: &owl_mime::Automation, from: Option<&str>) -> bool {
    let token = |value: &str| {
        value
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    };
    automation
        .auto_submitted
        .as_deref()
        .is_some_and(|v| token(v) != "no")
        || automation.list_id.is_some()
        || automation.list_unsubscribe
        || automation
            .precedence
            .as_deref()
            .is_some_and(|v| BULK.contains(&token(v).as_str()))
        || from.is_some_and(no_reply)
}

/// Whether an address's local part says no one reads the replies.
pub fn no_reply(address: &str) -> bool {
    let local = address.rsplit_once('@').map_or(address, |(local, _)| local);
    let local = local.split('+').next().unwrap_or_default();
    let squeezed: String = local
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    NO_REPLY
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|word| squeezed.contains(word))
}

/// The fold of an automated mail: its list (the `List-Id`'s id, titled by
/// its phrase), else its sender's address; titled, when the list names
/// none, by the sender's display name, else the address.
#[cfg(feature = "mime")]
pub(crate) fn fold(
    automation: &owl_mime::Automation,
    from: Option<&owl_mime::Address>,
) -> Option<crate::Fold> {
    let (list, phrase) = automation
        .list_id
        .as_deref()
        .map(list_id)
        .unwrap_or_default();
    let address = from.map(|a| a.address.trim().to_lowercase());
    let source = list.or_else(|| address.clone())?;
    let title = phrase
        .or_else(|| from.and_then(|a| a.name.clone()))
        .or(address)
        .unwrap_or_else(|| source.clone());
    Some(crate::Fold { source, title })
}

/// A `List-Id`'s id, lower case, and its phrase: `Lettre de Colibri
/// <lettre.colibri.example>`. Without angle brackets, the whole value is
/// the id.
#[cfg(feature = "mime")]
fn list_id(value: &str) -> (Option<String>, Option<String>) {
    let (phrase, id) = match value.rsplit_once('<') {
        Some((phrase, rest)) => (phrase, rest.split('>').next().unwrap_or_default()),
        None => ("", value),
    };
    let id = id.trim().to_lowercase();
    let phrase = phrase.trim();
    let phrase = phrase
        .strip_prefix('"')
        .and_then(|p| p.strip_suffix('"'))
        .map_or_else(|| phrase.to_owned(), |p| p.replace("\\\"", "\""));
    let phrase = phrase.trim();
    (
        (!id.is_empty()).then_some(id),
        (!phrase.is_empty()).then(|| phrase.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_reply_local_parts() {
        for address in [
            "no-reply@billing.example",
            "noreply+42@x.example",
            "Do_Not_Reply@x.example",
            "ne-pas-repondre@factures.example",
            "invoices-noreply@x.example",
        ] {
            assert!(no_reply(address), "{address}");
        }
        for address in [
            "noemie.reply@studio.example",
            "reply@x.example",
            "nora@x.example",
            "x@noreply.example",
        ] {
            assert!(!no_reply(address), "{address}");
        }
    }

    #[cfg(feature = "mime")]
    #[test]
    fn list_ids() {
        assert_eq!(
            list_id("\"Lettre \\\"Colibri\\\"\" <Lettre.Colibri.example>"),
            (
                Some("lettre.colibri.example".into()),
                Some("Lettre \"Colibri\"".into())
            )
        );
        assert_eq!(
            list_id("<dev.lists.example>"),
            (Some("dev.lists.example".into()), None)
        );
        assert_eq!(
            list_id("dev.lists.example"),
            (Some("dev.lists.example".into()), None)
        );
        assert_eq!(list_id("Nameless <>"), (None, Some("Nameless".into())));
    }
}
