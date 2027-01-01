//! `SpellMenu`: the suggestions for a misspelt word (the mockup's
//! `.sp15m`, S60): up to five, in the text's face, the first with its key
//! "Entrée"; under a rule, "Ajouter au dictionnaire". The row the arrows
//! stand on is on the hover's ground. The card is the kit's
//! ([`super::popover::card`]); [`super::anchored`] hangs it under the word.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Background, Border, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::button::key;
use crate::ui::icon::{Icon, icon};

/// Its width (`.pop.sp15m{width:240px}`).
pub const WIDTH: f32 = 240.0;

/// The menu: `suggestions`, then `add`; `at` the row the arrows stand on;
/// a row pressed gives `on_pick` of its index (the last, `add`).
pub fn spell_menu<'a, Message: Clone + 'a>(
    look: Look,
    suggestions: &[String],
    enter: &'a str,
    add: &'a str,
    at: usize,
    on_pick: impl Fn(usize) -> Message,
) -> Element<'a, Message> {
    let t = look.t;
    let opt = |content: Element<'a, Message>, n: usize| -> Element<'a, Message> {
        let here = n == at;
        button(content)
            .width(Length::Fill)
            .padding([6, 8])
            .on_press(on_pick(n))
            .style(move |_, status| button::Style {
                background: (here
                    || matches!(status, button::Status::Hovered | button::Status::Pressed))
                .then_some(Background::Color(t.sel)),
                border: Border::default().rounded(9.0),
                ..button::Style::default()
            })
            .into()
    };
    let mut rows = column![].spacing(1);
    for (n, s) in suggestions.iter().enumerate() {
        let mut line = row![
            text(s.clone())
                .size(15.5)
                .font(fonts::LITERATA)
                .color(t.text)
                .width(Length::Fill)
        ]
        .align_y(Alignment::Center);
        if n == 0 {
            line = line.push(key(look, enter, false));
        }
        rows = rows.push(opt(line.into(), n));
    }
    if !suggestions.is_empty() {
        let div = t.div;
        let rule = container(Space::new().width(Length::Fill).height(1)).style(move |_| {
            container::Style {
                background: Some(Background::Color(div)),
                ..container::Style::default()
            }
        });
        rows = rows.push(container(rule).padding([4, 6]));
    }
    let adding = row![
        icon(Icon::Plus, 14.0, t.text2),
        text(add)
            .size(13.5)
            .font(fonts::MANROPE_BOLD)
            .color(t.text2),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    rows = rows.push(opt(adding.into(), suggestions.len()));
    container(super::popover::card(look, rows.into()))
        .width(WIDTH)
        .into()
}
