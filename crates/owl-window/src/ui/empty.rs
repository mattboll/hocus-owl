//! An empty place's words: what a list holds none of ("Aucun brouillon"),
//! or what a search found nothing for, centred under its head and wrapped
//! when long.

use iced::widget::text::IntoFragment;
use iced::widget::{container, text};
use iced::{Alignment, Element, Length};

use crate::fonts;
use crate::theme::Look;

pub fn empty<'a, M: 'a>(look: Look, words: impl IntoFragment<'a>) -> Element<'a, M> {
    container(
        text(words)
            .size(14.0)
            .font(fonts::MANROPE_BOLD)
            .color(look.t.dim)
            .align_x(Alignment::Center),
    )
    .padding([24, 16])
    .center_x(Length::Fill)
    .into()
}
