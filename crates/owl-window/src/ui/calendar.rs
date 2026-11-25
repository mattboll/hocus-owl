//! `Calendar`: a month to choose a day in (the mockup's `.cal`): the
//! month and its arrows, the days' initials, a grid of days from Monday,
//! those out of reach greyed, today ringed, the day chosen filled.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Border, Element, Length, Padding};
use owl_words::when::{Day, days_in_month};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::{Hint, hint, hinted};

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
    previous: (Hint, Option<Message>),
    next: (Hint, Option<Message>),
    today: Option<Day>,
    chosen: Option<Day>,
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
        previous: (hint(String::new()), None),
        next: (hint(String::new()), None),
        today: None,
        chosen: None,
    }
}

impl<'a, Message> Calendar<'a, Message> {
    /// The arrows, each with its words said over it ("Mois précédent");
    /// none gives a dimmed one.
    pub fn arrows(
        mut self,
        previous: (Hint, Option<Message>),
        next: (Hint, Option<Message>),
    ) -> Self {
        self.previous = previous;
        self.next = next;
        self
    }

    /// Today, ringed (`.tod`) unless chosen.
    pub fn today(mut self, day: Day) -> Self {
        self.today = Some(day);
        self
    }

    /// The day chosen, filled with the account's colour (`.pick`).
    pub fn chosen(mut self, day: Day) -> Self {
        self.chosen = Some(day);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Calendar<'a, Message>> for Element<'a, Message> {
    fn from(c: Calendar<'a, Message>) -> Self {
        let look = c.look;
        let t = look.t;
        let arrow = |glyph: Icon,
                     (said, message): (Hint, Option<Message>)|
         -> Element<'a, Message> {
            // An opaque ink: tiny-skia draws an icon's colour without its
            // alpha.
            let ink = if message.is_some() { t.text2 } else { t.faint };
            let arrow = button(container(icon(glyph, 14.0, ink)).center(28))
                .padding(0)
                .on_press_maybe(message)
                .style(move |_, status| button::Style {
                    background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                        .then_some(t.sel.into()),
                    border: Border::default().rounded(7.0),
                    ..button::Style::default()
                });
            hinted(look, arrow, said)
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
            let chosen = c.chosen == Some(day);
            let today = c.today == Some(day) && !chosen;
            let (ink, font) = if !open {
                (t.faint, fonts::MANROPE)
            } else if chosen {
                (t.on_acc, fonts::MANROPE_EXTRABOLD)
            } else if today {
                (t.text, fonts::MANROPE_EXTRABOLD)
            } else {
                (t.text, fonts::MANROPE)
            };
            let pressed = open.then(|| (c.on_day)(day));
            let acc = look.accent.acc;
            cells.push(
                cell(
                    button(
                        text(d.to_string())
                            .size(12.0)
                            .font(font)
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
                    .style(move |_, status| {
                        let hovered =
                            matches!(status, button::Status::Hovered | button::Status::Pressed);
                        let background = if chosen {
                            Some(acc.into())
                        } else {
                            hovered.then_some(t.sel.into())
                        };
                        // `.tod{box-shadow:inset 0 0 0 1.5px var(--acc)}`.
                        let border = Border::default().rounded(7.0);
                        let border = if today {
                            border.color(acc).width(1.5)
                        } else {
                            border
                        };
                        button::Style {
                            background,
                            border,
                            ..button::Style::default()
                        }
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
        column![head, grid].into()
    }
}
