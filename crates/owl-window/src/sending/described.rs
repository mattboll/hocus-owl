//! Writing's places for screen readers (window-reading.md, section 13):
//! each bar a polite status with its buttons, Brouillons and Boîte
//! d'envoi a list box of their rows.

use owl_link::AccountRights;
use owl_types::{DraftId, DraftMode};
use owl_words::{drafts as words, list, sidebar};

use super::view::{Cx, short};
use super::{Going, Msg, Sending};
use crate::a11y::{Acts, Node, Role, join};

impl Sending {
    /// The bars, as they come and change.
    pub fn bars_accessible(&self, cx: Cx<'_>, acts: &mut Acts<Msg>) -> Vec<Node> {
        self.bars()
            .iter()
            .map(|bar| {
                let said = self.said(bar, cx);
                let key = format!("outbox:{}:{}", bar.account, bar.entry);
                let mut node = Node::new(&key, Role::Status, said.words)
                    .describe(said.line)
                    .polite();
                for (n, (words, _, msg)) in said.actions.into_iter().enumerate() {
                    let button = Node::new(format!("{key}:{n}"), Role::Button, words);
                    node = node.child(acts.click(button, msg));
                }
                node
            })
            .collect()
    }

    /// Brouillons: "Nouveau message", then each draft, who, subject, what
    /// it is, when saved.
    pub fn drafts_accessible(
        &self,
        cx: Cx<'_>,
        account: &AccountRights,
        open: Option<DraftId>,
        acts: &mut Acts<Msg>,
    ) -> Node {
        let lang = cx.lang;
        let drafts = self
            .kept(&account.id)
            .map(|k| k.drafts.as_slice())
            .unwrap_or_default();
        let mut node = Node::new(
            "drafts",
            Role::ListBox,
            join(&[list::DRAFTS.get(lang), account.name.as_str()]),
        );
        let new = Node::new("drafts:new", Role::Button, sidebar::NEW_MESSAGE.get(lang));
        node = node.child(acts.click(new, Msg::New(account.id.clone())));
        let count = drafts.len();
        for (n, draft) in drafts.iter().enumerate() {
            let who = match draft.to.is_empty() {
                true => words::TO_NOBODY.get(lang).to_owned(),
                false => list::to(lang, draft.to.join(", ")),
            };
            let attached = draft.conversation.is_some() && draft.mode != DraftMode::New;
            let what = if draft.agent.is_some() {
                list::AGENT_DRAFT.get(lang)
            } else if attached {
                words::IN_CONVERSATION.get(lang)
            } else {
                words::NEW_MESSAGE.get(lang)
            };
            let subject = match draft.subject.is_empty() {
                true => words::NO_SUBJECT.get(lang),
                false => draft.subject.as_str(),
            };
            let time =
                owl_words::when::short(lang, cx.clock.local(draft.saved_at), cx.clock.today());
            let row = Node::new(
                format!("draft:{}", draft.id.0),
                Role::Row,
                join(&[&who, subject, what, &time]),
            )
            .selected(open == Some(draft.id))
            .set(n + 1, count);
            node = node.child(acts.click(
                row,
                Msg::OpenDraft {
                    account: account.id.clone(),
                    draft: draft.id,
                    conversation: draft.conversation.filter(|_| attached),
                },
            ));
        }
        node
    }

    /// Boîte d'envoi: each entry, to whom, its subject, its state.
    pub fn outbox_accessible(&self, cx: Cx<'_>, account: &AccountRights) -> Node {
        let lang = cx.lang;
        let waiting = self.waiting(&account.id);
        let count = waiting.len();
        let mut node = Node::new(
            "outbox",
            Role::ListBox,
            join(&[list::OUTBOX.get(lang), account.name.as_str()]),
        );
        for (n, entry) in waiting.into_iter().enumerate() {
            node = node.child(
                Node::new(
                    format!("entry:{}", entry.id),
                    Role::Row,
                    join(&[
                        &list::to(lang, &entry.to),
                        &entry.subject,
                        short(
                            lang,
                            Going {
                                state: entry.state,
                                sent_copy: entry.sent_copy,
                            },
                        ),
                    ]),
                )
                .set(n + 1, count),
            );
        }
        node
    }
}
