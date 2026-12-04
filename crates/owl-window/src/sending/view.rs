//! Writing's places as the window draws them: Brouillons and Boîte
//! d'envoi in the list's pane (the mockup's rows, `.c-draft` and `.c-wait`
//! chips), and the outbox's bars at the window's foot (`.outb`).

use std::collections::HashMap;

use iced::widget::{column, scrollable};
use iced::{Element, Length};
use owl_link::{AccountRights, OutboxAction, SyncStatus};
use owl_types::{AccountId, DraftId, DraftMode, DraftState, OutboxState, SendTrouble, SentCopy};
use owl_words::{Lang, drafts as words, list, outbox as said, when};

use super::{Bar, Draft, Entry, Going, Msg, Sending};
use crate::clock::Clock;
use crate::states::AccountState;
use crate::theme::Look;
use crate::ui::{self, Icon, chip, outbox_bar::Tone};

/// What the view reads besides the module.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub look: Look,
    pub lang: Lang,
    pub clock: &'a Clock,
    pub accounts: &'a [AccountRights],
    pub states: &'a HashMap<AccountId, SyncStatus>,
}

impl Cx<'_> {
    fn account(&self, id: &AccountId) -> Option<&AccountRights> {
        self.accounts.iter().find(|a| &a.id == id)
    }

    /// What `account`'s submission server lacks, as its state says.
    fn trouble(&self, account: &AccountId) -> Option<SendTrouble> {
        self.states
            .get(account)?
            .warnings
            .iter()
            .find_map(|w| SendTrouble::parse(w))
    }
}

/// A plain account's submission host, as the bar names it; "le serveur"
/// without one.
fn smtp_host(lang: Lang, account: Option<&AccountRights>) -> String {
    account
        .and_then(|a| a.settings.as_ref())
        .map(|s| s.smtp.as_str())
        .filter(|smtp| !smtp.is_empty())
        .map(|smtp| smtp.rsplit_once(':').map_or(smtp, |(h, _)| h).to_owned())
        .unwrap_or_else(|| said::THE_SERVER.get(lang).to_owned())
}

/// What a bar says and offers: for the view and screen readers.
pub(crate) struct Said {
    pub(crate) tone: Tone,
    pub(crate) words: String,
    pub(crate) line: String,
    /// Each button's words, whether `z` does the same, what it does.
    pub(crate) actions: Vec<(String, bool, Msg)>,
}

/// An entry's state in a few words: Boîte d'envoi's chips, "Ta réponse ·
/// <état>".
pub fn short(lang: Lang, going: Going) -> &'static str {
    use OutboxState::*;
    if going.asks_at_once() {
        return said::SHORT_UNSURE_ASKS.get(lang);
    }
    match going.state {
        Held | Submitting | Accepted => said::SHORT_SUBMITTING.get(lang),
        Queued | Deferred => said::SHORT_WAITING.get(lang),
        Unknown | Checking => said::SHORT_UNSURE.get(lang),
        NotFound => said::SHORT_NOT_FOUND.get(lang),
        Rejected => said::SHORT_REJECTED.get(lang),
        // Not shown: the bar says these.
        Sent | Cancelled => "",
    }
}

/// To whom and about what: "à Gérard Lenoir · Re: Devis".
fn line(lang: Lang, to: &str, subject: &str) -> String {
    match (to.is_empty(), subject.is_empty()) {
        (false, false) => said::to_about(lang, said::ToAbout { who: to, subject }),
        (false, true) => said::to(lang, to),
        (true, _) => subject.to_owned(),
    }
}

