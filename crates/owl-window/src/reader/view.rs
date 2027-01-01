//! The reader's pane as the mockup draws it (S40): its toolbar (the
//! triage), the conversation's column (subject, lines of fact, messages),
//! the status line at its bottom left, the "Pas pour les agents" popover,
//! the writing pinned at its foot; and the deceptive link's sheet over the
//! window.

use iced::widget::{Space, column, container, mouse_area, opaque, row, scrollable, stack, text};
use iced::{Alignment, Border, Element, Length, Padding};
use owl_link::{AccountRights, SyncStatus};
use owl_store::{AttachmentRead, Important, TextStatus};
use owl_types::IMPORTANT_KEYWORD;
use owl_words::{Lang, number, reader as words, triage, when, window};

use super::page::{PageEvent, page};
use super::{Body, FetchNow, Images, Mail, Msg, Reader, always_offered, files};
use crate::clock::Clock;
use crate::fonts;
use crate::states::{AccountState, Said};
use crate::theme::Look;
use crate::triage::{Act, Tools};
use crate::ui::{self, Icon, line::Mark, message_head::INDENT, suspect::CODE};

/// What the view reads besides the reader.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub look: Look,
    pub lang: Lang,
    pub clock: Clock,
    pub account: Option<&'a AccountRights>,
    pub state: Option<&'a SyncStatus>,
    /// The background process answers: "Le copier maintenant" can ask.
    pub linked: bool,
    /// The Plus tard picker, when open from the toolbar or `b`.
    pub picker: Option<&'a crate::later::Picker>,
    /// What the account's server lets the window offer.
    pub offers: crate::triage::Offers,
    /// The account writes (writing.md, section 8): Répondre, Répondre à
    /// tous, Transférer at the foot.
    pub writes: bool,
    /// The conversation's composer is open: the foot's buttons hide.
    pub composing: bool,
    /// A reply of the conversation on its way: "Ta réponse · <état>".
    pub going: Option<crate::sending::Going>,
    /// The desktop's reduced motion: a still spinner, no carry after a
    /// flick.
    pub still: bool,
    /// The window opened the conversation by itself after a gesture, and
    /// it is not his yet: his first press or scroll in it is said.
    pub unasked: bool,
    /// The mails whose unsubscribing is held: their heads offer none.
    pub unsubscribing: &'a std::collections::HashSet<owl_types::LocalId>,
    /// "Imprimer" is offered: the desktop has the Print portal.
    pub print: bool,
}

impl Cx<'_> {
    pub(super) fn gmail(&self) -> bool {
        self.account
            .and_then(|a| a.settings.as_ref())
            .is_none_or(|s| s.provider == owl_config::Provider::Gmail)
    }

    pub(super) fn address(&self) -> Option<&str> {
        Some(self.account?.settings.as_ref()?.address.as_str())
    }
}

/// A refused gesture's line: "Gmail a refusé : <ses mots>".
pub(super) fn refused_said(cx: Cx<'_>, words: &str) -> String {
    if cx.gmail() {
        triage::said_gmail(cx.lang, words)
    } else {
        triage::said_server(cx.lang, words)
    }
}

/// Why the conversation is important, as its line says it (triage.md,
/// section 9), and whether "Pas important" follows: on a mark only, the
/// fact of a mail written to you directly being the mail's own.
pub(super) fn important_said(lang: Lang, important: &Important) -> (String, bool) {
    match important {
        Important::Direct { sender } => {
            let name = sender.split_whitespace().next().unwrap_or(sender);
            (words::important(lang, name), false)
        }
        Important::Marked {
            by: Some(agent), ..
        } => (words::marked_by(lang, agent.as_str()), true),
        // On a plain server the mark is a keyword, and said as one.
        Important::Marked { by: None, label } if label == IMPORTANT_KEYWORD => {
            (words::marked_keyword(lang, label), true)
        }
        Important::Marked { by: None, label } => (words::marked_label(lang, label), true),
    }
}

/// The conversation's column, at most (`.rin`; #173, opening.md section
/// 6.4.1): fluid with the pane up to 1100 px, a mail's text up to 840.
pub(super) const COLUMN: f32 = 1100.0;
/// The column's margins, each side (`.rin`'s `padding: 0 24px`).
pub(super) const MARGIN: f32 = 24.0;

