//! What a notification says (daily-use.md, sections 1.2 to 1.4): who
//! writes and the subject, never the text, an address or an attachment;
//! the sender alone for a conversation set apart; many at once, one for
//! the account; the short one a button leaves, with its Annuler. And
//! (sections 4.2 and 5.2) an account to sign in again, with what waits on
//! it; a send stuck or refused: never an address, nor the server's words.

use chrono::{Local, TimeZone};
use owl_store::{StuckSend, ToTell, Unsent};
use owl_types::{OutboxState, Reason};
use owl_words::Lang;

/// A body is cut at this many characters.
const BODY_CHARS: usize = 120;
/// The senders a grouped notification names.
const NAMED: usize = 3;

/// What one notification says, and its buttons (key, label).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub summary: String,
    pub body: String,
    pub buttons: Vec<(&'static str, String)>,
    /// Never in the bell: the short one after a button.
    pub transient: bool,
    /// The freedesktop category.
    pub category: &'static str,
}

/// The keys of the actions, as the server sends them back.
pub mod key {
    /// The click on the notification itself.
    pub const OPEN: &str = "default";
    pub const LATER: &str = "later";
    pub const ARCHIVE: &str = "archive";
    pub const UNDO: &str = "undo";
    pub const RECONNECT: &str = "reconnect";
}

/// The freedesktop categories hocus-owl's notifications are in.
pub mod category {
    pub const MAIL: &str = "email.arrived";
    pub const SIGN_IN: &str = "network.error";
    pub const STUCK: &str = "email";
}

/// "Perso : à reconnecter": the reason in the catalogue's words, naming no
/// address; then what waits on it; "Se reconnecter".
pub fn sign_in(name: &str, reason: Reason, gmail: bool, unsent: Unsent, lang: Lang) -> Note {
    use owl_words::notify as w;
    let why = match reason {
        Reason::GoaMissing => w::SIGN_IN_GOA_MISSING.get(lang).to_owned(),
        Reason::GoaMailOff => w::SIGN_IN_GOA_MAIL_OFF.get(lang).to_owned(),
        Reason::PasswordRefused => w::sign_in_password_refused(lang, service(gmail, lang)),
        Reason::AppPasswordRequired => w::sign_in_app_password_required(lang, service(gmail, lang)),
        _ => w::SIGN_IN_GOA_ATTENTION.get(lang).to_owned(),
    };
    let waits = match (unsent.sends, unsent.gestures) {
        (0, 0) => None,
        (0, g) => Some(w::gestures_wait(lang, g)),
        (s, 0) => Some(w::sends_wait(lang, s)),
        (s, g) => Some(w::both_wait(
            lang,
            w::BothWait {
                sends: owl_words::triage::sends_n(lang, s),
                gestures: owl_words::triage::gestures_n(lang, g),
            },
        )),
    };
    let body = match waits {
        Some(waits) => format!("{why} {waits}"),
        None => why,
    };
    Note {
        summary: w::sign_in(lang, name),
        body: escaped(&body),
        buttons: vec![(key::RECONNECT, w::RECONNECT.get(lang).to_owned())],
        transient: false,
        category: category::SIGN_IN,
    }
}

/// "Pas parti : ton message à Gérard Lenoir et 2 autres" (" · Travail"
/// when two or more accounts send), its subject and why, no button: what
/// to do is chosen in the window, where the bar says it.
pub fn stuck(send: &StuckSend, account: Option<&str>, gmail: bool, lang: Lang) -> Note {
    use owl_words::notify as w;
    let to = if send.others > 0 {
        w::senders_more(
            lang,
            w::SendersMore {
                n: send.others,
                names: send.to.as_str(),
            },
        )
    } else {
        send.to.clone()
    };
    // Uncertain where nothing can be looked for (a plain server that does
    // not file its own copy): it may have left, so not "Pas parti".
    let unsure = send.state == OutboxState::Unknown;
    let mut summary = if unsure {
        w::stuck_unsure(lang, to)
    } else {
        w::stuck(lang, to)
    };
    if let Some(account) = account {
        summary = format!("{summary} · {account}");
    }
    let why = match send.state {
        OutboxState::NotFound => w::STUCK_NOT_FOUND.get(lang).to_owned(),
        OutboxState::Unknown => w::stuck_maybe_left(lang, service(gmail, lang)),
        _ => w::stuck_refused(lang, service(gmail, lang)),
    };
    let subject = cut(&send.subject);
    let body = if subject.is_empty() {
        why
    } else {
        format!("{subject} · {why}")
    };
    Note {
        summary,
        body: escaped(&body),
        buttons: Vec::new(),
        transient: false,
        category: category::STUCK,
    }
}

