//! What the add sheet says of an account's survey: its mails and their
//! size, and "Avant de copier"'s facts, for the view and screen readers.

use owl_words::{Lang, add as words, number};

use super::Added;
use crate::desktop::Desktop;
use crate::ui::facts::Tone;

/// "48 213 mails, 21 Go".
pub(in crate::sheets) fn mails_size(lang: Lang, messages: u64, bytes: u64) -> String {
    words::mails_size(
        lang,
        words::MailsSize {
            n: messages,
            count: number::grouped(lang, messages),
            size: number::size(lang, bytes),
        },
    )
}

fn mails(lang: Lang, messages: u64) -> String {
    words::mails(
        lang,
        words::Mails {
            n: messages,
            count: number::grouped(lang, messages),
        },
    )
}

/// One of "Avant de copier"'s facts: its key, its value, its tone; the
/// one saying nothing changes on the server, in two weights.
pub(super) struct BeforeFact {
    pub(super) key: String,
    pub(super) value: String,
    pub(super) tone: Option<Tone>,
    /// The value's bold lead ("Rien ne change"), before `value`.
    pub(super) lead: Option<String>,
}

/// "Avant de copier"'s facts (S1): what, where, the space, the time of
/// each phase under the budget, nothing changes on the server, its
/// storage, what Gmail hides; for the view and for screen readers.
pub(super) fn before_said(lang: Lang, desktop: &Desktop, added: &Added) -> Vec<BeforeFact> {
    let facts = &added.facts;
    let fact = |key: &str, value: String| BeforeFact {
        key: key.to_owned(),
        value,
        tone: None,
        lead: None,
    };
    let what = if facts.gmail {
        words::what_gmail(
            lang,
            words::WhatGmail {
                mails: mails(lang, facts.messages),
                junk: mails(lang, facts.junk_messages),
            },
        )
    } else {
        words::what_server(
            lang,
            words::WhatServer {
                mails: mails(lang, facts.messages),
                junk: mails(lang, facts.junk_messages),
            },
        )
    };
    let path = desktop.show(&added.store);
    let location = match facts.free_disk {
        Some(free) => words::location_disk(
            lang,
            words::LocationDisk {
                path,
                free: number::size(lang, free),
            },
        ),
        None => words::location_only(lang, path),
    };
    let time = words::time_value(
        lang,
        words::TimeValue {
            recent: mails_size(lang, facts.recent_messages, facts.recent_bytes),
            recent_time: number::duration(lang, facts.recent_seconds),
            all_time: owl_words::copy_days::total(
                lang,
                facts.all_seconds,
                facts.budget,
                facts.gmail,
            ),
        },
    );
    let safe_key = if facts.gmail {
        words::ON_GMAIL
    } else {
        words::ON_SERVER
    };
    let mut rows = vec![
        fact(words::WHAT.get(lang), what),
        fact(words::LOCATION.get(lang), location),
        fact(
            words::SIZE.get(lang),
            words::size_value(lang, number::size(lang, facts.bytes)),
        ),
        fact(words::TIME.get(lang), time),
        BeforeFact {
            tone: Some(Tone::Safe),
            lead: Some(words::NOTHING_CHANGES.get(lang).to_owned()),
            ..fact(safe_key.get(lang), words::ONLY_READS.get(lang).to_owned())
        },
    ];
    if let Some(quota) = facts.quota
        && quota.limit > 0
    {
        let used = number::size(lang, quota.used);
        let limit = number::size(lang, quota.limit);
        let full = quota.used.saturating_mul(10) > quota.limit.saturating_mul(9);
        rows.push(if full {
            let percent = (quota.used.saturating_mul(100) / quota.limit).min(100);
            BeforeFact {
                tone: Some(Tone::Warning),
                ..fact(
                    words::STORAGE.get(lang),
                    words::storage_full(
                        lang,
                        words::StorageFull {
                            percent,
                            used,
                            limit,
                        },
                    ),
                )
            }
        } else {
            fact(
                words::STORAGE.get(lang),
                words::storage_value(lang, words::StorageValue { used, limit }),
            )
        });
    }
    for warning in &facts.warnings {
        let said = match warning.as_str() {
            "all_mail_hidden" => words::ALL_MAIL_HIDDEN,
            "folder_limit" => words::FOLDER_LIMIT,
            _ => continue,
        };
        rows.push(BeforeFact {
            tone: Some(Tone::Warning),
            ..fact(words::WARNING.get(lang), said.get(lang).to_owned())
        });
    }
    rows
}