impl Reader {
    pub fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        self.view_with(cx, None)
    }

    /// The conversation, `below` it a reply's composer (writing.md,
    /// section 2).
    pub fn view_with<'a>(
        &'a self,
        cx: Cx<'a>,
        below: Option<Element<'a, Msg>>,
    ) -> Element<'a, Msg> {
        let t = cx.look.t;
        let Some(shown) = &self.shown else {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        };
        let mut content = column![].spacing(0);
        let subject = shown
            .mails
            .last()
            .map(|m| m.read.subject.clone())
            .unwrap_or_default();
        content = content.push(
            container(
                text(subject)
                    .size(26.0)
                    .line_height(1.2)
                    .font(fonts::LITERATA)
                    .color(t.text),
            )
            .padding(Padding::default().bottom(10.0)),
        );
        content = content.push(self.facts(cx));
        if let Some(found) = self.found_view(cx) {
            content = content.push(found);
        }
        let last = shown.mails.len().saturating_sub(1);
        for (n, mail) in shown.mails.iter().enumerate() {
            if let Some(suspect) = suspect_box(cx, mail) {
                content = content.push(container(suspect).padding(Padding::default().bottom(14.0)));
            }
            content = content.push(ui::message_head::divider(cx.look));
            // Where the reading starts, below mails folded above it.
            let marked = n > 0 && shown.to_read == Some(mail.read.id);
            content = content.push(
                container(self.message(cx, mail, n == last, marked))
                    .id(super::anchor::mail_id(mail.read.id)),
            );
        }
        content = content.push(ui::message_head::divider(cx.look));
        if let Some(below) = below {
            content = content.push(container(below).padding(Padding::default().top(20.0)));
        } else if let Some(going) = cx.going.filter(|g| g.state != owl_types::OutboxState::Held) {
            content = content.push(
                container(ui::reply::pending(
                    cx.look,
                    owl_words::outbox::YOUR_REPLY.get(cx.lang),
                    crate::sending::short(cx.lang, going),
                ))
                .padding(Padding::default().top(14.0).left(INDENT)),
            );
        }
        let column = container(content.width(Length::Fill))
            .id(super::column_id())
            .max_width(COLUMN)
            .padding(Padding {
                top: 24.0,
                right: MARGIN,
                bottom: 60.0,
                left: MARGIN,
            });
        let scroll = ui::wheel(
            scrollable(container(column).center_x(Length::Fill))
                .id(super::scrollable_id())
                .height(Length::Fill),
        )
        .still(cx.still);
        let scroll = super::anchor::anchor(
            scroll,
            super::scrollable_id(),
            shown.generation,
            shown.mails.iter().map(|m| m.read.id),
            Msg::Settled,
        )
        .opening(shown.to_read.filter(|_| shown.opening))
        .on_touched(cx.unasked.then_some(Msg::Touched));
        let mut layers = stack![scroll].width(Length::Fill).height(Length::Fill);
        if let Some(status) = self.status(cx) {
            layers = layers.push(
                container(status)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(10)
                    .align_x(Alignment::Start)
                    .align_y(Alignment::End),
            );
        }
        if self.popover {
            layers = layers.push(
                mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                    .on_press(Msg::ClosePopover),
            );
            layers = layers.push(
                container(opaque(self.popover_card(cx)))
                    .width(Length::Fill)
                    .padding(Padding::default().top(4.0).right(12.0))
                    .align_x(Alignment::End),
            );
        }
        let mut pane = column![self.toolbar(cx), ui::banner::rule(t.div)]
            .push(self.find_bar(cx))
            .push(layers)
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some(foot) = self.foot(cx) {
            pane = pane.push(foot);
        }
        pane.into()
    }

    /// Whether the foot's buttons show: the account writes and the
    /// conversation's composer is closed.
    pub fn writes_at_foot(&self, cx: &Cx<'_>) -> bool {
        // A suspect mail offers no reply at hand (the mockup's S40): its
        // facts are read first, and replying stays a deliberate key.
        let suspect = self.shown.as_ref().is_some_and(|s| {
            s.mails
                .iter()
                .any(|m| m.trust.as_ref().is_some_and(|t| t.suspect()))
        });
        self.shown.is_some() && cx.writes && !cx.composing && !suspect
    }

    /// Whether the last mail has recipients besides its sender and the
    /// user: then Répondre à tous shows, filled.
    pub(super) fn others(&self, cx: &Cx<'_>) -> bool {
        let Some(last) = self.shown.as_ref().and_then(|s| s.mails.last()) else {
            return false;
        };
        let me = cx.address();
        let mut seen: Vec<&str> = Vec::new();
        for person in last
            .read
            .from
            .iter()
            .chain(&last.read.to)
            .chain(&last.read.cc)
        {
            let address = person.address.as_str();
            if me.is_some_and(|me| address.eq_ignore_ascii_case(me))
                || seen.iter().any(|s| s.eq_ignore_ascii_case(address))
            {
                continue;
            }
            seen.push(address);
        }
        seen.len() > 1
    }

    /// The writing pinned at the reader's foot (`.rfoot`, S40): Répondre,
    /// Répondre à tous when the mail has other recipients, Transférer;
    /// the likely reply filled in the account's colour, the others
    /// outlined; their keys in their tips. Under the scrolled column, so
    /// it never scrolls away.
    fn foot<'a>(&'a self, cx: Cx<'a>) -> Option<Element<'a, Msg>> {
        use crate::composer::Open;
        use crate::shortcut;
        if !self.writes_at_foot(&cx) {
            return None;
        }
        let (look, lang) = (cx.look, cx.lang);
        let others = self.others(&cx);
        let kind = |filled: bool| {
            if filled {
                ui::button::Kind::Primary
            } else {
                ui::button::Kind::Plain
            }
        };
        let mut buttons = row![
            ui::button(look, words::REPLY.get(lang))
                .roomy()
                .kind(kind(!others))
                .icon(Icon::Reply)
                .tip_key(shortcut::REPLY)
                .on_press(self.write(Open::reply))
        ]
        .spacing(10);
        if others {
            buttons = buttons.push(
                ui::button(look, words::REPLY_ALL.get(lang))
                    .roomy()
                    .primary()
                    .icon(Icon::ReplyAll)
                    .tip_key(shortcut::REPLY_ALL)
                    .on_press(self.write(Open::reply_all)),
            );
        }
        buttons = buttons.push(
            ui::button(look, words::FORWARD.get(lang))
                .roomy()
                .icon(Icon::Forward)
                .tip_key(shortcut::FORWARD)
                .on_press(self.write(Open::forward)),
        );
        // `.rfin`: the column's width, its buttons under the bodies.
        let inner = container(buttons.wrap().vertical_spacing(10))
            .max_width(COLUMN)
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: MARGIN,
                bottom: 0.0,
                left: MARGIN + INDENT,
            });
        let (paper, div) = (look.t.paper, look.t.div);
        Some(
            column![
                ui::banner::rule(div),
                container(container(inner).center_x(Length::Fill))
                    .width(Length::Fill)
                    .padding([12, 0])
                    .style(move |_| container::Style {
                        background: Some(paper.into()),
                        ..container::Style::default()
                    }),
            ]
            .into(),
        )
    }

    /// The composer opened by `open` on the conversation shown, its newest
    /// message not the user's answered.
    pub(super) fn write(
        &self,
        open: fn(
            owl_types::AccountId,
            owl_store::ConversationId,
            Option<owl_types::LocalId>,
        ) -> crate::composer::Open,
    ) -> Msg {
        match &self.shown {
            Some(shown) => Msg::Compose(Box::new(crate::composer::Msg::Open(open(
                shown.account.clone(),
                shown.conversation,
                None,
            )))),
            None => Msg::Done,
        }
    }

    /// The toolbar (`.rtool`, S40): the triage, flat. "Plus tard" (its
    /// picker hangs under it), "Ranger" (or "Remettre dans la boîte" out
    /// of the inbox), "Non lu", "Corbeille" (S53) and "Spam", or
    /// "Remettre" alone in the Trash (S52); then "Pas pour les agents",
    /// pressed when set apart by hand. Writing is at the foot; "Texte
    /// brut" is its key `t` alone.
    ///
    /// The six hold on one line in a 1280 px window, where the pane is
    /// 647 px wide (decided 2026-12-17): no room between the buttons (the
    /// mockup's `.rtool` has 2 px), each one 10 px of margin a side (its
    /// `.tb` has 12). In French they need about 622 px: the bar wraps
    /// where the window is under about 1256 px.
    fn toolbar<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let Some(shown) = &self.shown else {
            return Space::new().into();
        };
        let mut tools = row![].align_y(Alignment::Center);
        let vsep = || {
            // `.vsep`: 1 px, 4 px of room each side.
            let div = cx.look.t.div;
            container(container(Space::new().width(1).height(18)).style(move |_| {
                container::Style {
                    background: Some(div.into()),
                    ..container::Style::default()
                }
            }))
            .padding([0, 4])
        };
        if let Some(row) = shown.read.as_ref().and_then(|r| r.row.as_ref()) {
            let lang = cx.lang;
            let offered = Tools::of(row, cx.offers);
            let tool = |a: Act| {
                let face = a.face(lang);
                let button = match a {
                    // One word on the button, its gesture in its tip.
                    Act::Spam => {
                        ui::tool_button(cx.look, face.icon, triage::SPAM.get(lang)).tip(face.words)
                    }
                    _ => ui::tool_button(cx.look, face.icon, face.words),
                }
                .on_press_maybe(cx.linked.then_some(Msg::Act(a)));
                match face.key {
                    Some(key) => button.key(key),
                    None => button,
                }
            };
            if offered.later {
                let later =
                    ui::tool_button(cx.look, Icon::Clock, owl_words::later::TITLE.get(lang))
                        .key(crate::shortcut::LATER)
                        .pressed(cx.picker.is_some())
                        .on_press_maybe(cx.linked.then_some(Msg::Later(crate::later::Msg::Open(
                            crate::later::From::Reader,
                        ))));
                let picker = cx
                    .picker
                    .map(|p| p.view(cx.look, lang, &cx.clock, Msg::Later));
                tools = tools.push(ui::anchored(
                    later,
                    picker,
                    Msg::Later(crate::later::Msg::Close),
                ));
            }
            for act in offered.bar() {
                tools = tools.push(tool(act));
            }
        }
        let triage = shown.read.as_ref().is_some_and(|r| r.row.is_some());
        let by_hand = shown.read.as_ref().is_some_and(|r| r.by_hand);
        let mut apart = ui::tool_button(cx.look, Icon::Shield, words::NOT_FOR_AGENTS.get(cx.lang))
            .pressed(by_hand || self.popover);
        if cx.linked {
            apart = apart.on_press(Msg::Apart);
        }
        // The separator goes to the next line with the button after it,
        // never left at the end of the triage's.
        tools = if triage {
            tools.push(row![vsep(), apart].align_y(Alignment::Center))
        } else {
            tools.push(apart)
        };
        // "Imprimer", the bar's last (the mockup's S59).
        if cx.print {
            let print =
                ui::tool_button(cx.look, Icon::Print, owl_words::print::BUTTON.get(cx.lang))
                    .key(owl_words::print::KEY.get(cx.lang))
                    .on_press(Msg::Print(None));
            tools = tools.push(row![vsep(), print].align_y(Alignment::Center));
        }
        // `.rtool` wraps when the pane is narrow.
        container(tools.wrap().vertical_spacing(2))
            .width(Length::Fill)
            .padding([8, 12])
            .into()
    }

    /// The conversation's lines of fact (`.rwhy`, `.forge`).
    fn facts<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let lang = cx.lang;
        let look = cx.look;
        let mut out = column![].spacing(0);
        let Some(read) = self.shown.as_ref().and_then(|s| s.read.as_ref()) else {
            return out.into();
        };
        // A gesture the server refused, until sent again or left: its own
        // line, before the others (`.rwhy` wraps it there in the mockup).
        if let Some(refused) = read.row.as_ref().and_then(|r| r.refused.as_ref()) {
            let said = refused_said(cx, refused.words.as_deref().unwrap_or_default());
            let record = refused.record.0;
            let mut line = row![ui::line(look, said).mark(Mark::Unread)]
                .spacing(8)
                .align_y(Alignment::Center);
            for (words, retry) in [(triage::RETRY, true), (triage::LEAVE, false)] {
                line = line.push(
                    ui::link(look, words.get(lang))
                        .size(12.5)
                        .on_press_maybe(cx.linked.then_some(Msg::Refused { retry, record })),
                );
            }
            let more = (read.row.as_ref().is_some_and(|r| r.important) && read.important.is_some())
                || (cx.gmail() && read.gm_thrid.is_some());
            let below = if more { 8.0 } else { 18.0 };
            out = out.push(container(line).padding(Padding::default().bottom(below)));
        }
        let mut facts = row![].spacing(8).align_y(Alignment::Center);
        let mut any = false;
        // The row's dot decides (a suspect mail is never important); the
        // store's reason words it.
        if let Some(row) = &read.row
            && row.important
            && let Some(important) = &read.important
        {
            let (said, mark) = important_said(lang, important);
            facts = facts.push(ui::line(look, said).mark(Mark::Important));
            if mark {
                facts = facts.push(
                    ui::link(look, words::NOT_IMPORTANT.get(lang))
                        .size(12.5)
                        .on_press_maybe(cx.linked.then_some(Msg::Act(Act::Unimportant))),
                );
            }
            any = true;
        }
        facts = facts.push(Space::new().width(Length::Fill));
        if cx.gmail() && read.gm_thrid.is_some() {
            facts = facts.push(
                ui::link(look, words::OPEN_IN_GMAIL.get(lang))
                    .icon(Icon::External)
                    .size(12.5)
                    .on_press(Msg::OpenInGmail),
            );
            any = true;
        }
        if any {
            out = out.push(container(facts).padding(Padding::default().bottom(18.0)));
        }
        if let Some(row) = &read.row {
            if !row.apart.is_empty() {
                let reasons: Vec<&str> = row
                    .apart
                    .iter()
                    .map(|r| crate::list::reason(lang, *r))
                    .collect();
                out = out.push(forge(
                    look,
                    Icon::Shield,
                    words::apart(lang, reasons.join(" ; ")),
                ));
            }
            if row.gone {
                let words = if cx.gmail() {
                    words::GONE_GMAIL
                } else {
                    words::GONE_SERVER
                };
                out = out.push(forge(look, Icon::Info, words.get(lang).to_owned()));
            }
        }
        out.into()
    }

    /// A message: its head, folded or open; open, what the window says of
    /// it, its body, its attachments.
    fn message<'a>(
        &'a self,
        cx: Cx<'a>,
        mail: &'a Mail,
        last: bool,
        marked: bool,
    ) -> Element<'a, Msg> {
        let look = cx.look;
        let m = &mail.read;
        let Head {
            name,
            face,
            address,
            me,
            to,
            date,
            start,
        } = self.head(cx, mail);
        if !mail.open {
            let mut head = ui::message_head(look, name, address)
                .folded(start, !m.attachments.is_empty())
                .date(date)
                .on_press(Msg::Toggle(m.id));
            if me {
                head = head.me().face(face);
            }
            return head.into();
        }
        let mut head = ui::message_head(look, name, address)
            .to(to)
            .date(date)
            .marked(marked);
        if cx.print {
            head = head.print(
                owl_words::print::THIS_MAIL.get(cx.lang),
                Msg::Print(Some(m.id)),
            );
        }
        if me {
            head = head.me().face(face);
        }
        if !last {
            head = head.on_press(Msg::Toggle(m.id));
        }
        if let Some((newest, shown)) = self
            .shown()
            .and_then(|s| s.read.as_ref())
            .map(|r| &r.unsubscribe)
            && *newest == m.id
        {
            if let Some(left) = shown.left {
                head = head.left(
                    crate::list::left_words(cx.lang, &cx.clock, left),
                    left.since > 0,
                );
            }
            if let Some(way) = &shown.way
                && cx.writes
                && !cx.unsubscribing.contains(&m.id)
            {
                head = head.unsubscribe(
                    owl_words::unsubscribe::BUTTON.get(cx.lang),
                    Msg::Unsubscribe(m.id, way.clone()),
                );
            }
        }
        let mut inside = column![].spacing(8);
        for card in self.invitation_cards(cx, mail) {
            inside = inside.push(card);
        }
        for line in self.lines(cx, mail) {
            inside = inside.push(line);
        }
        inside = inside.push(self.body(cx, mail));
        let hide = self.has_card(m.id);
        let shown = |a: &owl_store::AttachmentRead| !(hide && super::invitations::calendar_part(a));
        if m.attachments.iter().any(shown) && !m.headers_only {
            inside = inside.push(attachments(cx, mail, hide));
        }
        if let Some(notice) = &mail.notice {
            inside = inside.push(ui::line(look, notice.clone()).mark(Mark::Icon(Icon::Info)));
        }
        column![
            head,
            // `.mbody`: text's measure at most, in a wider column. The cap
            // is on the row: a row gives a Fill child its whole share as
            // its least width, past the child's own max_width.
            container(row![
                Space::new().width(INDENT),
                container(inside.width(Length::Fill)).padding(Padding::default().bottom(18.0))
            ])
            .max_width(INDENT + owl_reader::protocol::MEASURE as f32)
        ]
        .into()
    }

    /// What a message's head says: who, to whom, when; folded, the start
    /// of its text and a short date.
    pub(super) fn head(&self, cx: Cx<'_>, mail: &Mail) -> Head {
        let lang = cx.lang;
        let m = &mail.read;
        let from = m.from.first();
        let me = from
            .zip(cx.address())
            .is_some_and(|(f, a)| f.address.eq_ignore_ascii_case(a));
        let name = if me {
            words::ME.get(lang).to_owned()
        } else {
            from.and_then(|f| f.name.clone())
                .or_else(|| from.map(|f| f.address.clone()))
                .unwrap_or_else(|| m.sender.clone())
        };
        // The avatar's initials: the owner's own name, not "Toi".
        let face = from
            .and_then(|f| f.name.clone())
            .or_else(|| from.map(|f| f.address.clone()))
            .unwrap_or_else(|| m.sender.clone());
        let address = if me {
            String::new()
        } else {
            from.map(|f| f.address.clone()).unwrap_or_default()
        };
        let moment = cx.clock.local(m.date);
        let today = cx.clock.today();
        if !mail.open {
            let start = self
                .shown
                .as_ref()
                .and_then(|s| s.read.as_ref())
                .and_then(|r| {
                    let at = r.messages.iter().position(|x| x.id == m.id)?;
                    r.snippets.get(at).cloned().flatten()
                })
                .unwrap_or_default();
            return Head {
                name,
                face,
                address,
                me,
                to: String::new(),
                date: when::short(lang, moment, today),
                start,
            };
        }
        let to = match m.to.first() {
            Some(to)
                if cx
                    .address()
                    .is_some_and(|a| to.address.eq_ignore_ascii_case(a)) =>
            {
                words::TO_YOU.get(lang).to_owned()
            }
            Some(to) => words::to(lang, to.name.clone().unwrap_or_else(|| to.address.clone())),
            None => String::new(),
        };
        Head {
            name,
            face,
            address,
            me,
            to,
            date: format!(
                "{}, {}",
                when::long_day(lang, moment.day, today),
                when::time(lang, moment)
            ),
            start: String::new(),
        }
    }

    /// What the window says of a mail, above its body, as lines.
    fn lines<'a>(&'a self, cx: Cx<'a>, mail: &'a Mail) -> Vec<Element<'a, Msg>> {
        self.said_lines(cx, mail)
            .into_iter()
            .map(|said| {
                let mut line = ui::line(cx.look, said.words).mark(Mark::Icon(said.icon));
                if said.dash {
                    line = line.dash();
                }
                for (label, on_press) in said.links {
                    line = line.link(label, on_press);
                }
                line.into()
            })
            .collect()
    }

    /// What the window says of a mail, above its body: one check alone,
    /// its damage, its remote images, its hidden text. The lines' words
    /// and links, for the view and for screen readers.
    pub(super) fn said_lines(&self, cx: Cx<'_>, mail: &Mail) -> Vec<SaidLine> {
        let lang = cx.lang;
        let mut out = Vec::new();
        if let Some(trust) = &mail.trust
            && !trust.suspect()
        {
            if let Some(auth) = trust.auth.as_ref().filter(|a| a.fails()) {
                out.push(SaidLine::new(
                    Icon::Shield,
                    auth_words(cx, auth).replace(CODE, ""),
                ));
            }
            for d in &trust.deceptive_links {
                out.push(SaidLine::new(
                    Icon::Shield,
                    words::deceptive(
                        lang,
                        words::Deceptive {
                            text: d.text_domain.clone(),
                            target: d.target_domain.clone(),
                        },
                    ),
                ));
            }
        }
        let damaged = matches!(mail.body, Body::Damaged)
            || mail.read.state == owl_store::MessageState::Damaged
            || matches!(&mail.body, Body::Read { content, .. } if content.display.damaged);
        if damaged {
            out.push(SaidLine::new(Icon::Warn, words::DAMAGED.get(lang)));
        }
        let laid = match &mail.body {
            Body::Read { doc: Some(doc), .. } => doc.laid.as_deref(),
            _ => None,
        };
        if mail.remote > 0 && !mail.plain {
            let allowed = self.images_allowed(mail.read.id);
            let id = mail.read.id;
            let mut line = if allowed {
                let words = if mail.by_sender {
                    let from = mail
                        .trust
                        .as_ref()
                        .and_then(|t| t.from.clone())
                        .unwrap_or_default();
                    words::images_shown_for(lang, from)
                } else {
                    words::IMAGES_SHOWN_ONCE.get(lang).to_owned()
                };
                SaidLine::new(Icon::Image, words)
                    .link(words::BLOCK_AGAIN.get(lang), Some(Msg::ImagesOff(id)))
            } else {
                let mut line =
                    SaidLine::new(Icon::Image, words::images_blocked(lang, mail.remote as u64))
                        .link(words::SHOW_ONCE.get(lang), Some(Msg::ImagesOnce(id)));
                if always_offered(mail)
                    && cx.linked
                    && let Some(from) = mail.trust.as_ref().and_then(|t| t.from.clone())
                {
                    line = line.link(words::show_always(lang, from), Some(Msg::ImagesAlways(id)));
                }
                line
            };
            line.dash = true;
            out.push(line);
            if allowed
                && let Images::Fetched { failed, .. } = mail.images
                && failed > 0
            {
                let mut failed =
                    SaidLine::new(Icon::Image, words::images_failed(lang, failed as u64));
                failed.dash = true;
                out.push(failed);
            }
        }
        if let Some(laid) = laid
            && laid.hidden_chars > 0
        {
            let mut hidden = SaidLine::new(
                Icon::Info,
                words::hidden_text(lang, laid.hidden_chars as u64),
            );
            hidden.dash = true;
            out.push(hidden);
        }
        out
    }

    /// A mail's body: its tiles, its text when the reader could not draw
    /// it, or what stands for it.
    fn body<'a>(&'a self, cx: Cx<'a>, mail: &'a Mail) -> Element<'a, Msg> {
        let (lang, look) = (cx.lang, cx.look);
        let t = look.t;
        let id = mail.read.id;
        match &mail.body {
            Body::Waiting => Space::new().height(8).into(),
            Body::HeadersOnly => headers_only(cx, mail),
            Body::Damaged => Space::new().into(),
            Body::Missing | Body::Unreadable => ui::line(look, words::NOT_SHOWN.get(lang))
                .mark(Mark::Icon(Icon::Warn))
                .into(),
            Body::Read {
                content,
                doc,
                fallback,
            } => {
                let display = &content.display;
                if display.encrypted {
                    return ui::line(look, words::ENCRYPTED.get(lang))
                        .mark(Mark::Icon(Icon::Shield))
                        .into();
                }
                if *fallback || (doc.is_none() && self.reader_down()) {
                    return match &display.text {
                        // Text's measure, as the reader's plain mail.
                        Some(plain) => container(
                            text(plain.trim().to_owned())
                                .size(16.0)
                                .line_height(1.65)
                                .font(fonts::LITERATA)
                                .color(t.text)
                                .width(Length::Fill),
                        )
                        .max_width(owl_reader::protocol::MEASURE as f32)
                        .into(),
                        None => ui::line(look, words::NOT_SHOWN.get(lang))
                            .mark(Mark::Icon(Icon::Warn))
                            .dash()
                            .link(window::RETRY.get(lang), Some(Msg::Retry(id)))
                            .into(),
                    };
                }
                let Some(doc) = doc else {
                    return Space::new().height(8).into();
                };
                let Some(laid) = &doc.laid else {
                    return Space::new().height(8).into();
                };
                let doc_id = doc.id;
                let on_link = self.hover.is_some_and(|(d, _)| d == doc_id);
                let reveal = self.reveal.filter(|(d, _)| *d == doc_id).map(|(_, r)| r);
                page(
                    laid.width,
                    laid.height,
                    self.scale,
                    doc.width,
                    &doc.tiles,
                    &doc.asked,
                    move |event: PageEvent| Msg::Page(doc_id, event),
                )
                .on_link(on_link)
                .reveal(reveal)
                .centre(self.reveal_centre)
                .rim(t.ctlrim)
                .double_click(self.double_click)
                .into()
            }
        }
    }

    fn reader_down(&self) -> bool {
        matches!(self.process, super::Process::Down)
    }

    /// The status line: the link under the pointer or focused, its real
    /// target (CONT-13).
    fn status<'a>(&'a self, cx: Cx<'a>) -> Option<Element<'a, Msg>> {
        let (doc, index) = self.hover.or(self.focus)?;
        let (_, _, link) = self
            .links()
            .into_iter()
            .find(|(d, i, _)| *d == doc && *i == index)?;
        let host = url::Url::parse(link.target.trim())
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        let mut line = match super::mailto_said(cx.lang, link.target.trim()) {
            Some((said, domain)) => ui::status_line(cx.look, said, domain),
            None => ui::status_line(
                cx.look,
                link.target.clone(),
                owl_facts::links::registrable(&host),
            ),
        };
        if let Some(d) = owl_facts::links::deceptive(&link.text, &link.target) {
            line = line.note(words::text_says_lead(
                cx.lang,
                words::TextSaysLead {
                    text: d.text_domain,
                    target: d.target_domain,
                },
            ));
        } else if let Some(name) = owl_facts::links::redirector(&host) {
            line = line.note(words::redirector(cx.lang, name.to_owned()));
        }
        Some(line.into())
    }

    /// "Pas pour les agents"'s popover (`.pop`): this mail, its sender,
    /// its domain (not a public webmail's).
    fn popover_card<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let (lang, look) = (cx.lang, cx.look);
        let close = ui::hint(owl_words::toast::CLOSE.get(lang)).key(crate::shortcut::escape(lang));
        let mut card = ui::popover(
            look,
            words::NOT_FOR_AGENTS.get(lang),
            close,
            Msg::ClosePopover,
        );
        for (_, label, apart) in self.apart_choices(lang) {
            card = card.push(ui::popover::choice(look, label, Msg::ApartChosen(apart)));
        }
        card.into()
    }

    /// The deceptive link's sheet (the mockup's "Ce lien ne va pas où il
    /// le dit"): what the text shows, where it leads; "Ne pas ouvrir" the
    /// default.
    pub fn link_sheet<'a, M: Clone + 'a>(
        &'a self,
        look: Look,
        lang: Lang,
        wrap: impl Fn(Msg) -> M,
    ) -> Option<ui::sheet::Sheet<'a, M>> {
        let sheet = self.sheet.as_ref()?;
        let facts = ui::facts(
            look,
            vec![
                ui::fact(look, words::LINK_SHOWS.get(lang), sheet.text.clone()),
                ui::fact(look, words::LINK_LEADS.get(lang), sheet.target.clone())
                    .tone(ui::facts::Tone::Warning),
            ],
        );
        Some(
            ui::sheet(look, words::LINK_TITLE.get(lang))
                .push(facts)
                .action(ui::button(look, sheet.anyway(lang)).on_press(wrap(Msg::OpenAnyway)))
                .action(
                    ui::button(look, words::DO_NOT_OPEN.get(lang))
                        .primary()
                        .on_press(wrap(Msg::CloseSheet)),
                ),
        )
    }
}