/// Who refused: Gmail by its name, any other server by the catalogue's word.
fn service(gmail: bool, lang: Lang) -> &'static str {
    if gmail {
        "Gmail"
    } else {
        owl_words::notify::SERVER.get(lang)
    }
}

/// One conversation's: "Gérard Lenoir · Travail" when `account` is named
/// (two or more accounts notify), its subject unless set apart, "Dans 3 h"
/// and "Ranger".
pub fn conversation(told: &ToTell, account: Option<&str>, lang: Lang) -> Note {
    let sender = if told.sender.is_empty() {
        account.unwrap_or_default().to_owned()
    } else {
        told.sender.clone()
    };
    let summary = match account {
        Some(account) => format!("{sender} · {account}"),
        None => sender,
    };
    Note {
        summary,
        body: subject(told),
        buttons: vec![
            (key::LATER, owl_words::notify::LATER.get(lang).to_owned()),
            (
                key::ARCHIVE,
                owl_words::notify::ARCHIVE.get(lang).to_owned(),
            ),
        ],
        transient: false,
        category: category::MAIL,
    }
}

/// Many at once in one account: "Travail : 5 mails importants", the first
/// three senders, no button.
pub fn grouped(account: &str, told: &[ToTell], lang: Lang) -> Note {
    let mut senders: Vec<&str> = Vec::new();
    for t in told {
        if !t.sender.is_empty() && !senders.contains(&t.sender.as_str()) {
            senders.push(&t.sender);
        }
    }
    let named = senders
        .iter()
        .take(NAMED)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    let body = if senders.len() > NAMED {
        owl_words::notify::senders_more(
            lang,
            owl_words::notify::SendersMore {
                n: (senders.len() - NAMED) as u64,
                names: named,
            },
        )
    } else {
        named
    };
    Note {
        summary: owl_words::notify::many(
            lang,
            owl_words::notify::Many {
                n: told.len() as u64,
                name: account,
            },
        ),
        body: escaped(&body),
        buttons: Vec::new(),
        transient: false,
        category: category::MAIL,
    }
}

/// After "Dans 3 h": "Revient à 11:52", or "Revient demain 0:30" past
/// midnight; the subject; Annuler.
pub fn back(until: i64, now: i64, body: &str, lang: Lang) -> Note {
    let (Some(at), Some(today)) = (
        Local.timestamp_opt(until, 0).single(),
        Local.timestamp_opt(now, 0).single(),
    ) else {
        return undo_note(String::new(), body, lang);
    };
    let time = at.format("%-H:%M").to_string();
    let summary = if at.date_naive() == today.date_naive() {
        owl_words::notify::back_at(lang, time)
    } else {
        owl_words::notify::back_tomorrow(lang, time)
    };
    undo_note(summary, body, lang)
}

/// After "Ranger": "Lue et rangée", the subject, Annuler.
pub fn archived(body: &str, lang: Lang) -> Note {
    undo_note(owl_words::notify::ARCHIVED.get(lang).to_owned(), body, lang)
}

fn undo_note(summary: String, body: &str, lang: Lang) -> Note {
    Note {
        summary,
        body: body.to_owned(),
        buttons: vec![(key::UNDO, owl_words::notify::UNDO.get(lang).to_owned())],
        transient: true,
        category: category::MAIL,
    }
}

/// The body a conversation's notification shows: its subject, cut and
/// escaped; nothing for one set apart.
pub fn subject(told: &ToTell) -> String {
    if told.apart {
        return String::new();
    }
    escaped(&cut(&told.subject))
}

