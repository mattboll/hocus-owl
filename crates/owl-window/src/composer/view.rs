//! The composer as the mockup draws it ("Au Sprint 7"): De, À (and Cc,
//! Cci), Objet, the text, the folded quote, the files, the foot.

use iced::widget::text_editor::{self, Binding, KeyPress, Status};
use iced::widget::{Row, Space, container, row, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use owl_link::AccountRights;
use owl_types::{DraftMode, DraftState};
use owl_words::{Lang, composer as words, number, when};

use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{canvas, stack};
use owl_compose::rich::{Colour, Kind, Mark};

use super::rich::{self, Format, Rich};
use super::{Composing, Draft, Line, Msg, Quote, Spot, subject_id, text_id};
use crate::ui::format_bar::{Glyph, Swatch, format_bar};
use crate::ui::grown::{Content, grown};

/// The text's size and the editor's padding (left, top): the underline's
/// second layout takes the same.
const SIZE: f32 = 16.0;
const PAD: (f32, f32) = (16.0, 12.0);
/// The italic toggle's "I": Literata's italic.
const ITALIC: iced::Font = iced::Font {
    style: iced::font::Style::Italic,
    weight: iced::font::Weight::Semibold,
    ..fonts::LITERATA
};

/// A small text button of the link's line.
fn kit_button<'a>(look: Look, words: &'static str, msg: Msg) -> Element<'a, Msg> {
    crate::ui::button::button(look, words)
        .ghost()
        .on_press(msg)
        .into()
}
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
        c = c.push(self.format_bar(cx));
        if let Some(line) = self.link_line(cx) {
            c = c.push(line);
        }
        if let Some(line) = changed_elsewhere(lang, self.rich.dropped) {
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

    fn editor<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        editor(self.content(), &self.rich, &self.spell, cx.look, cx.lang)
    }

    /// The formatting bar (richer-writing.md 4.3), under Objet, above the
    /// text; its palette under it when open.
    fn format_bar<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let (look, lang) = (cx.look, cx.lang);
        let marks = rich::marks(self.content(), &self.rich);
        let kind = rich::kind(self.content(), &self.rich);
        let plain = self.rich.plain;
        let shown = |on: bool| on && !plain;
        let colour_name = |c: Option<Colour>| {
            match c {
                None => words::AUTOMATIC,
                Some(Colour::Red) => words::RED,
                Some(Colour::Orange) => words::ORANGE,
                Some(Colour::Green) => words::GREEN,
                Some(Colour::Blue) => words::BLUE,
                Some(Colour::Violet) => words::VIOLET,
            }
            .get(lang)
        };
        let at_caret = marks.colour.map_or(look.t.text, rich::hl::colour);
        let palette = self.rich.palette.map(|at| {
            std::iter::once(None)
                .chain(Colour::ALL.into_iter().map(Some))
                .enumerate()
                .map(|(n, c)| Swatch {
                    name: colour_name(c).to_owned(),
                    colour: c.map(rich::hl::colour),
                    checked: marks.colour == c,
                    at: n == at,
                    on_press: Msg::Format(Format::Colour(c)),
                })
                .collect()
        });
        format_bar(look, plain)
            .toggle(
                Glyph::Letter(words::BOLD_GLYPH.get(lang), fonts::MANROPE_EXTRABOLD),
                words::BOLD.get(lang).to_owned(),
                "Ctrl+B",
                shown(marks.bold),
                Msg::Format(Format::Mark(Mark::Bold)),
            )
            .toggle(
                Glyph::Letter(words::ITALIC_GLYPH.get(lang), ITALIC),
                words::ITALIC.get(lang).to_owned(),
                "Ctrl+I",
                shown(marks.italic),
                Msg::Format(Format::Mark(Mark::Italic)),
            )
            .toggle(
                Glyph::Underlined(words::UNDERLINE_GLYPH.get(lang)),
                words::UNDERLINE.get(lang).to_owned(),
                "Ctrl+U",
                shown(marks.underline),
                Msg::Format(Format::Mark(Mark::Underline)),
            )
            .colour(
                at_caret,
                words::text_colour_is(lang, colour_name(marks.colour).to_lowercase()),
                palette,
                Msg::Palette,
            )
            .rule()
            .toggle(
                Glyph::Icon(Icon::Bullets),
                words::BULLETS.get(lang).to_owned(),
                "Ctrl+Maj+8",
                shown(matches!(kind, Kind::Bullet(_))),
                Msg::Format(Format::Bullets),
            )
            .toggle(
                Glyph::Icon(Icon::Numbers),
                words::NUMBERS.get(lang).to_owned(),
                "Ctrl+Maj+7",
                shown(matches!(kind, Kind::Numbered(_))),
                Msg::Format(Format::Numbers),
            )
            .rule()
            .toggle(
                Glyph::Icon(Icon::Link),
                words::LINK.get(lang).to_owned(),
                "Ctrl+K",
                shown(marks.link.is_some()),
                Msg::Format(Format::Link),
            )
            .toggle(
                Glyph::Icon(Icon::Quote),
                words::QUOTE_FORMAT.get(lang).to_owned(),
                "Ctrl+Maj+9",
                shown(kind == Kind::Quote),
                Msg::Format(Format::Quote),
            )
            .rule()
            .spell(
                !self.spell.off,
                words::SPELL_CHECK.get(lang).to_owned(),
                wavy(look),
                Msg::SpellSwitch,
            )
            .modes(
                words::FORMATTING.get(lang).to_owned(),
                words::PLAIN_TEXT.get(lang).to_owned(),
                Msg::Plain,
            )
    }

    /// Under the bar: the link's field, or the address of the link at the
    /// caret with "Modifier" and "Retirer le lien".
    fn link_line<'a>(&'a self, cx: Cx<'a>) -> Option<Element<'a, Msg>> {
        let (look, lang) = (cx.look, cx.lang);
        if self.rich.plain {
            return None;
        }
        if let Some(field) = &self.rich.link {
            let input = text_input(words::LINK_ADDRESS.get(lang), &field.value)
                .on_input(Msg::LinkTyped)
                .on_submit(Msg::LinkKeep)
                .size(13.5)
                .padding(Padding::from([6.0, 10.0]));
            return Some(
                container(row![input].align_y(Alignment::Center))
                    .padding(Padding::from([6.0, 12.0]))
                    .into(),
            );
        }
        let address = rich::marks(self.content(), &self.rich).link?;
        let line = row![
            text(address).size(12.5).color(look.accent.text),
            Space::new().width(Length::Fill),
            kit_button(look, words::LINK_EDIT.get(lang), Msg::Format(Format::Link)),
            kit_button(look, words::LINK_REMOVE.get(lang), Msg::Unlink),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        Some(container(line).padding(Padding::from([4.0, 16.0])).into())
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

/// "Modifié ailleurs : …": what the server's copy, edited elsewhere, lost
/// when it was read back (richer-writing.md 4.6).
pub(super) fn changed_elsewhere(lang: Lang, dropped: owl_compose::rich::Dropped) -> Option<String> {
    let lost: Vec<(&str, String)> = [
        (
            dropped.highlight,
            words::HIGHLIGHT_NAME,
            words::NOT_KEPT_HIGHLIGHT,
        ),
        (dropped.size, words::SIZE_NAME, words::NOT_KEPT_SIZE),
        (dropped.font, words::FONT_NAME, words::NOT_KEPT_FONT),
        (dropped.image, words::IMAGE_NAME, words::NOT_KEPT_IMAGE),
    ]
    .into_iter()
    .filter(|(on, ..)| *on)
    .map(|(_, name, alone)| (name.get(lang), alone.get(lang).to_owned()))
    .collect();
    let mut said = Vec::new();
    match lost.as_slice() {
        [] => {}
        [(_, alone)] => said.push(alone.clone()),
        [first @ .., (last, _)] => {
            let first: Vec<&str> = first.iter().map(|(name, _)| *name).collect();
            said.push(words::not_kept_many(
                lang,
                words::both(
                    lang,
                    words::Both {
                        first: first.join(", "),
                        last,
                    },
                ),
            ));
        }
    }
    if dropped.colours {
        said.push(words::COLOURS_MOVED.get(lang).to_owned());
    }
    (!said.is_empty()).then(|| words::changed_elsewhere(lang, said.join(", ")))
}

/// The editor's keys: Ctrl+Z and Ctrl+Shift+Z (Ctrl+Y too) ours, Ctrl+Enter
/// sends; the rest iced's.
fn keys(press: KeyPress) -> Option<Binding<Msg>> {
    use iced::keyboard::key::{Code, Physical};
    use iced::keyboard::{Key, key::Named};
    // The suggestions for the misspelt word at the caret (gmail-misses.md
    // 5.2).
    if matches!(press.status, Status::Focused { .. })
        && (matches!(press.key.as_ref(), Key::Named(Named::ContextMenu))
            || (matches!(press.key.as_ref(), Key::Named(Named::F10)) && press.modifiers.shift()))
    {
        return Some(Binding::Custom(Msg::SpellKey));
    }
    if matches!(press.status, Status::Focused { .. }) && press.modifiers.command() {
        // Gmail's keys, which his fingers know (richer-writing.md 4.1).
        let format = match (&press.physical_key, press.modifiers.shift()) {
            (Physical::Code(Code::KeyB), false) => Some(Format::Mark(Mark::Bold)),
            (Physical::Code(Code::KeyI), false) => Some(Format::Mark(Mark::Italic)),
            (Physical::Code(Code::KeyU), false) => Some(Format::Mark(Mark::Underline)),
            (Physical::Code(Code::KeyK), false) => Some(Format::Link),
            (Physical::Code(Code::Digit8), true) => Some(Format::Bullets),
            (Physical::Code(Code::Digit7), true) => Some(Format::Numbers),
            (Physical::Code(Code::Digit9), true) => Some(Format::Quote),
            _ => None,
        };
        if let Some(format) = format {
            return Some(Binding::Custom(Msg::Format(format)));
        }
        // Ctrl+V asks for the clipboard's HTML; Ctrl+Maj+V, iced's paste,
        // the plain text.
        if press.physical_key == Physical::Code(Code::KeyV) && !press.modifiers.shift() {
            return Some(Binding::Custom(Msg::Paste));
        }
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

/// The text: plain, Literata as plain mail; our keys for undo, redo,
/// sending; the formats drawn by the highlighter and the underlines' canvas
/// over it. Public for the composer's budget (`budget::`).
pub fn editor<'a>(
    content: &'a Content,
    rich: &'a Rich,
    spell: &'a super::spell::Spell,
    look: Look,
    lang: Lang,
) -> Element<'a, Msg> {
    let t = look.t;
    let selection = look.accent.bg;
    let line_height = line_height();
    let editor = iced::widget::text_editor(content)
        .id(text_id())
        .placeholder(words::TEXT.get(lang))
        .on_action(Msg::Edit)
        .key_binding(keys)
        .font(fonts::LITERATA)
        .size(SIZE)
        .line_height(LineHeight::Absolute(line_height.into()))
        .wrapping(Wrapping::Word)
        .padding(Padding::from([PAD.1, PAD.0]))
        .min_height(200.0)
        .height(Length::Shrink)
        .style(move |_, _| text_editor::Style {
            background: Color::TRANSPARENT.into(),
            border: Border::default(),
            placeholder: t.faint,
            value: t.text,
            selection,
        })
        .highlight_with::<rich::hl::Hl>(
            rich::hl::Settings {
                formats: rich.formats.clone(),
                accent: look.accent.text,
                faint: t.faint,
            },
            rich::hl::to_format,
        );
    // The underlines, over the editor; always in the tree so that the
    // editor keeps its state.
    let over = canvas(rich::under::Overlay {
        under: &rich.under,
        content,
        formats: &rich.formats,
        plain: rich.plain,
        spelt: spell.spelt(),
        text: t.text,
        wavy: wavy(look),
        pad: PAD,
        size: SIZE,
        line_height,
        on_right: (!spell.off).then(|| Box::new(Msg::SpellAt) as Box<dyn Fn(iced::Point) -> Msg>),
    })
    .width(Length::Fill)
    .height(Length::Fill);
    // The suggestions' menu hangs under its word: an anchor the word's
    // size, where the word is.
    let menu: Element<'a, Msg> = match &spell.menu {
        Some(m) => {
            let card = crate::ui::spell_menu::spell_menu(
                look,
                m.suggestions.as_deref().unwrap_or_default(),
                owl_words::a11y::ENTER.get(lang),
                words::SPELL_ADD.get(lang),
                m.row,
                Msg::SpellPick,
            );
            let anchor = Space::new().width(m.at.width).height(m.at.height);
            container(crate::ui::anchored(anchor, Some(card), Msg::SpellClose))
                .padding(Padding {
                    top: PAD.1 + m.at.y,
                    left: PAD.0 + m.at.x,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into()
        }
        None => Space::new().into(),
    };
    stack![grown(editor), over, menu].into()
}

/// The editor's line height, in pixels.
pub fn line_height() -> f32 {
    LineHeight::Relative(1.65).to_absolute(SIZE.into()).0
}

/// The spell-check's red (the mockup's `.sp15`), lighter on dark.
pub fn wavy(look: Look) -> Color {
    match look.scheme {
        crate::theme::Scheme::Dark => Color::from_rgb8(0xFF, 0x6B, 0x72),
        _ => Color::from_rgb8(0xE0, 0x31, 0x3B),
    }
}
