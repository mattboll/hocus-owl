//! The list as the window draws it (the mockup's `.list`): its title and
//! the account's name, then the virtual list of rows, folds and day
//! headers, the group on screen kept at the top as the list scrolls.

use iced::widget::{Space, column, container, row, sensor, stack};
use iced::{Alignment, Element, Length, Padding};
use owl_store::{ApartReason, EntryKind, Pending, RowRead};
use owl_words::when::Day;
use owl_words::{Lang, apart, date, list as words, triage, when};

use super::{Days, Item, List, Message, Place, Spot, scrollable_id};
use crate::fonts;
use crate::theme::Look;
use crate::triage::{Act, grouped};
use crate::ui::{self, Icon, chip, day_header};

/// The list's width (section 4).
pub const WIDTH: f32 = 400.0;
/// Its title's height.
const HEAD: f32 = 41.0;

/// The list's pane, or the search's in its place: `content` at the list's
/// width, or filling a narrow window, and its line at the right.
pub fn pane<'a, M: 'a>(
    look: Look,
    fill: bool,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let (win, div) = (look.t.win, look.t.div);
    row![
        container(content)
            .width(if fill {
                Length::Fill
            } else {
                Length::Fixed(WIDTH)
            })
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(win.into()),
                ..container::Style::default()
            }),
        container(Space::new().width(1).height(Length::Fill)).style(move |_| container::Style {
            background: Some(div.into()),
            ..container::Style::default()
        }),
    ]
    .into()
}

impl Place {
    /// Its name: the list's title, the sidebar's place.
    pub fn title(self, lang: Lang) -> &'static str {
        match self {
            Place::Inbox => words::INBOX.get(lang),
            Place::Sent => words::SENT.get(lang),
            Place::AllMail => words::ALL_MAIL.get(lang),
            Place::SetApart => words::SET_APART.get(lang),
        }
    }
}

impl Days {
    /// Its header's title, and what shows at its right: today's date.
    pub fn words(self, lang: Lang, today: Day) -> (&'static str, Option<String>) {
        match self {
            Days::Today => (
                date::header::TODAY.get(lang),
                Some(when::long_day(lang, today, today)),
            ),
            Days::Yesterday => (date::header::YESTERDAY.get(lang), None),
            Days::ThisWeek => (date::header::THIS_WEEK.get(lang), None),
            Days::Earlier => (date::header::EARLIER.get(lang), None),
        }
    }
}

pub(crate) fn reason(lang: Lang, reason: ApartReason) -> &'static str {
    match reason {
        ApartReason::Secret => apart::SECRET.get(lang),
        ApartReason::Confidential => apart::CONFIDENTIAL.get(lang),
        ApartReason::Sender => apart::SENDER.get(lang),
        ApartReason::ByHand => apart::BY_HAND.get(lang),
        ApartReason::Unsure => apart::UNSURE.get(lang),
        ApartReason::Unchecked => apart::UNCHECKED.get(lang),
    }
}

/// What the list's view reads besides the list.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub look: Look,
    pub lang: Lang,
    /// The account's name, beside the title.
    pub account: &'a str,
    /// A Gmail account: "plus sur Gmail", else "plus sur le serveur".
    pub gmail: bool,
    /// The window is narrow: the list fills it (section 4).
    pub fill: bool,
}

impl List {
    pub fn view<'a>(&'a self, cx: Context<'a>) -> Element<'a, Message> {
        let look = cx.look;
        let t = look.t;
        let title = row![
            ui::text(self.place.title(cx.lang))
                .size(16.0)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(t.text),
            ui::text(cx.account)
                .size(12.0)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.faint),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let mut title = row![title, Space::new().width(Length::Fill)]
            .spacing(8)
            .align_y(Alignment::Center);
        if self.conversations().next().is_some() {
            let all = self.all_checked();
            if all && self.over_most() {
                title = title.push(
                    ui::text(triage::NEWEST.get(cx.lang))
                        .size(12.0)
                        .color(t.faint),
                );
            }
            let words = if all {
                triage::UNCHECK_ALL
            } else {
                triage::CHECK_ALL
            };
            title = title.push(ui::check_all(
                look,
                words.get(cx.lang),
                all,
                Message::CheckAll,
            ));
        }
        // 10 + 23.2 + 8, rounded: the list below starts on a whole pixel,
        // where the folds' pieces meet without a seam.
        let head = container(title)
            .padding(Padding::default().left(12.0).right(12.0).top(10.0))
            .height(HEAD);
        let range = self.on_screen();
        let body = ui::virtual_list(
            look,
            scrollable_id(),
            &self.heights,
            range,
            |i| self.item(cx, i),
            |viewport| Message::Scrolled {
                offset: viewport.absolute_offset().y,
                height: viewport.bounds().height,
            },
        );
        let body = sensor(body)
            .on_show(Message::Resized)
            .on_resize(Message::Resized);
        let mut list = stack![body];
        if let Some(sticky) = self.sticky(cx) {
            list = list.push(sticky);
        }
        let checked = self.checked();
        let mut parts = column![head];
        if !checked.is_empty() {
            let out_of_inbox = checked
                .iter()
                .filter_map(|id| self.row_of(*id))
                .all(|row| !row.inbox)
                && checked.iter().any(|id| self.row_of(*id).is_some());
            parts = parts.push(batch_bar(
                look,
                cx.lang,
                checked.len() as u64,
                out_of_inbox,
                |act| Message::Act(act, None),
                Message::Uncheck,
            ));
        }
        pane(cx.look, cx.fill, parts.push(list))
    }