impl Sending {
    /// What `bar` says, and its buttons.
    pub(crate) fn said(&self, bar: &Bar, cx: Cx<'_>) -> Said {
        use OutboxState::*;
        let lang = cx.lang;
        let account = cx.account(&bar.account);
        let act = |action| Msg::Do {
            account: bar.account.clone(),
            entry: bar.entry,
            action,
        };
        let mut actions = Vec::new();
        let mut line = line(lang, &bar.to, &bar.subject);
        let (tone, words) = match bar.state {
            Held => match self.seconds_left(bar) {
                Some(seconds) => {
                    actions.push((
                        said::CANCEL.get(lang).to_owned(),
                        true,
                        act(OutboxAction::Cancel),
                    ));
                    (Tone::Going, said::held(lang, seconds))
                }
                // The hold is over: the background process moves it now.
                None => (Tone::Going, said::SUBMITTING.get(lang).to_owned()),
            },
            // Sent, its copy refused by the server for now (SYNC-22): said,
            // in the server's words; it is tried again by itself.
            Accepted if bar.sent_copy.is_some_and(SentCopy::owed) && bar.words.is_some() => {
                let words = bar.words.as_deref().unwrap_or_default();
                (Tone::Sent, said::copy_pending(lang, words))
            }
            Submitting | Accepted => (Tone::Going, said::SUBMITTING.get(lang).to_owned()),
            Queued | Deferred => {
                actions.push((
                    said::KEEP_IT.get(lang).to_owned(),
                    false,
                    act(OutboxAction::KeepAsDraft),
                ));
                let state = account
                    .and_then(|a| cx.states.get(&a.id))
                    .map(|sync| AccountState::of(sync, cx.clock));
                let host = || smtp_host(lang, account);
                let words = match (state, account, cx.trouble(&bar.account)) {
                    (Some(AccountState::Offline { .. }), ..) => {
                        said::WAITING_NETWORK.get(lang).to_owned()
                    }
                    (Some(AccountState::SignIn(_)), Some(a), _) => {
                        said::waiting_sign_in(lang, a.name.as_str())
                    }
                    // The server answers without what sending needs.
                    (.., Some(SendTrouble::NoTls)) => said::waiting_no_tls(lang, host()),
                    (.., Some(SendTrouble::NoPlain)) => said::waiting_no_plain(lang, host()),
                    (.., Some(SendTrouble::Certificate)) => said::waiting_certificate(lang, host()),
                    _ => said::WAITING.get(lang).to_owned(),
                };
                (Tone::Going, words)
            }
            // Where the account appends its own copy, nothing can tell
            // whether it left: asked at once (opening.md section 3.2).
            Unknown if bar.going().asks_at_once() => {
                actions.push((
                    said::RESEND.get(lang).to_owned(),
                    false,
                    act(OutboxAction::Resend),
                ));
                actions.push((
                    said::KEEP.get(lang).to_owned(),
                    false,
                    act(OutboxAction::KeepAsDraft),
                ));
                line = said::maybe_left(lang, line);
                (
                    Tone::Unsure,
                    said::unsure_asks(lang, smtp_host(lang, account)),
                )
            }
            Unknown | Checking => (Tone::Unsure, said::UNSURE.get(lang).to_owned()),
            NotFound => {
                actions.push((
                    said::RESEND.get(lang).to_owned(),
                    false,
                    act(OutboxAction::Resend),
                ));
                actions.push((
                    said::KEEP.get(lang).to_owned(),
                    false,
                    act(OutboxAction::KeepAsDraft),
                ));
                (Tone::Unsure, said::NOT_FOUND.get(lang).to_owned())
            }
            Rejected => {
                actions.push((
                    said::REOPEN.get(lang).to_owned(),
                    false,
                    act(OutboxAction::Reopen),
                ));
                let words = bar.words.as_deref().unwrap_or_default();
                let gmail = account.is_none_or(crate::sidebar::gmail);
                let words = if gmail {
                    said::rejected_gmail(lang, words)
                } else {
                    said::rejected_server(lang, words)
                };
                (Tone::Unsure, words)
            }
            Sent | Cancelled => {
                let at = Sending::sent_at(bar).unwrap_or_default();
                let time = when::time(lang, cx.clock.local(at));
                // A plain server's copy, appended by the account.
                if bar.sent_copy == Some(SentCopy::Appended) && !bar.to.is_empty() {
                    line = said::to_copied(lang, &bar.to);
                }
                match &bar.rewritten {
                    Some((copy, alias)) => (
                        Tone::Unsure,
                        said::sent_rewritten(lang, said::SentRewritten { alias, copy }),
                    ),
                    None => (Tone::Sent, said::sent(lang, time)),
                }
            }
        };
        Said {
            tone,
            words,
            line,
            actions,
        }
    }

    /// The bars, newest on top.
    pub fn bars_view<'a>(&'a self, cx: Cx<'a>) -> Vec<Element<'a, Msg>> {
        self.bars()
            .iter()
            .map(|bar| {
                let said = self.said(bar, cx);
                let pose = self.pose(bar);
                let look = cx.look.faded(pose.opacity);
                let mut built =
                    ui::outbox_bar(look, said.tone, said.words, said.line).dot(self.dot(bar));
                if let Some(left) = self.left(bar) {
                    built = built.countdown(left);
                }
                for (words, z, msg) in said.actions {
                    built = built.action(words, z, msg);
                }
                ui::moving(built).offset(pose.offset()).into()
            })
            .collect()
    }