/// A message's head in words.
pub(super) struct Head {
    pub name: String,
    /// Whose initials the avatar shows: the sender's own name.
    pub face: String,
    /// Empty for the user's own mail.
    pub address: String,
    pub me: bool,
    pub to: String,
    pub date: String,
    /// Folded, the start of its text.
    pub start: String,
}

/// A line the window says of a mail: its words, its mark, its links.
pub(super) struct SaidLine {
    pub icon: Icon,
    pub words: String,
    /// Dashed above (`.line.dash`): what the window did to the mail.
    pub dash: bool,
    pub links: Vec<(String, Option<Msg>)>,
}

impl SaidLine {
    fn new(icon: Icon, words: impl Into<String>) -> SaidLine {
        SaidLine {
            icon,
            words: words.into(),
            dash: false,
            links: Vec::new(),
        }
    }

    fn link(mut self, label: impl Into<String>, on_press: Option<Msg>) -> SaidLine {
        self.links.push((label.into(), on_press));
        self
    }
}

/// A fact in a tinted box (`.forge`): "Pas pour les agents : …", "Plus
/// sur Gmail : …".
fn forge<'a>(look: Look, mark: Icon, words: String) -> Element<'a, Msg> {
    let t = look.t;
    let soft = t.soft;
    container(
        row![
            ui::icon(mark, 15.0, t.text2),
            text(words).size(12.5).color(t.text2).width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 10])
    .style(move |_| container::Style {
        background: Some(soft.into()),
        border: Border::default().rounded(10.0),
        ..container::Style::default()
    })
    .into()
}