    /// The group of the first item on screen, over the list's top; pushed
    /// up by the next header as it comes.
    fn sticky<'a>(&'a self, cx: Context<'a>) -> Option<Element<'a, Message>> {
        if self.offset <= 0.0 {
            return None;
        }
        let (item, room) = day_header::sticky_at(&self.heights, &self.days, self.offset)?;
        let Item::Day(days) = self.items[item] else {
            return None;
        };
        let (title, aside) = days.words(cx.lang, self.today);
        Some(day_header::sticky(cx.look, title, aside, room))
    }

    fn item<'a>(&'a self, cx: Context<'a>, i: usize) -> Element<'a, Message> {
        let look = cx.look;
        let height = self.heights.height(i);
        let content: Element<'a, Message> = match self.items[i] {
            Item::Day(days) => {
                let (title, aside) = days.words(cx.lang, self.today);
                return day_header::in_list(look, title, aside);
            }
            Item::Row(n) => {
                let row = match self.listing.entries.get(n).map(|e| e.kind) {
                    Some(EntryKind::Conversation { newest, .. }) => self.rows.get(&newest),
                    _ => None,
                };
                match row {
                    Some(row) => self.row(cx, row),
                    None => Space::new().width(Length::Fill).height(height).into(),
                }
            }
            Item::Head(f) => {
                let Some(fold) = self.listing.folds.get(f) else {
                    return Space::new().height(height).into();
                };
                let spot = Spot::Fold(fold.source.clone());
                let piece =
                    ui::fold_head(look, &fold.title, fold.mails.len() as u64, &fold.subject)
                        .open(self.open_folds.contains(&fold.source))
                        .cursor(self.cursor.as_ref() == Some(&spot))
                        .on_press(Message::Press(spot));
                return container(piece)
                    .padding(Padding::default().left(8.0).right(8.0))
                    .into();
            }
            Item::Mail(f, m) => {
                let mail = self.listing.folds.get(f).and_then(|fold| fold.mails.get(m));
                let row = mail.and_then(|mail| self.rows.get(&mail.message));
                let piece = match (mail, row) {
                    (Some(mail), Some(row)) => {
                        let spot = Spot::Mail(mail.message);
                        let time = when::short(cx.lang, self.clock.local(row.date), self.today);
                        ui::fold_mail(look, &row.who, &row.subject, time)
                            .unread(row.unread)
                            .open(self.opened.is_some_and(|o| o.message == mail.message))
                            .cursor(self.cursor.as_ref() == Some(&spot))
                            .on_press(Message::Press(spot))
                    }
                    // Not read yet: the card's frame, empty.
                    _ => ui::fold_mail(look, "", "", ""),
                };
                return container(piece)
                    .padding(Padding::default().left(8.0).right(8.0))
                    .into();
            }
            Item::End(_) => {
                return container(ui::fold_end(look))
                    .padding(Padding::default().left(8.0).right(8.0))
                    .into();
            }
        };
        // The entry said its height: the row keeps to it, whatever its data
        // says until the entries are read again.
        container(content)
            .padding(Padding::default().left(3.0).right(6.0))
            .height(height)
            .clip(true)
            .into()
    }

    fn row<'a>(&'a self, cx: Context<'a>, row: &'a RowRead) -> Element<'a, Message> {
        let time = when::short(cx.lang, self.clock.local(row.date), self.today);
        let spot = Spot::Conversation(row.conversation);
        let r = conversation_row(
            cx.look,
            cx.lang,
            row,
            time,
            Shown {
                sent: self.place == Place::Sent,
                gmail: cx.gmail,
                reasons: self.place == Place::SetApart,
            },
        )
        .open(
            self.opened
                .is_some_and(|o| o.conversation == row.conversation),
        )
        .cursor(self.cursor.as_ref() == Some(&spot))
        .check(
            self.is_checked(row.conversation),
            !self.checked.is_empty(),
            Message::Check {
                conversation: row.conversation,
                range: false,
            },
        );
        let r = with_actions(r, row, |act| Message::Act(act, Some(row.conversation)));
        r.on_press(Message::Press(spot)).into()
    }
}