/// A subject cut at [`BODY_CHARS`].
fn cut(subject: &str) -> String {
    if subject.chars().count() > BODY_CHARS {
        let mut cut: String = subject.chars().take(BODY_CHARS - 1).collect();
        cut.push('…');
        cut
    } else {
        subject.to_owned()
    }
}

/// Text in a body the server may read as markup: said as written.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// "Dans 3 h": three hours from `now`, to the minute.
pub fn in_three_hours(now: i64) -> i64 {
    now - now.rem_euclid(60) + 3 * 3600
}

#[cfg(test)]
mod tests {
    use owl_types::{ConversationId, LocalId};

    use super::*;

    fn told(sender: &str, subject: &str, apart: bool) -> ToTell {
        ToTell {
            conversation: ConversationId::Message(LocalId(1)),
            messages: vec![LocalId(1)],
            sender: sender.to_owned(),
            subject: subject.to_owned(),
            apart,
            date: 0,
            returned: false,
        }
    }

    #[test]
    fn a_conversation_says_who_and_the_subject_never_more() {
        let gerard = told("Gérard Lenoir", "Le devis <final> & signé", false);
        let note = conversation(&gerard, Some("Travail"), Lang::French);
        assert_eq!(note.summary, "Gérard Lenoir · Travail");
        assert_eq!(note.body, "Le devis &lt;final&gt; &amp; signé");
        assert_eq!(
            note.buttons,
            [
                ("later", "Dans 3 h".to_owned()),
                ("archive", "Ranger".to_owned())
            ]
        );
        assert!(!note.transient);
        let alone = conversation(&gerard, None, Lang::English);
        assert_eq!(alone.summary, "Gérard Lenoir");
        assert_eq!(alone.buttons[0].1, "In 3 h");

        let secret = conversation(
            &told("Banque", "Votre code : 4521", true),
            None,
            Lang::French,
        );
        assert_eq!(
            (secret.summary.as_str(), secret.body.as_str()),
            ("Banque", "")
        );

        let long = told("Ada", &"a".repeat(300), false);
        assert_eq!(subject(&long).chars().count(), 120);
        assert!(subject(&long).ends_with('…'));
    }

    #[test]
    fn many_at_once_name_three_senders_and_no_button() {
        let all = [
            told("Gérard Lenoir", "1", false),
            told("Sophie Garnier", "2", false),
            told("Gérard Lenoir", "3", false),
            told("Hélène Vauquois", "4", false),
            told("Malik Benali", "5", false),
            told("Claire Dumas", "6", false),
        ];
        let note = grouped("Travail", &all[..5], Lang::French);
        assert_eq!(note.summary, "Travail\u{202F}: 5 mails importants");
        assert_eq!(
            note.body,
            "Gérard Lenoir, Sophie Garnier, Hélène Vauquois et 1 autre"
        );
        assert!(note.buttons.is_empty());
        let note = grouped("Work", &all, Lang::English);
        assert_eq!(note.summary, "Work: 6 important mails");
        assert_eq!(
            note.body,
            "Gérard Lenoir, Sophie Garnier, Hélène Vauquois and 2 others"
        );
    }

    #[test]
    fn three_hours_on_to_the_minute_said_by_its_day() {
        // 8:52:31 UTC (the tests' zone) on 2026-11-26.
        let at = 1_795_683_151;
        let until = in_three_hours(at);
        assert_eq!(until % 60, 0);
        assert_eq!(until - (at - at % 60), 3 * 3600);
        let note = back(until, at, "Le devis", Lang::French);
        assert_eq!(note.summary, "Revient à 11:52");
        assert_eq!(note.body, "Le devis");
        assert_eq!(note.buttons, [("undo", "Annuler".to_owned())]);
        assert!(note.transient);
        // 21:30: tomorrow 0:30.
        let evening = at - at % 86_400 + 21 * 3600 + 30 * 60;
        let note = back(in_three_hours(evening), evening, "", Lang::French);
        assert_eq!(note.summary, "Revient demain 0:30");
        assert_eq!(
            back(in_three_hours(evening), evening, "", Lang::English).summary,
            "Back tomorrow 0:30"
        );
        assert_eq!(archived("x", Lang::French).summary, "Lue et rangée");
    }