/// The failing methods in words, their names as code.
pub(super) fn auth_words(cx: Cx<'_>, auth: &owl_facts::Auth) -> String {
    let names: Vec<String> = auth
        .failing()
        .into_iter()
        .map(|(method, _)| method.to_ascii_uppercase())
        .collect();
    let and = format!(" {} ", words::AND.get(cx.lang));
    let methods = match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{}{and}{last}", init.join(", ")),
    };
    if cx.gmail() {
        words::auth_gmail(cx.lang, methods)
    } else {
        words::auth_server(cx.lang, methods)
    }
}

/// Both checks failed: the box above the body (choice 8).
fn suspect_box<'a>(cx: Cx<'a>, mail: &'a Mail) -> Option<Element<'a, Msg>> {
    let trust = mail.trust.as_ref().filter(|t| t.suspect())?;
    let mut sus = ui::suspect(cx.look, words::CHECKED_HERE.get(cx.lang));
    if let Some(auth) = &trust.auth {
        sus = sus.fact(auth_words(cx, auth));
    }
    for d in &trust.deceptive_links {
        sus = sus.fact(words::deceptive(
            cx.lang,
            words::Deceptive {
                text: format!("{CODE}{}{CODE}", d.text_domain),
                target: format!("{CODE}{}{CODE}", d.target_domain),
            },
        ));
    }
    Some(sus.into())
}