/// A row's actions on hover (section 6): "Lire et ranger", or "Remettre
/// dans la boîte" out of the inbox; "Lu", or "Non lu" once read. Plus
/// tard joins them with its picker.
pub(crate) fn with_actions<Message>(
    r: ui::row::Row<Message>,
    row: &RowRead,
    act: impl Fn(Act) -> Message,
) -> ui::row::Row<Message> {
    let r = if row.inbox {
        r.action(Icon::Archive, act(Act::Archive))
    } else {
        r.action(Icon::Inbox, act(Act::ToInbox))
    };
    if row.unread {
        r.action(Icon::Check, act(Act::Read))
    } else {
        r.action(Icon::Unread, act(Act::Unread))
    }
}

/// The bar over a list while conversations are checked (section 6): how
/// many, "Lire et ranger" (or "Remettre dans la boîte" when none of them
/// is in the inbox), "Lu", "Décocher". Plus tard and the Trash join them
/// with their picker and their sheet.
pub(crate) fn batch_bar<'a, Message: Clone + 'a>(
    look: Look,
    lang: Lang,
    n: u64,
    out_of_inbox: bool,
    act: impl Fn(Act) -> Message,
    uncheck: Message,
) -> Element<'a, Message> {
    let first = if out_of_inbox {
        ui::button(look, triage::TO_INBOX.get(lang))
            .small()
            .primary()
            .icon(Icon::Inbox)
            .on_press(act(Act::ToInbox))
    } else {
        ui::button(look, triage::READ_AND_ARCHIVE.get(lang))
            .small()
            .primary()
            .icon(Icon::Archive)
            .key("e")
            .on_press(act(Act::Archive))
    };
    ui::batch(look, triage::checked(lang, grouped(lang, n)))
        .action(first)
        .action(
            ui::button(look, triage::READ.get(lang))
                .small()
                .key("⇧i")
                .on_press(act(Act::Read)),
        )
        .action(
            ui::button(look, triage::UNCHECK.get(lang))
                .small()
                .ghost()
                .on_press(uncheck),
        )
        .into()
}

/// How a list shows its rows.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Shown {
    /// Sent's: "À : <nom>", the recipient's face.
    pub sent: bool,
    /// A Gmail account's: "plus sur Gmail", else "plus sur le serveur".
    pub gmail: bool,
    /// "Pas pour les agents"'s: why, after its chip.
    pub reasons: bool,
}

/// What a list's row shows of `row`, at `time`: the kit's row, for the
/// list to say whether it is open, where the keys are and what a press
/// does (the lists' and the search's).
pub(crate) fn conversation_row<Message>(
    look: Look,
    lang: Lang,
    row: &RowRead,
    time: String,
    shown: Shown,
) -> ui::row::Row<Message> {
    let (who, face) = match (&row.to, shown.sent) {
        (Some(to), true) => (words::to(lang, to), to.as_str()),
        _ => (row.who.clone(), row.who.as_str()),
    };
    let mut r = ui::conversation_row(look, who, time)
        .avatar(face)
        .automated(row.automated && !shown.sent)
        .count(row.messages)
        .subject(row.subject.as_str())
        .snippet(row.snippet.clone())
        .unread(row.unread)
        .important(row.important)
        .suspect(row.suspect.then(|| words::SUSPECT.get(lang).to_owned()));
    if row.headers_only {
        r = r.not_copied(words::NOT_COPIED.get(lang));
    }
    if !row.apart.is_empty() {
        r = r.chip(chip::Kind::Apart, words::APART.get(lang));
        if shown.reasons {
            let why: Vec<&str> = row.apart.iter().map(|r| reason(lang, *r)).collect();
            r = r.tagline(Some(why.join(" · ")));
        }
    }
    if row.gone {
        let words = if shown.gmail {
            words::GONE_GMAIL
        } else {
            words::GONE_SERVER
        };
        r = r.chip(chip::Kind::Gone, words.get(lang));
    }
    if row.pending == Some(Pending::Refused) {
        r = r.chip(chip::Kind::Refused, refused_words(lang, shown.gmail));
    }
    r.waiting(row.pending == Some(Pending::Waiting))
}

/// A refused gesture's chip: "pas fait sur Gmail".
pub(crate) fn refused_words(lang: Lang, gmail: bool) -> &'static str {
    if gmail {
        triage::REFUSED_GMAIL.get(lang)
    } else {
        triage::REFUSED_SERVER.get(lang)
    }
}
