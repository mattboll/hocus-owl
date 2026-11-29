//! The composer as the mockup draws it ("Au Sprint 7"): De, À (and Cc,
//! Cci), Objet, the text, the folded quote, the files, the foot.

use iced::widget::text_editor::{self, Binding, KeyPress, Status};
use iced::widget::{Row, Space, container, row, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use owl_link::AccountRights;
use owl_types::{DraftMode, DraftState};
use owl_words::{Lang, composer as words, number, when};

use super::{Composing, Draft, Line, Msg, Quote, Spot, subject_id, text_id};
use crate::clock::Clock;
use crate::fonts;
use crate::theme::{Accent, Look};
use crate::ui::composer::{self as kit, Kept};
use crate::ui::recipient_field::{Recipient, recipient_field};
use crate::ui::{self, Icon};

/// What the view reads besides the composer.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub look: Look,
    pub lang: Lang,
    pub clock: Clock,
    /// The draft's account.
    pub account: Option<&'a AccountRights>,
    /// Alone in the reader's pane: a new message, or a reply away from its
    /// conversation.
    pub full: bool,
    /// Every account: those that send, for De's choice.
    pub accounts: &'a [AccountRights],
    /// The signature's block as the reader drew it.
    pub asides: &'a crate::reader::aside::Asides,
}

impl Cx<'_> {
    pub(super) fn gmail(&self) -> bool {
        self.account
            .and_then(|a| a.settings.as_ref())
            .is_none_or(|s| s.provider == owl_config::Provider::Gmail)
    }

    pub(super) fn name(&self) -> &str {
        self.account.map_or("", |a| a.name.as_str())
    }
}

impl Composing {
    /// The composer, once its draft is open.
    pub fn view<'a>(&'a self, cx: Cx<'a>) -> Option<Element<'a, Msg>> {
        let draft = self.draft()?;
        Some(draft.view(cx))
    }
}