/// A header-only message (`.hdronly`): what is copied, and "Le copier
/// maintenant", or the copy's state when it is stopped.
fn headers_only<'a>(cx: Cx<'a>, mail: &'a Mail) -> Element<'a, Msg> {
    let (lang, look) = (cx.lang, cx.look);
    let t = look.t;
    let mut parts = column![
        text(words::HEADERS_ONLY.get(lang))
            .size(13.5)
            .font(fonts::MANROPE_BOLD)
            .color(t.text)
    ]
    .spacing(8);
    // Stopped, waiting for its go or its budget: nothing comes now.
    let stopped = cx
        .state
        .map(|sync| AccountState::of(sync, &cx.clock))
        .filter(|s| {
            s.stops_copy()
                || matches!(
                    s,
                    AccountState::WaitingToStart | AccountState::Budget { .. }
                )
        });
    match (stopped, &mail.fetch_now) {
        (Some(state), _) => {
            let settings = cx.account.and_then(|a| a.settings.as_ref());
            let said = Said {
                lang,
                name: cx.account.map(|a| a.name.as_str()).unwrap_or_default(),
                address: cx.address().unwrap_or_default(),
                gmail: cx.gmail(),
                host: settings.and_then(|s| s.server.as_deref()),
                smtp: settings.map(|s| s.smtp.as_str()),
                goa: settings.is_some_and(|s| s.sign_in == owl_config::SignInMethod::Goa),
            };
            let (_, words) = state.pill(&said);
            parts = parts.push(text(words).size(12.5).color(t.faint));
        }
        (None, FetchNow::Asking) => {
            parts = parts.push(ui::spinner(look, (!cx.still).then_some(0.0)));
        }
        (None, fetch) => {
            let mut fetch_button = ui::button(look, words::FETCH_NOW.get(lang))
                .small()
                .icon(Icon::Out);
            if cx.linked {
                fetch_button = fetch_button.on_press(Msg::FetchNow(mail.read.id));
            }
            parts = parts.push(fetch_button);
            if let FetchNow::Said(said) = fetch {
                parts = parts.push(text(said.clone()).size(12.5).color(t.stuck_t));
            }
        }
    }
    let rim = t.ctlrim;
    container(parts)
        .max_width(560)
        .padding([14, 16])
        .style(move |_| container::Style {
            border: Border::default().rounded(12.0).color(rim).width(1.0),
            ..container::Style::default()
        })
        .into()
}

