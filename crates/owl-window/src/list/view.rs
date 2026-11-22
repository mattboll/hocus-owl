//! The list as the window draws it (the mockup's `.list`): its title and
//! the account's name, then the virtual list of rows, folds and day
//! headers, the group on screen kept at the top as the list scrolls.

use iced::widget::{Space, column, container, row, sensor, stack};
use iced::{Alignment, Element, Length, Padding};
use owl_store::{ApartReason, EntryKind, RowRead};
use owl_words::when::Day;
use owl_words::{Lang, apart, date, list as words, when};

use super::{Days, Item, List, Message, Place, Spot, scrollable_id};
use crate::fonts;
use crate::theme::Look;
use crate::ui::{self, chip, day_header};

/// The list's width (section 4).
pub const WIDTH: f32 = 400.0;
/// Its title's height.
const HEAD: f32 = 41.0;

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
        let (win, div) = (t.win, t.div);
        row![
            container(column![head, list])
                .width(if cx.fill {
                    Length::Fill
                } else {
                    Length::Fixed(WIDTH)
                })
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(win.into()),
                    ..container::Style::default()
                }),
            container(Space::new().width(1).height(Length::Fill)).style(move |_| {
                container::Style {
                    background: Some(div.into()),
                    ..container::Style::default()
                }
            }),
        ]
        .into()
    }

    /// The group of the first item on screen, over the list's top; pushed
    /// up by the next header as it comes.
    fn sticky<'a>(&'a self, cx: Context<'a>) -> Option<Element<'a, Message>> {
        if self.offset <= 0.0 {
            return None;
        }
        let first = self.heights.at(self.offset);
        let at = self.days.partition_point(|d| *d <= first).checked_sub(1)?;
        let Item::Day(days) = self.items[self.days[at]] else {
            return None;
        };
        let room = match self.days.get(at + 1) {
            Some(next) => (self.heights.top(*next) - self.offset).min(day_header::HEIGHT),
            None => day_header::HEIGHT,
        };
        if room <= 0.0 {
            return None;
        }
        let (title, aside) = days.words(cx.lang, self.today);
        Some(
            container(ui::day_header(cx.look, title, aside))
                .padding(Padding::default().left(6.0).right(12.0))
                .height(room)
                .align_y(Alignment::End)
                .clip(true)
                .into(),
        )
    }

    fn item<'a>(&'a self, cx: Context<'a>, i: usize) -> Element<'a, Message> {
        let look = cx.look;
        let height = self.heights.height(i);
        let content: Element<'a, Message> = match self.items[i] {
            Item::Day(days) => {
                let (title, aside) = days.words(cx.lang, self.today);
                return container(ui::day_header(look, title, aside))
                    .padding(Padding::default().left(6.0).right(6.0))
                    .into();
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
        conversation_row(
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
        .on_press(Message::Press(spot))
        .into()
    }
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
    r
}
