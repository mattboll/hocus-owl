//! What the window says of the background process's refusals: the
//! catalogue's words for each code (the daemon's own words are the CLI's,
//! in English).

use owl_link::{CallError, Problem};
use owl_words::{Lang, refusal};

/// A request's failure: the background process's refusal, or the link's
/// own, under the code `link`.
pub fn problem(error: CallError) -> Problem {
    match error {
        CallError::Answer(problem) => problem,
        CallError::Link(e) => Problem::new("link", e.to_string()),
    }
}

/// `problem` in the user's language, by its code. A refused sign-in's
/// code is its reason, which the sign-in's own words say (`sign_in`).
pub fn refusal(lang: Lang, problem: &Problem) -> &'static str {
    let text = match problem.code.as_str() {
        "protocol" => refusal::PROTOCOL,
        "no_such_account" => refusal::NO_SUCH_ACCOUNT,
        "account_error" => refusal::ACCOUNT_ERROR,
        "store_error" => refusal::STORE_ERROR,
        "stopping" => refusal::STOPPING,
        "bad_account" => refusal::BAD_ACCOUNT,
        "not_signed_in" => refusal::NOT_SIGNED_IN,
        "survey_failed" => refusal::SURVEY_FAILED,
        "keyring" => refusal::KEYRING,
        "config" => refusal::CONFIG,
        "no_such_conversation" => refusal::NO_SUCH_CONVERSATION,
        "kept" => refusal::KEPT,
        "not_kept" => refusal::NOT_KEPT,
        "no_such_attempt" => refusal::NO_SUCH_ATTEMPT,
        "bad_setting" => refusal::BAD_SETTING,
        "images_refused" => refusal::IMAGES_REFUSED,
        "not_connected" => refusal::NOT_CONNECTED,
        "erase_failed" => refusal::ERASE_FAILED,
        "not_on_server" => refusal::NOT_ON_SERVER,
        "disk_full" => refusal::DISK_FULL,
        "nothing_to_undo" => refusal::NOTHING_TO_UNDO,
        "no_messages" => refusal::NO_MESSAGES,
        "no_such_draft" => refusal::NO_SUCH_DRAFT,
        "no_such_attachment" => refusal::NO_SUCH_ATTACHMENT,
        "not_now" => refusal::NOT_NOW,
        "too_large" => refusal::TOO_LARGE,
        "bad_file" => refusal::BAD_FILE,
        "not_copied" => refusal::NOT_COPIED,
        "cannot_send" => refusal::CANNOT_SEND,
        "gmail_only" => refusal::GMAIL_ONLY,
        // The reader's words: the link is refused whole, as there.
        "bad_mailto" => owl_words::reader::MAILTO_MALFORMED,
        _ => refusal::OTHER,
    };
    text.get(lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_of_the_window_requests_have_words() {
        for code in [
            "images_refused",
            "not_kept",
            "kept",
            "not_connected",
            // The composer's.
            "no_such_draft",
            "too_large",
            "bad_file",
            "cannot_send",
            "gmail_only",
            "bad_mailto",
        ] {
            let problem = Problem::new(code, "English words");
            for lang in Lang::ALL {
                assert_ne!(refusal(lang, &problem), refusal::OTHER.get(lang), "{code}");
            }
        }
        assert_eq!(
            refusal(Lang::French, &Problem::new("new_code", "x")),
            "hocus-owl n’a pas pu le faire."
        );
    }
}
