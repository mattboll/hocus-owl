//! `Calendar`: a month to choose a day in (the mockup's `.cal`): the
//! month and its arrows, the days' initials, a grid of days from Monday,
//! those out of reach dimmed, and a line under it.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Border, Element, Length, Padding};
use owl_words::when::{Day, days_in_month};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};

/// A day's cell (`.cal .cg button{height:28px}`).
pub const CELL: f32 = 28.0;

pub struct Calendar<'a, Message> {
    look: Look,
    year: i32,
    /// 1 to 12.
    month: u8,
    title: String,
    initials: [&'a str; 7],
    /// The days that may be chosen, first and last.
    from: Day,
    to: Day,
    on_day: Box<dyn Fn(Day) -> Message + 'a>,
    previous: Option<Message>,
    next: Option<Message>,
    line: Option<String>,
}

/// `month` of `year`, titled `title`, its days' `initials` from Monday;
/// a day from `from` to `to` gives `on_day`.
pub fn calendar<'a, Message>(
    look: Look,
    year: i32,
    month: u8,
    title: impl Into<String>,
    initials: [&'a str; 7],
    (from, to): (Day, Day),
    on_day: impl Fn(Day) -> Message + 'a,
) -> Calendar<'a, Message> {
    Calendar {
        look,
        year,
        month,
        title: title.into(),
        initials,
        from,
        to,
        on_day: Box::new(on_day),
        previous: None,
        next: None,
        line: None,
    }
}

impl<'a, Message> Calendar<'a, Message> {
    /// The arrows: none gives a dimmed one.
    pub fn arrows(mut self, previous: Option<Message>, next: Option<Message>) -> Self {
        self.previous = previous;
        self.next = next;
        self
    }

    /// The line under the grid.
    pub fn line(mut self, words: impl Into<String>) -> Self {
        self.line = Some(words.into());
        self
    }
}

impl<'a, Message: Clone + 'a> From<Calendar<'a, Message>> for Element<'a, Message> {
    fn from(c: Calendar<'a, Message>) -> Self {
        let look = c.look;
        let t = look.t;
        let arrow = |glyph: Icon, message: Option<Message>| -> Element<'a, Message> {
            let ink = if message.is_some() {
                t.text2
            } else {
                t.text2.scale_alpha(0.3)
            };
            button(container(icon(glyph, 14.0, ink)).center(28))
                .padding(0)
                .on_press_maybe(message)
                .style(move |_, status| button::Style {
                    background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                        .then_some(t.sel.into()),
                    border: Border::default().rounded(7.0),
                    ..button::Style::default()
                })
                .into()
        };
        let head = row![
            arrow(Icon::ChevronLeft, c.previous),
            text(c.title)
                .size(13.0)
                .font(fonts::MANROPE_BOLD)
                .color(t.text)
                .width(Length::Fill)
                .align_x(Alignment::Center),
            arrow(Icon::Chevron, c.next),
        ]
        .align_y(Alignment::Center)
        .padding(Padding::default().top(2.0).bottom(6.0).left(2.0).right(2.0));

        let cell = |content: Element<'a, Message>| container(content).width(Length::Fill);
        let mut grid = column![].spacing(2);
        grid = grid.push(
            iced::widget::Row::with_children(c.initials.iter().map(|initial| {
                cell(
                    text(*initial)
                        .size(10.5)
                        .font(fonts::MANROPE_BOLD)
                        .color(t.faint)
                        .width(Length::Fill)
                        .align_x(Alignment::Center)
                        .into(),
                )
                .padding([2, 0])
                .into()
            }))
            .spacing(2),
        );
        let Some(first) = Day::new(c.year, c.month, 1) else {
            return grid.into();
        };
        let blanks = first.weekday();
        let days = days_in_month(c.year, c.month);
        let mut cells: Vec<Element<'a, Message>> = (0..blanks)
            .map(|_| cell(Space::new().height(CELL).into()).into())
            .collect();
        for d in 1..=days {
            let Some(day) = Day::new(c.year, c.month, d) else {
                continue;
            };
            let open = day >= c.from && day <= c.to;
            let ink = if open {
                t.text
            } else {
                t.text.scale_alpha(0.3)
            };
            let pressed = open.then(|| (c.on_day)(day));
            cells.push(
                cell(
                    button(
                        text(d.to_string())
                            .size(12.0)
                            .font(fonts::MANROPE)
                            .color(ink)
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_x(Alignment::Center)
                            .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .height(CELL)
                    .padding(0)
                    .on_press_maybe(pressed)
                    .style(move |_, status| button::Style {
                        background: matches!(
                            status,
                            button::Status::Hovered | button::Status::Pressed
                        )
                        .then_some(t.sel.into()),
                        border: Border::default().rounded(7.0),
                        ..button::Style::default()
                    })
                    .into(),
                )
                .into(),
            );
        }
        while !cells.len().is_multiple_of(7) {
            cells.push(cell(Space::new().height(CELL).into()).into());
        }
        let mut weeks = Vec::new();
        let mut cells = cells.into_iter();
        loop {
            let week: Vec<Element<'a, Message>> = cells.by_ref().take(7).collect();
            if week.is_empty() {
                break;
            }
            weeks.push(iced::widget::Row::with_children(week).spacing(2).into());
        }
        grid = grid.extend(weeks);
        let mut all = column![head, grid];
        if let Some(line) = c.line {
            all = all.push(
                container(text(line).size(11.5).color(t.faint))
                    .padding(Padding::default().top(6.0).left(2.0).right(2.0)),
            );
        }
        container(all).padding([4, 6]).into()
    }
}
