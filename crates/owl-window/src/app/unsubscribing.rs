//! "Se désabonner" as the window runs it (gmail-misses.md section 1.2):
//! the press on a fold, a row or a mail's head asks the background
//! process, which holds the record; the toast says what will leave, its
//! Annuler and `z` take it back; once the hold is over, the record's state
//! is read from the store and the toast says what happened, never retried
//! by itself. The sender's page is opened in the browser, nothing sent.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use iced::Task;
use owl_facts::Unsubscribe;
use owl_link::{Problem, UnsubscribeAnswer};
use owl_store::UnsubscribeState;
use owl_types::{AccountId, LocalId};
use owl_words::unsubscribe as words;

use super::{Message, Window};
use crate::triage::Toast;

/// After the hold, how often a record still sending is looked at again.
const AGAIN: Duration = Duration::from_millis(500);
/// A record still not settled after this many looks is let go silently:
/// its toast would come too late to say anything.
const LOOKS: u32 = 120;

#[derive(Debug, Clone)]
pub enum Msg {
    /// The press: `message`'s `way`, in `account`.
    Ask {
        account: AccountId,
        message: LocalId,
        way: Unsubscribe,
    },
    /// The background process held it, or refused.
    Held {
        account: AccountId,
        message: LocalId,
        answer: Result<UnsubscribeAnswer, Problem>,
    },
    /// Annuler's answer.
    Cancelled(Result<(), Problem>),
    /// The hold is over: the record's state is read.
    Look {
        account: AccountId,
        record: i64,
        looks: u32,
    },
    State {
        account: AccountId,
        record: i64,
        looks: u32,
        state: Option<UnsubscribeState>,
    },
    /// The sender's page asked of the browser.
    Opened(Result<(), String>),
}

/// A record held or sending, as its toasts name it.
#[derive(Debug, Clone)]
struct Held {
    message: LocalId,
    by_mail: bool,
    title: String,
}

/// What unsubscribing keeps between messages.
#[derive(Debug, Default)]
pub(super) struct Unsubscribing {
    held: HashMap<(AccountId, i64), Held>,
    /// The mails whose unsubscribing is asked or held, by account: their
    /// buttons hide until the store says how it ended.
    hidden: HashMap<AccountId, HashSet<LocalId>>,
}

static NONE: LazyLock<HashSet<LocalId>> = LazyLock::new(HashSet::new);

impl Unsubscribing {
    /// The mails of `account` whose button hides.
    pub(super) fn held_of(&self, account: &AccountId) -> &HashSet<LocalId> {
        self.hidden.get(account).unwrap_or(&NONE)
    }

    fn show_again(&mut self, account: &AccountId, message: LocalId) {
        if let Some(hidden) = self.hidden.get_mut(account) {
            hidden.remove(&message);
        }
    }
}

/// The toast's words while it is held, and what Annuler says it undid.
fn held_words(lang: owl_words::Lang, answer: &UnsubscribeAnswer) -> (String, String) {
    let s = answer.hold_ms.div_ceil(1000);
    match (answer.way.as_str(), &answer.to) {
        ("mail", Some(to)) => (
            words::mail_held(lang, words::MailHeld { to: to.clone(), s }),
            words::mail_what(lang, to.clone()),
        ),
        _ => (
            words::one_click_held(
                lang,
                words::OneClickHeld {
                    title: answer.title.clone(),
                    s,
                },
            ),
            words::one_click_what(lang, answer.title.clone()),
        ),
    }
}