impl Draft {
    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let (look, lang) = (cx.look, cx.lang);
        let mut c = kit::composer(look).full(cx.full);
        if let Some(by) = &self.by {
            let (bold, rest) = by.said(lang, &cx.clock);
            c = c.prepared(bold, rest);
        }
        if cx.full && self.mode == DraftMode::New {
            c = c.head(words::new_message(lang, cx.name()));
        }
        c = c.line(words::FROM.get(lang), self.sender(cx));
        if let Some(line) = self.offer_line(look, lang) {
            c = c.push(line);
        }
        for (line, label) in [
            (Line::To, words::TO),
            (Line::Cc, words::CC),
            (Line::Bcc, words::BCC),
        ] {
            if self.shows(line) {
                c = c.line(label.get(lang), self.recipients_line(cx, line));
            }
        }
        c = c.line(words::SUBJECT.get(lang), subject(look, &self.subject));
        if let Some(line) = self.left_out_line(lang) {
            c = c.push(kit::note(look, line));
        }
        for line in self.why_lines(lang) {
            c = c.push(kit::note(look, line));
        }
        c = c.push(kit::body(self.editor(cx)));
        if !self.signature.trim().is_empty() {
            c = c.push(kit::signature_block(
                look,
                kit::Signature {
                    heading: words::SIGNATURE.get(lang),
                    address: &self.from.address,
                    text: &self.signature,
                    leave_out: words::SIGNATURE_NONE.get(lang),
                    back: words::SIGNATURE_BACK.get(lang),
                },
                cx.asides.view(crate::reader::aside::Where::Composer),
                self.signed,
                Msg::Signed,
            ));
        }
        if let Some(quote) = &self.quote {
            c = c.push(kit::below(self.quote_view(cx, quote)));
        }
        if !self.attachments.is_empty() {
            let files = self.attachments.iter().map(|a| {
                ui::ringed(
                    look,
                    kit::file(
                        look,
                        a.name.clone(),
                        number::size(lang, a.size),
                        words::remove(lang, &a.name),
                        Some(Msg::Detach(a.id)),
                    ),
                    self.focused() == Some(Spot::File(a.id)),
                )
            });
            c = c.push(kit::below(
                Row::with_children(files)
                    .spacing(6)
                    .wrap()
                    .vertical_spacing(6),
            ));
        }
        if let Some(said) = self.said() {
            c = c.push(kit::said(look, said.to_owned()));
        }
        c.foot(self.foot(cx)).into()
    }

    /// "Pas repris de ce lien : une pièce jointe, une copie cachée": what
    /// the link asked and did not get, by kind, until the first keystroke.
    pub(super) fn left_out_line(&self, lang: Lang) -> Option<String> {
        use owl_types::LeftOut;
        let link = self.link()?;
        if link.left_out.is_empty() {
            return None;
        }
        let kinds: Vec<&str> = link
            .left_out
            .iter()
            .map(|kind| match kind {
                LeftOut::Attachment => words::LEFT_ATTACHMENT.get(lang),
                LeftOut::Bcc => words::LEFT_BCC.get(lang),
                LeftOut::From => words::LEFT_FROM.get(lang),
                LeftOut::Headers => words::LEFT_HEADERS.get(lang),
            })
            .collect();
        Some(words::left_out(lang, kinds.join(", ")))
    }

    /// Why a reply goes where it goes: "Tu étais en copie cachée : la
    /// réponse ne va qu'à Gérard Lenoir"…, one line each.
    pub(super) fn why_lines(&self, lang: Lang) -> Vec<String> {
        use owl_types::ReplyWhy;
        self.why
            .iter()
            .map(|why| match why {
                ReplyWhy::Bcc { to } => words::reply_bcc(lang, to),
                ReplyWhy::Removed { address } => words::reply_removed(lang, address),
                ReplyWhy::ReplyTo { name } => words::reply_to_asked(lang, name),
                ReplyWhy::ToMe { address } => words::reply_to_me(lang, address),
            })
            .collect()
    }

    /// "Alex Martin alex.martin@…" on the account's colour, then "part
    /// seulement de <compte>"; from the desktop's link, "Travail ▾" and its
    /// address until the first keystroke, the accounts that send under it.
    fn sender<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        if let Some(link) = self.link().filter(|l| l.sender.picks()) {
            return self.sender_choice(cx, link.sender == super::Sender::Menu);
        }
        if self.picks_address() {
            return self.address_choice(cx);
        }
        let t = cx.look.t;
        let acc = cx.look.accent.acc;
        let mut who = row![
            container(Space::new().width(16).height(16)).style(move |_| container::Style {
                background: Some(acc.into()),
                border: Border::default().rounded(5.0),
                ..container::Style::default()
            })
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        if let Some(name) = self.from.name.as_deref().filter(|n| !n.is_empty()) {
            who = who.push(
                text(name.to_owned())
                    .size(13.0)
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text),
            );
        }
        who = who.push(
            text(self.from.address.clone())
                .size(13.0)
                .font(fonts::MANROPE)
                .color(t.dim),
        );
        row![
            container(who).width(Length::Fill),
            text(words::only_from(cx.lang, cx.name()))
                .size(11.5)
                .font(fonts::MANROPE)
                .color(t.faint),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    /// De, a choice (daily-use.md, section 6.3): another account opens the
    /// same link from it.
    fn sender_choice<'a>(&'a self, cx: Cx<'a>, open: bool) -> Element<'a, Msg> {
        let (look, lang) = (cx.look, cx.lang);
        let trigger = ui::ringed(
            look,
            kit::from_choice(look, cx.name().to_owned(), open, Msg::FromMenu),
            self.focused() == Some(Spot::From),
        );
        let menu = open.then(|| {
            let close = ui::hint(words::CLOSE.get(lang)).key(crate::shortcut::escape(lang));
            let mut menu = ui::popover(look, words::WRITE_FROM.get(lang), close, Msg::FromMenu);
            for account in cx.accounts.iter().filter(|a| super::sends(a)) {
                let address = account
                    .settings
                    .as_ref()
                    .map(|s| s.address.clone())
                    .unwrap_or_default();
                let colour = account.settings.as_ref().map_or_else(
                    || Accent::none(look.scheme).acc,
                    |s| Accent::of_colour(&s.colour, look.scheme).acc,
                );
                menu = menu.push(
                    ui::popover::choice(look, account.name.clone(), Msg::From(account.id.clone()))
                        .dot(colour)
                        .value(address)
                        .checked(cx.account.is_some_and(|a| a.id == account.id)),
                );
            }
            Element::from(menu)
        });
        row![
            ui::anchored(trigger, menu, Msg::FromMenu),
            text(self.from.address.clone())
                .size(13.0)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(cx.look.t.text),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    fn recipients_line<'a>(&'a self, cx: Cx<'a>, line: Line) -> Element<'a, Msg> {
        let lang = cx.lang;
        let mut field = recipient_field(cx.look);
        for (n, p) in self.recipients(line).iter().enumerate() {
            let named = p.name.as_deref().filter(|n| !n.is_empty());
            let complete = owl_types::address::valid(&p.address);
            field = field.recipient(Recipient {
                shown: named.unwrap_or(&p.address).to_owned(),
                address: named.map(|_| p.address.clone()),
                incomplete: (!complete).then(|| words::INCOMPLETE.get(lang).to_owned()),
                remove: words::remove(lang, named.unwrap_or(&p.address)),
                on_remove: Msg::Remove(line, n),
            });
        }
        let placeholder = if line == Line::To && self.recipients(line).is_empty() {
            words::SOMEONE.get(lang)
        } else {
            ""
        };
        field = field.input(
            line.id(),
            self.typing(line),
            placeholder,
            move |value| Msg::Typed(line, value),
            Msg::Enter(line),
        );
        if line == Line::To && !(self.shows(Line::Cc) && self.shows(Line::Bcc)) {
            field = field.trailing(
                ui::link(cx.look, words::CC_BCC.get(lang))
                    .size(12.5)
                    .on_press(Msg::CcBcc),
            );
        }
        let list = self.suggestions_view(cx.look, line);
        ui::anchored(field, list, Msg::Unsuggest).into()
    }

    /// The text: plain, Literata as plain mail; our keys for undo, redo,
    /// sending.
    fn editor<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let t = cx.look.t;
        let selection = cx.look.accent.bg;
        iced::widget::text_editor(self.content())
            .id(text_id())
            .placeholder(words::TEXT.get(cx.lang))
            .on_action(Msg::Edit)
            .key_binding(keys)
            .font(fonts::LITERATA)
            .size(16.0)
            .line_height(1.65)
            .padding(Padding::from([12.0, 16.0]))
            .min_height(200.0)
            .height(Length::Shrink)
            .style(move |_, _| text_editor::Style {
                background: Color::TRANSPARENT.into(),
                border: Border::default(),
                placeholder: t.faint,
                value: t.text,
                selection,
            })
            .into()
    }

    fn quote_view<'a>(&'a self, cx: Cx<'a>, quote: &'a Quote) -> Element<'a, Msg> {
        let (lang, clock) = (cx.lang, cx.clock);
        let at = clock.local(quote.date);
        let today = clock.today();
        let day = when::day(lang, at.day, today);
        let folded = if self.mode == DraftMode::Forward {
            words::quote_forward(
                lang,
                words::QuoteForward {
                    who: &quote.who,
                    day: &day,
                },
            )
        } else {
            words::quote_reply(
                lang,
                words::QuoteReply {
                    day: &day,
                    who: &quote.who,
                },
            )
        };
        if !self.quote_open {
            return kit::quote_line(cx.look, folded, Msg::Quote);
        }
        let heading = if self.mode == DraftMode::Forward {
            folded
        } else {
            words::quote_heading(
                lang,
                words::QuoteHeading {
                    day: when::long_day(lang, at.day, today),
                    time: when::time(lang, at),
                    who: &quote.who,
                },
            )
        };
        kit::quote(cx.look, heading, quote.text.clone(), Msg::Quote)
    }

    /// Where the draft is, then Joindre, Supprimer, Fermer and Envoyer;
    /// Envoyer waits while it may not go, and says why on hover.
    fn foot<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let (look, lang) = (cx.look, cx.lang);
        let (kept, said) = self.kept(cx);
        // Changed elsewhere: nothing goes before the user's answer.
        let why = match self.state {
            DraftState::Conflict => Some(words::CONFLICT_TITLE.get(lang).to_owned()),
            DraftState::GoneElsewhere => Some(words::GONE.get(lang).to_owned()),
            _ => self.why_not(lang, cx.gmail()),
        };
        let quiet = self.sending();
        // The button Tab brought the focus to, ringed.
        let ring =
            |spot: Spot, b: Element<'a, Msg>| ui::ringed(look, b, self.focused() == Some(spot));
        let ghost = |label: &'static str, icon: Option<Icon>, msg: Msg, spot: Spot| {
            let mut b = ui::button(look, label).ghost().small();
            if let Some(i) = icon {
                b = b.icon(i);
            }
            if !quiet {
                b = b.on_press(msg);
            }
            ring(spot, b.into())
        };
        let mut send = ui::button(look, words::SEND.get(lang))
            .primary()
            .icon(Icon::Sent);
        if why.is_none() && !quiet {
            send = send.on_press(Msg::Send);
        }
        let mut buttons = Vec::new();
        if self.refused().is_some() {
            buttons.push(ring(
                Spot::Retry,
                ui::button(look, words::RETRY.get(lang))
                    .small()
                    .on_press(Msg::Retry)
                    .into(),
            ));
        }
        buttons.extend([
            ghost(
                words::ATTACH.get(lang),
                Some(Icon::Clip),
                Msg::Attach,
                Spot::Attach,
            ),
            ghost(
                words::DISCARD.get(lang),
                Some(Icon::X),
                Msg::Discard,
                Spot::Discard,
            ),
            ring(Spot::Close, {
                let mut b = ui::button(look, words::CLOSE.get(lang))
                    .ghost()
                    .small()
                    .tip_key(crate::shortcut::escape(lang));
                if !quiet {
                    b = b.on_press(Msg::Close);
                }
                b.into()
            }),
            ring(
                Spot::Send,
                // Why it waits, if it does, and its key (Ctrl+Entrée).
                ui::hinted(
                    look,
                    send,
                    ui::hint(why.unwrap_or_default()).key(crate::shortcut::send(lang)),
                ),
            ),
        ]);
        let foot = kit::foot(look, kept, said, buttons);
        if self.state == DraftState::GoneElsewhere {
            return iced::widget::column![self.gone_question(look, lang), foot]
                .spacing(10)
                .into();
        }
        if !self.asks_attachment() {
            return foot;
        }
        let answers = vec![
            ring(
                Spot::AskAttach,
                ui::button(look, words::ATTACHMENT_ATTACH.get(lang))
                    .small()
                    .icon(Icon::Clip)
                    .on_press(Msg::Attach)
                    .into(),
            ),
            ring(
                Spot::AskSend,
                ui::button(look, words::SEND.get(lang))
                    .small()
                    .on_press(Msg::Send)
                    .into(),
            ),
        ];
        iced::widget::column![
            kit::question(look, Icon::Clip, words::ATTACHMENT_ASK.get(lang), answers),
            foot
        ]
        .spacing(10)
        .into()
    }

    /// The foot's start: being saved, refused, or saved here at its time.
    pub(super) fn kept(&self, cx: Cx<'_>) -> (Kept, String) {
        let lang = cx.lang;
        if let Some(refused) = self.refused() {
            return (Kept::Refused, words::not_saved(lang, refused));
        }
        if self.saving() {
            return (Kept::Saving, words::SAVING.get(lang).to_owned());
        }
        if let Some(kept) = self.kept_here(cx) {
            return kept;
        }
        let time = cx
            .clock
            .parse(&self.saved_at)
            .map(|at| when::time(lang, at))
            .unwrap_or_default();
        (Kept::Saved, words::saved_here(lang, time))
    }
}