/// The attachments' cards (`.att`), each with its actions.
fn attachments<'a>(cx: Cx<'a>, mail: &'a Mail, hide_calendar: bool) -> Element<'a, Msg> {
    let (lang, look) = (cx.lang, cx.look);
    let kinds = match &mail.body {
        Body::Read { content, .. } => Some(&content.kinds),
        _ => None,
    };
    let cards = mail
        .read
        .attachments
        .iter()
        .enumerate()
        .filter(|(_, a)| !(hide_calendar && super::invitations::calendar_part(a)))
        .map(|(n, a)| {
            let kind = kinds.and_then(|k| k.get(n));
            let name = files::display_name(a.name.as_deref().unwrap_or_default());
            let badge = kind
                .map(|k| k.badge.clone())
                .unwrap_or_else(|| "…".to_owned());
            let (status, said) = text_status(lang, a, kind);
            let mut card = ui::attachment(look, badge, name, number::size(lang, a.size))
                .image(kind.is_some_and(|k| k.image))
                .status(status, said);
            if let Some(kind) = kind {
                if !kind.program {
                    card = card.open(words::OPEN.get(lang), Msg::OpenAttachment(mail.read.id, n));
                }
                card = card.save(words::SAVE.get(lang), Msg::SaveAttachment(mail.read.id, n));
            }
            card.into()
        });
    row(cards).spacing(8).wrap().vertical_spacing(8).into()
}