impl Window {
    pub(super) fn on_unsubscribe(&mut self, msg: Msg) -> Task<Message> {
        let lang = self.lang;
        match msg {
            Msg::Ask {
                account,
                message,
                way,
            } => {
                if !self.writes(&account) {
                    return Task::none();
                }
                if let Unsubscribe::Page { uri } = way {
                    // Nothing leaves from here: no delay (1.2).
                    return Task::perform(self.desktop.clone().open_page(uri), |opened| {
                        Message::Unsubscribe(Msg::Opened(opened))
                    });
                }
                let Some(client) = self.link.client() else {
                    return Task::none();
                };
                self.unsubscribing
                    .hidden
                    .entry(account.clone())
                    .or_default()
                    .insert(message);
                Task::perform(
                    async move {
                        let answer = client
                            .unsubscribe(account.clone(), message)
                            .await
                            .map_err(crate::words::problem);
                        (account, message, answer)
                    },
                    |(account, message, answer)| {
                        Message::Unsubscribe(Msg::Held {
                            account,
                            message,
                            answer,
                        })
                    },
                )
            }
            Msg::Held {
                account,
                message,
                answer,
            } => match answer {
                Ok(answer) => {
                    let (said, what) = held_words(lang, &answer);
                    let mut toast = Toast::new(said, None, Vec::new());
                    toast.unsubscribe = Some((account.clone(), answer.record, what));
                    self.triage.toast = Some(toast);
                    self.unsubscribing.held.insert(
                        (account.clone(), answer.record),
                        Held {
                            message,
                            by_mail: answer.way == "mail",
                            title: answer.title.clone(),
                        },
                    );
                    let record = answer.record;
                    // Monotonic: the hold is a delay.
                    let hold = Duration::from_millis(answer.hold_ms) + AGAIN;
                    Task::perform(tokio::time::sleep(hold), move |()| {
                        Message::Unsubscribe(Msg::Look {
                            account: account.clone(),
                            record,
                            looks: 0,
                        })
                    })
                }
                Err(problem) => {
                    tracing::warn!(code = %problem.code, "an unsubscribing was refused");
                    self.unsubscribing.show_again(&account, message);
                    self.triage.toast = Some(Toast::said(
                        crate::words::refusal(lang, &problem).to_owned(),
                    ));
                    Task::none()
                }
            },
            Msg::Cancelled(done) => {
                if let Err(problem) = done {
                    tracing::warn!(code = %problem.code, "an unsubscribing was not taken back");
                    self.triage.toast = Some(Toast::said(
                        crate::words::refusal(lang, &problem).to_owned(),
                    ));
                }
                Task::none()
            }
            Msg::Look {
                account,
                record,
                looks,
            } => {
                if !self
                    .unsubscribing
                    .held
                    .contains_key(&(account.clone(), record))
                {
                    return Task::none();
                }
                let Some(store) = self.store(&account).cloned() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        let state = store
                            .read(move |r| r.unsubscribe_state(record).ok().flatten())
                            .await
                            .ok()
                            .flatten();
                        (account, state)
                    },
                    move |(account, state)| {
                        Message::Unsubscribe(Msg::State {
                            account,
                            record,
                            looks,
                            state,
                        })
                    },
                )
            }
            Msg::State {
                account,
                record,
                looks,
                state,
            } => self.settled(account, record, looks, state),
            Msg::Opened(opened) => {
                self.triage.toast = Some(Toast::said(match opened {
                    Ok(()) => words::PAGE.get(lang).to_owned(),
                    Err(e) => {
                        tracing::warn!(error = %e, "an unsubscribe page did not open");
                        owl_words::reader::LINK_FAILED.get(lang).to_owned()
                    }
                }));
                Task::none()
            }
        }
    }

    /// A record's state read after its hold: its toast once settled.
    fn settled(
        &mut self,
        account: AccountId,
        record: i64,
        looks: u32,
        state: Option<UnsubscribeState>,
    ) -> Task<Message> {
        let lang = self.lang;
        let key = (account.clone(), record);
        if matches!(
            state,
            Some(UnsubscribeState::Held | UnsubscribeState::Sending)
        ) && looks < LOOKS
        {
            return Task::perform(tokio::time::sleep(AGAIN), move |()| {
                Message::Unsubscribe(Msg::Look {
                    account: account.clone(),
                    record,
                    looks: looks + 1,
                })
            });
        }
        let Some(held) = self.unsubscribing.held.remove(&key) else {
            return Task::none();
        };
        self.unsubscribing.show_again(&account, held.message);
        let said = match state {
            // By mail, the outbox's bar says "Envoyé" itself.
            Some(UnsubscribeState::Done) if held.by_mail => None,
            Some(UnsubscribeState::Done) => Some(words::done(lang, held.title)),
            Some(UnsubscribeState::Refused(status)) => Some(words::refused(
                lang,
                words::Refused {
                    title: held.title,
                    status,
                },
            )),
            Some(UnsubscribeState::Failed) => Some(words::FAILED.get(lang).to_owned()),
            _ => None,
        };
        if let Some(said) = said {
            self.triage.toast = Some(Toast::said(said));
        }
        Task::none()
    }

    /// Annuler or `z` on an unsubscribing's toast: its record taken back.
    pub(super) fn cancel_unsubscribe(
        &mut self,
        account: AccountId,
        record: i64,
        what: String,
    ) -> Task<Message> {
        let Some(client) = self.link.client() else {
            return Task::none();
        };
        if let Some(held) = self.unsubscribing.held.remove(&(account.clone(), record)) {
            self.unsubscribing.show_again(&account, held.message);
        }
        self.triage.toast = Some(Toast::said(owl_words::toast::undone(self.lang, what)));
        Task::perform(
            async move {
                client
                    .unsubscribe_cancel(account, record)
                    .await
                    .map(drop)
                    .map_err(crate::words::problem)
            },
            |done| Message::Unsubscribe(Msg::Cancelled(done)),
        )
    }
}