/// The subject's field (`.c-f.subj input`): bold, without a frame.
fn subject<'a>(look: Look, value: &'a str) -> Element<'a, Msg> {
    let t = look.t;
    let selection = look.accent.bg;
    text_input("", value)
        .id(subject_id())
        .on_input(Msg::Subject)
        .on_submit(Msg::SubjectEnter)
        .size(14.0)
        .font(fonts::MANROPE_BOLD)
        .padding(Padding::from([3.0, 0.0]))
        .width(Length::Fill)
        .style(move |_, _| text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: Border::default(),
            icon: t.faint,
            placeholder: t.faint,
            value: t.text,
            selection,
        })
        .into()
}

/// The editor's keys: Ctrl+Z and Ctrl+Shift+Z (Ctrl+Y too) ours, Ctrl+Enter
/// sends; the rest iced's.
fn keys(press: KeyPress) -> Option<Binding<Msg>> {
    use iced::keyboard::{Key, key::Named};
    if matches!(press.status, Status::Focused { .. }) && press.modifiers.command() {
        let undo = match press.key.as_ref() {
            Key::Character(c) if c.eq_ignore_ascii_case("z") => Some(if press.modifiers.shift() {
                Msg::Redo
            } else {
                Msg::Undo
            }),
            Key::Character("y") => Some(Msg::Redo),
            Key::Named(Named::Enter) => Some(Msg::Send),
            _ => None,
        };
        if let Some(msg) = undo {
            return Some(Binding::Custom(msg));
        }
    }
    Binding::from_key_press(press)
}