    /// Brouillons: `account`'s drafts, newest first; `open` the one in the
    /// composer. Its head offers "Nouveau message".
    pub fn drafts_view<'a>(
        &'a self,
        cx: Cx<'a>,
        account: &'a AccountRights,
        open: Option<DraftId>,
        fill: bool,
    ) -> Element<'a, Msg> {
        let (look, lang) = (cx.look, cx.lang);
        let new = ui::button(look, owl_words::sidebar::NEW_MESSAGE.get(lang))
            .small()
            .icon(Icon::Pen)
            .on_press(Msg::New(account.id.clone()));
        let head = crate::list::head(
            look,
            list::DRAFTS.get(lang),
            account.name.as_str(),
            vec![new.into()],
        );
        let drafts = self
            .kept(&account.id)
            .map(|k| k.drafts.as_slice())
            .unwrap_or_default();
        let body: Element<'a, Msg> = if drafts.is_empty() {
            ui::empty(look, words::NONE.get(lang))
        } else {
            let rows = drafts
                .iter()
                .map(|draft| self.draft_row(cx, &account.id, draft, open == Some(draft.id)));
            rows_of(rows)
        };
        crate::list::pane(look, fill, open.is_some(), column![head, body])
    }

    fn draft_row<'a>(
        &self,
        cx: Cx<'_>,
        account: &AccountId,
        draft: &'a Draft,
        open: bool,
    ) -> Element<'a, Msg> {
        let lang = cx.lang;
        let who = match draft.to.is_empty() {
            true => words::TO_NOBODY.get(lang).to_owned(),
            false => list::to(lang, draft.to.join(", ")),
        };
        let time = when::short(lang, cx.clock.local(draft.saved_at), cx.clock.today());
        let attached = draft.conversation.is_some() && draft.mode != DraftMode::New;
        let tag = if draft.agent.is_some() {
            list::AGENT_DRAFT.get(lang)
        } else if attached {
            words::IN_CONVERSATION.get(lang)
        } else {
            words::NEW_MESSAGE.get(lang)
        };
        let subject = match draft.subject.is_empty() {
            true => words::NO_SUBJECT.get(lang).to_owned(),
            false => draft.subject.clone(),
        };
        // A draft gone elsewhere says so in place of its start; one
        // changed here and elsewhere, by its chip (writing.md, section 4).
        let (snippet, tag) = match draft.state {
            Some(DraftState::GoneElsewhere) => {
                (owl_words::composer::GONE.get(lang).to_owned(), tag)
            }
            Some(DraftState::Conflict) => (draft.start.clone(), words::CHANGED.get(lang)),
            _ => (draft.start.clone(), tag),
        };
        let mut row = ui::conversation_row(cx.look, who, time)
            .subject(subject)
            .snippet(Some(snippet))
            .tag(chip::Kind::Draft, tag)
            .open(open)
            .on_press(Msg::OpenDraft {
                account: account.clone(),
                draft: draft.id,
                conversation: draft.conversation.filter(|_| attached),
            });
        row = match draft.to.first() {
            Some(first) if attached => row.avatar(first.as_str()),
            _ => row.glyph(Icon::Pen),
        };
        row.into()
    }

    /// Boîte d'envoi: what waits, oldest first, each with its state.
    pub fn outbox_view<'a>(
        &'a self,
        cx: Cx<'a>,
        account: &'a AccountRights,
        fill: bool,
    ) -> Element<'a, Msg> {
        let (look, lang) = (cx.look, cx.lang);
        let head = crate::list::head(
            look,
            list::OUTBOX.get(lang),
            account.name.as_str(),
            Vec::new(),
        );
        let rows = self
            .waiting(&account.id)
            .into_iter()
            .map(|entry| entry_row(cx, entry));
        crate::list::pane(look, fill, false, column![head, rows_of(rows)])
    }
}

fn entry_row<'a>(cx: Cx<'_>, entry: Entry) -> Element<'a, Msg> {
    let lang = cx.lang;
    let subject = match entry.subject.is_empty() {
        true => words::NO_SUBJECT.get(lang).to_owned(),
        false => entry.subject,
    };
    let row = ui::conversation_row(cx.look, list::to(lang, entry.to), "")
        .glyph(Icon::Out)
        .subject(subject)
        .tag(
            chip::Kind::Outbox,
            short(
                lang,
                Going {
                    state: entry.state,
                    sent_copy: entry.sent_copy,
                },
            ),
        );
    row.into()
}

/// Rows in the list's pane, scrolled, at the list's spacing.
fn rows_of<'a>(rows: impl Iterator<Item = Element<'a, Msg>>) -> Element<'a, Msg> {
    scrollable(column(rows).width(Length::Fill))
        .height(Length::Fill)
        .into()
}