    #[test]
    fn a_sign_in_says_the_account_and_why_never_the_address() {
        let none = Unsent::default();
        let note = sign_in("Perso", Reason::GoaAttention, true, none, Lang::French);
        assert_eq!(note.summary, "Perso\u{202F}: à reconnecter");
        assert_eq!(
            note.body,
            "Google demande de te reconnecter, dans les comptes en ligne de GNOME."
        );
        assert_eq!(note.buttons, [("reconnect", "Se reconnecter".to_owned())]);
        assert_eq!(note.category, "network.error");
        assert!(!note.transient);
        let waits = Unsent {
            sends: 1,
            gestures: 2,
        };
        let note = sign_in("Perso", Reason::GoaMissing, true, waits, Lang::French);
        assert_eq!(
            note.body,
            "Le compte n’est plus dans les comptes en ligne de GNOME. \
             1 message et 2 gestes attendent."
        );
        let one = Unsent {
            sends: 0,
            gestures: 1,
        };
        let note = sign_in("Perso", Reason::GoaMailOff, true, one, Lang::French);
        assert!(
            note.body.ends_with("GNOME. 1 geste attend."),
            "{}",
            note.body
        );
        let refused = sign_in("Club", Reason::PasswordRefused, false, none, Lang::French);
        assert_eq!(
            refused.body,
            "Le serveur a refusé son mot de passe d’application."
        );
        let gmail = sign_in(
            "Perso",
            Reason::AppPasswordRequired,
            true,
            none,
            Lang::French,
        );
        assert_eq!(gmail.body, "Gmail demande un mot de passe d’application.");
        let english = sign_in("Perso", Reason::GoaAttention, true, waits, Lang::English);
        assert_eq!(english.summary, "Perso: sign in again");
        assert!(english.body.ends_with("1 message and 2 gestures wait."));
        assert!(crate::signing::told(Reason::GoaAttention));
        assert!(!crate::signing::told(Reason::Connections));
    }

    #[test]
    fn a_stuck_send_says_to_whom_and_why_never_the_server_s_words() {
        let send = StuckSend {
            entry: owl_types::OutboxId(3),
            state: OutboxState::Rejected,
            to: "Gérard Lenoir".to_owned(),
            others: 0,
            subject: "Re: Devis <final>".to_owned(),
        };
        let note = stuck(&send, None, true, Lang::French);
        assert_eq!(
            note.summary,
            "Pas parti\u{202F}: ton message à Gérard Lenoir"
        );
        assert_eq!(note.body, "Re: Devis &lt;final&gt; · Gmail l’a refusé.");
        assert!(note.buttons.is_empty());
        assert_eq!(note.category, "email");
        let many = StuckSend {
            state: OutboxState::NotFound,
            others: 2,
            ..send
        };
        let note = stuck(&many, Some("Travail"), true, Lang::French);
        assert_eq!(
            note.summary,
            "Pas parti\u{202F}: ton message à Gérard Lenoir et 2 autres · Travail"
        );
        assert_eq!(
            note.body,
            "Re: Devis &lt;final&gt; · Pas trouvé dans Envoyés\u{202F}: sans doute pas parti."
        );
        let english = stuck(&many, None, false, Lang::English);
        assert_eq!(
            english.summary,
            "Not sent: your message to Gérard Lenoir and 2 others"
        );
        // Uncertain on a plain server that cannot be read: it may have left.
        let unsure = StuckSend {
            state: OutboxState::Unknown,
            ..many
        };
        let note = stuck(&unsure, Some("Club"), false, Lang::French);
        assert_eq!(
            note.summary,
            "Envoi incertain\u{202F}: ton message à Gérard Lenoir et 2 autres · Club"
        );
        assert_eq!(
            note.body,
            "Re: Devis &lt;final&gt; · Le serveur n’a pas répondu après le message\u{202F}: il est \
             peut-être parti."
        );
    }
}