/// What became of an attachment's text, in the mockup's words.
pub(super) fn text_status(
    lang: Lang,
    a: &AttachmentRead,
    kind: Option<&files::Kind>,
) -> (String, ui::attachment::Said) {
    use ui::attachment::Said;
    let encrypted = a.mime_type.contains("pgp") || a.mime_type.contains("pkcs7");
    let (words, said) = match a.text {
        _ if encrypted => (words::TEXT_ENCRYPTED, Said::Not),
        TextStatus::Text => (words::TEXT_OK, Said::Read),
        TextStatus::Pending => (words::TEXT_PENDING, Said::Plain),
        TextStatus::NoText if kind.is_some_and(|k| k.image) => (words::TEXT_IMAGE, Said::Plain),
        TextStatus::NoText => (words::TEXT_NONE, Said::Plain),
        TextStatus::TooLarge | TextStatus::Bomb => (words::TEXT_BIG, Said::Not),
        TextStatus::WorkerDied | TextStatus::TimedOut => (words::TEXT_FAILED, Said::Not),
    };
    (words.get(lang).to_owned(), said)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Section 9's line says what hocus-owl knows of a mark: the agent, a
    /// Gmail label, or a plain server's keyword.
    #[test]
    fn a_mark_is_said_as_what_it_is() {
        let fr = Lang::French;
        let label = |label: &str| Important::Marked {
            by: None,
            label: label.to_owned(),
        };
        assert_eq!(
            important_said(fr, &label("Marqué important")),
            (
                "Important\u{202F}: marqué important (libellé «\u{202F}Marqué important\u{202F}»)"
                    .to_owned(),
                true
            )
        );
        assert_eq!(
            important_said(fr, &label(IMPORTANT_KEYWORD)),
            (
                "Important\u{202F}: marqué important (mot-clé «\u{202F}$Important\u{202F}»)"
                    .to_owned(),
                true
            )
        );
        assert_eq!(
            important_said(Lang::English, &label(IMPORTANT_KEYWORD)).0,
            "Important: marked important (keyword “$Important”)"
        );
        let direct = Important::Direct {
            sender: "Sophie Garnier".to_owned(),
        };
        assert_eq!(
            important_said(fr, &direct),
            (
                "Important\u{202F}: Sophie t’écrit directement".to_owned(),
                false
            )
        );
    }
}
