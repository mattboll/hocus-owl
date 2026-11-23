//! `CopyPanel`: the copy at the sidebar's foot while it runs (the
//! mockup's `.copy`; copy.md, section 6): its title and percent, its three
//! steps (done, now with its bar, to come), a note when it is held or
//! stopped, the rolling 24 hours' budget, and Pause or Reprendre.

use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Border, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::progress;

/// Where a step is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Done,
    /// Under way, this far (0 to 1).
    Now(f32),
    ToCome,
}

pub struct CopyPanel<'a, Message> {
    look: Look,
    title: String,
    percent: String,
    steps: Vec<(Step, String, String)>,
    note: Option<(String, bool)>,
    budget: String,
    action: Option<Element<'a, Message>>,
}

/// The panel, `title` ("Copie de Travail") and `percent` ("34 %").
pub fn copy_panel<'a, Message>(
    look: Look,
    title: impl Into<String>,
    percent: impl Into<String>,
) -> CopyPanel<'a, Message> {
    CopyPanel {
        look,
        title: title.into(),
        percent: percent.into(),
        steps: Vec::new(),
        note: None,
        budget: String::new(),
        action: None,
    }
}

impl<'a, Message> CopyPanel<'a, Message> {
    /// A step: its name and the line under it.
    pub fn step(mut self, step: Step, name: impl Into<String>, line: impl Into<String>) -> Self {
        self.steps.push((step, name.into(), line.into()));
        self
    }

    /// A note under the steps; `warning` when the copy is held.
    pub fn note(mut self, note: impl Into<String>, warning: bool) -> Self {
        self.note = Some((note.into(), warning));
        self
    }

    /// The 24 hours' budget, in words.
    pub fn budget(mut self, budget: impl Into<String>) -> Self {
        self.budget = budget.into();
        self
    }

    /// Pause or Reprendre (`ui::button(…).small()`).
    pub fn action(mut self, action: impl Into<Element<'a, Message>>) -> Self {
        self.action = Some(action.into());
        self
    }
}

impl<'a, Message: 'a> From<CopyPanel<'a, Message>> for Element<'a, Message> {
    fn from(p: CopyPanel<'a, Message>) -> Self {
        let look = p.look;
        let t = look.t;
        let accent = look.accent;
        let head = row![
            text(p.title)
                .size(12.5)
                .font(fonts::MANROPE_BOLD)
                .color(t.text)
                .width(Length::Fill),
            text(p.percent)
                .size(11.0)
                .font(fonts::UNBOUNDED)
                .color(accent.text),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let mut steps = column![].spacing(6);
        for (n, (step, name, line)) in p.steps.into_iter().enumerate() {
            let (rim, fill, ink) = match step {
                Step::Done => (t.back, Some(t.back), t.on_acc),
                Step::Now(_) => (accent.acc, None, accent.text),
                Step::ToCome => (t.ctlrim, None, t.faint),
            };
            let mark: Element<'a, Message> = if step == Step::Done {
                icon(Icon::Check, 10.0, ink)
            } else {
                text((n + 1).to_string())
                    .size(9.5)
                    .line_height(1.0)
                    .font(fonts::MANROPE_EXTRABOLD)
                    .color(ink)
                    .into()
            };
            let mark = container(mark).center(16).style(move |_| container::Style {
                background: fill.map(Into::into),
                border: Border::default().rounded(8.0).color(rim).width(1.5),
                ..container::Style::default()
            });
            let mut words = column![
                text(name)
                    .size(12.0)
                    .line_height(1.3)
                    .font(fonts::MANROPE)
                    .color(t.text2),
                text(line)
                    .size(11.0)
                    .line_height(1.3)
                    .font(fonts::MANROPE)
                    .color(t.faint),
            ]
            .width(Length::Fill);
            if let Step::Now(done) = step {
                words = words.push(
                    container(progress::bar(done, accent.acc, t.sel))
                        .padding(iced::Padding::default().top(4.0)),
                );
            }
            steps = steps.push(row![mark, words].spacing(6).align_y(Alignment::Start));
        }
        let mut panel = column![head, steps].spacing(8);
        if let Some((note, warning)) = p.note {
            let background = if warning { t.stuck_bg } else { t.soft };
            panel = panel.push(
                container(
                    text(note)
                        .size(12.0)
                        .line_height(1.4)
                        .font(fonts::MANROPE)
                        .color(t.text2),
                )
                .padding([6, 8])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(background.into()),
                    border: Border::default().rounded(7.0),
                    ..container::Style::default()
                }),
            );
        }
        let mut foot = row![
            text(p.budget)
                .size(12.0)
                .font(fonts::MANROPE)
                .color(t.faint)
                .width(Length::Fill),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        match p.action {
            Some(action) => foot = foot.push(action),
            None => foot = foot.push(Space::new().height(23)),
        }
        panel = panel.push(foot);
        let (card, rim) = (t.card, t.rim);
        container(panel)
            .padding(10)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(card.into()),
                border: Border::default().rounded(10.0).color(rim).width(1.0),
                ..container::Style::default()
            })
            .into()
    }
}
