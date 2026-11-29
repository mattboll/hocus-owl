//! What the window says of the background process's refusals: the
//! catalogue's words for each code (the daemon's own words are the CLI's,
//! in English).

use owl_link::{CallError, Problem, code};
use owl_words::{Lang, refusal};

/// The window's own code: the link failed, or there is none.
pub const LINK: &str = "link";

/// A request's failure: the background process's refusal, or the link's
/// own, under the code [`LINK`].
pub fn problem(error: CallError) -> Problem {
    match error {
        CallError::Answer(problem) => problem,
        CallError::Link(e) => Problem::new(LINK, e.to_string()),
    }
}

/// `problem` in the user's language, by its code. A refused sign-in's
/// code is its reason, which the sign-in's own words say (`sign_in`).
pub fn refusal(lang: Lang, problem: &Problem) -> &'static str {
    let text = match problem.code.as_str() {
        code::PROTOCOL => refusal::PROTOCOL,
        code::NO_SUCH_ACCOUNT => refusal::NO_SUCH_ACCOUNT,
        code::ACCOUNT_ERROR => refusal::ACCOUNT_ERROR,
        code::STORE_ERROR => refusal::STORE_ERROR,
        code::STOPPING => refusal::STOPPING,
        code::BAD_ACCOUNT => refusal::BAD_ACCOUNT,
        code::NOT_SIGNED_IN => refusal::NOT_SIGNED_IN,
        code::SURVEY_FAILED => refusal::SURVEY_FAILED,
        code::KEYRING => refusal::KEYRING,
        code::CONFIG => refusal::CONFIG,
        code::NO_SUCH_CONVERSATION => refusal::NO_SUCH_CONVERSATION,
        code::KEPT => refusal::KEPT,
        code::NOT_KEPT => refusal::NOT_KEPT,
        code::NO_SUCH_ATTEMPT => refusal::NO_SUCH_ATTEMPT,
        code::BAD_SETTING => refusal::BAD_SETTING,
        code::IMAGES_REFUSED => refusal::IMAGES_REFUSED,
        code::NOT_CONNECTED => refusal::NOT_CONNECTED,
        code::ERASE_FAILED => refusal::ERASE_FAILED,
        code::NOT_ON_SERVER => refusal::NOT_ON_SERVER,
        code::DISK_FULL => refusal::DISK_FULL,
        code::NOTHING_TO_UNDO => refusal::NOTHING_TO_UNDO,
        code::NO_MESSAGES => refusal::NO_MESSAGES,
        code::NO_SUCH_DRAFT => refusal::NO_SUCH_DRAFT,
        code::NO_SUCH_ATTACHMENT => refusal::NO_SUCH_ATTACHMENT,
        code::NOT_NOW => refusal::NOT_NOW,
        code::TOO_LARGE => refusal::TOO_LARGE,
        code::BAD_FILE => refusal::BAD_FILE,
        code::NOT_COPIED => refusal::NOT_COPIED,
        code::CANNOT_SEND => refusal::CANNOT_SEND,
        code::NO_SUCH_ENTRY => refusal::NO_SUCH_ENTRY,
        code::GMAIL_ONLY => refusal::GMAIL_ONLY,
        code::NO_SMTP => refusal::NO_SMTP,
        code::MICROSOFT => refusal::MICROSOFT,
        code::SMTP_SILENT => refusal::SMTP_SILENT,
        "smtp_no_tls" => refusal::SMTP_NO_TLS,
        "smtp_no_plain" => refusal::SMTP_NO_PLAIN,
        "smtp_certificate" => refusal::SMTP_CERTIFICATE,
        // The reader's words: the link is refused whole, as there.
        code::BAD_MAILTO => owl_words::reader::MAILTO_MALFORMED,
        _ => refusal::OTHER,
    };
    text.get(lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_of_the_window_requests_have_words() {
        for asked in [
            code::IMAGES_REFUSED,
            code::NOT_KEPT,
            code::KEPT,
            code::NOT_CONNECTED,
            // The composer's and the outbox's.
            code::NO_SUCH_DRAFT,
            code::TOO_LARGE,
            code::BAD_FILE,
            code::CANNOT_SEND,
            code::GMAIL_ONLY,
            code::NO_SMTP,
            code::MICROSOFT,
            code::SMTP_SILENT,
            "smtp_no_tls",
            "smtp_no_plain",
            "smtp_certificate",
            code::BAD_MAILTO,
            code::NO_SUCH_ENTRY,
            code::NOT_NOW,
        ] {
            let problem = Problem::new(asked, "English words");
            for lang in Lang::ALL {
                assert_ne!(refusal(lang, &problem), refusal::OTHER.get(lang), "{asked}");
            }
        }
        assert_eq!(
            refusal(Lang::French, &Problem::new("new_code", "x")),
            "Hocus Owl n’a pas pu le faire."
        );
    }
}
