//! The composer for screen readers (window-reading.md, section 13): its
//! fields by their names (De, À, Cc, Cci, Objet, the message) with what
//! they hold, each chip's ✕, the quote folded or not, the files, where
//! the draft is, and its buttons, Envoyer saying why it waits.

use owl_types::address;
use owl_words::{composer as words, number};

use super::{Composing, Line, Msg, view::Cx};
use crate::a11y::{Acts, Node, Role, join};

impl Composing {
    /// The composer's node, once its draft is open.
    pub fn accessible(&self, cx: Cx<'_>, acts: &mut Acts<Msg>) -> Option<Node> {
        let draft = self.draft()?;
        let lang = cx.lang;
        let mut group = Node::new("composer", Role::Group, words::NAMED.get(lang));
        if let Some(by) = &draft.by {
            let (bold, rest) = by.said(lang, &cx.clock);
            group = group.child(Node::new(
                "composer:prepared",
                Role::Label,
                join(&[&bold, &rest]),
            ));
        }
        match draft.link().filter(|l| l.sender.picks()) {
            // A link from the desktop: De is a choice until a key is typed.
            Some(link) => {
                let mut choice = Node::new(
                    "composer:from",
                    Role::Button,
                    words::from_choice(lang, cx.name()),
                )
                .value(draft.from.address.clone())
                .expanded(link.sender == super::Sender::Menu);
                if link.sender == super::Sender::Menu {
                    for account in cx.accounts.iter().filter(|a| super::sends(a)) {
                        let address = account.settings.as_ref().map(|s| s.address.as_str());
                        let item = Node::new(
                            format!("composer:from:{}", account.id),
                            Role::Button,
                            join(&[&account.name, address.unwrap_or_default()]),
                        );
                        choice = choice.child(acts.click(item, Msg::From(account.id.clone())));
                    }
                }
                group = group.child(acts.click(choice, Msg::FromMenu));
            }
            None if draft.picks_address() || draft.offer.is_some() => {
                group = group.child(super::sender::accessible(draft, lang, cx.name(), acts));
            }
            None => {
                let from = join(&[
                    draft.from.name.as_deref().unwrap_or_default(),
                    &draft.from.address,
                    &words::only_from(lang, cx.name()),
                ]);
                group = group.child(
                    Node::new("composer:from", Role::Label, words::FROM.get(lang)).value(from),
                );
            }
        }
        for line in Line::ALL.into_iter().filter(|l| draft.shows(*l)) {
            let (label, named) = match line {
                Line::To => (words::TO, words::ADD_TO),
                Line::Cc => (words::CC, words::ADD_CC),
                Line::Bcc => (words::BCC, words::ADD_BCC),
            };
            let key = format!("composer:{line:?}").to_lowercase();
            let mut field = Node::new(key.clone(), Role::Group, label.get(lang));
            for (n, p) in draft.recipients(line).iter().enumerate() {
                let who = join(&[
                    p.name.as_deref().unwrap_or_default(),
                    &p.address,
                    if address::valid(&p.address) {
                        ""
                    } else {
                        words::INCOMPLETE.get(lang)
                    },
                ]);
                let remove = Node::new(
                    format!("{key}:{n}"),
                    Role::Button,
                    words::remove(lang, &who),
                );
                field = field.child(acts.click(remove, Msg::Remove(line, n)));
            }
            field = field.child(
                Node::new(format!("{key}:field"), Role::TextField, named.get(lang))
                    .value(draft.typing(line)),
            );
            if let Some(list) = draft.suggested.as_ref().filter(|s| s.line == line) {
                let mut node = Node::new(
                    format!("{key}:suggestions"),
                    Role::ListBox,
                    words::SUGGESTIONS.get(lang),
                );
                let count = list.people.len();
                for (n, p) in list.people.iter().enumerate() {
                    let who = join(&[p.name.as_deref().unwrap_or_default(), &p.address]);
                    let row = Node::new(format!("{key}:suggestion:{n}"), Role::Row, who)
                        .selected(list.chosen == Some(n))
                        .set(n + 1, count);
                    node = node.child(acts.click(row, Msg::Suggestion(line, n)));
                }
                field = field.child(node);
            }
            group = group.child(field);
        }
        if !(draft.shows(Line::Cc) && draft.shows(Line::Bcc)) {
            let more = Node::new("composer:cc-bcc", Role::Button, words::CC_BCC.get(lang));
            group = group.child(acts.click(more, Msg::CcBcc));
        }
        group = group.child(
            Node::new(
                "composer:subject",
                Role::TextField,
                words::SUBJECT.get(lang),
            )
            .value(draft.subject.clone()),
        );
        if let Some(line) = draft.left_out_line(lang) {
            group = group.child(Node::new("composer:left-out", Role::Label, line));
        }
        for (n, line) in draft.why_lines(lang).into_iter().enumerate() {
            group = group.child(Node::new(format!("composer:why:{n}"), Role::Label, line));
        }
        group = group.child(
            Node::new(
                "composer:text",
                Role::TextField,
                words::TEXT_NAMED.get(lang),
            )
            .value(draft.text()),
        );
        if let Some(quote) = &draft.quote {
            let mut node = Node::new("composer:quote", Role::Button, quote.who.clone())
                .expanded(draft.quote_open);
            if draft.quote_open {
                node = node.describe(quote.text.clone());
            }
            group = group.child(acts.click(node, Msg::Quote));
        }
        for a in &draft.attachments {
            let name = join(&[&a.name, &number::size(lang, a.size)]);
            let remove = Node::new(
                format!("composer:file:{}", a.id),
                Role::Button,
                words::remove(lang, &name),
            );
            group = group.child(acts.click(remove, Msg::Detach(a.id)));
        }
        if let Some(said) = draft.said() {
            group = group.child(Node::new("composer:said", Role::Status, said).polite());
        }
        if draft.asks_attachment() {
            group = group.child(
                Node::new(
                    "composer:ask",
                    Role::Status,
                    words::ATTACHMENT_ASK.get(lang),
                )
                .polite(),
            );
            let attach = Node::new(
                "composer:ask:attach",
                Role::Button,
                words::ATTACHMENT_ATTACH.get(lang),
            );
            group = group.child(acts.click(attach, Msg::Attach));
            let send = Node::new("composer:ask:send", Role::Button, words::SEND.get(lang));
            group = group.child(acts.click(send, Msg::Send));
        }
        let (_, kept) = draft.kept(cx);
        group = group.child(Node::new("composer:kept", Role::Status, kept).polite());
        if draft.refused().is_some() {
            let retry = Node::new("composer:retry", Role::Button, words::RETRY.get(lang));
            group = group.child(acts.click(retry, Msg::Retry));
        }
        for (key, label, msg, hot) in [
            ("attach", words::ATTACH, Msg::Attach, None),
            ("discard", words::DISCARD, Msg::Discard, None),
            (
                "close",
                words::CLOSE,
                Msg::Close,
                Some(crate::shortcut::escape(lang)),
            ),
        ] {
            let mut button = Node::new(format!("composer:{key}"), Role::Button, label.get(lang));
            if let Some(k) = hot {
                button = button.shortcut(lang, k);
            }
            group = group.child(acts.click(button, msg));
        }
        let why = draft.why_not(lang, cx.gmail());
        let mut send = Node::new("composer:send", Role::Button, words::SEND.get(lang))
            .disabled(why.is_some() || draft.sending());
        let waits = why.is_some();
        if let Some(why) = why {
            send = send.describe(why);
        }
        let send = send.shortcut(lang, crate::shortcut::send(lang));
        if waits {
            group = group.child(send);
        } else {
            group = group.child(acts.click(send, Msg::Send));
        }
        Some(group)
    }
}
