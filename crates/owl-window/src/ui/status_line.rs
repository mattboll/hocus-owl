//! `StatusLine`: a link's real target, at the reader's bottom left (the
//! mockup's `.rstatus`, spike 5's line): its address, the registrable
//! domain emphasised (CONT-13), and under it what the text says when the
//! link deceives, or the redirector it goes through. It is the window's
//! own line, outside the mail (CONT-12).

use iced::widget::text::{Span, Wrapping};
use iced::widget::{column, container, rich_text, span};
use iced::{Color, Element, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;
use crate::ui::text::text;

/// The emphasised domain's colour, and the second line's (the mockup's).
const DOMAIN: Color = Color::from_rgb(
    0xF7 as f32 / 255.0,
    0xB9 as f32 / 255.0,
    0x8A as f32 / 255.0,
);
const NOTE: Color = Color::from_rgb(
    0xA9 as f32 / 255.0,
    0xB2 as f32 / 255.0,
    0xC2 as f32 / 255.0,
);

pub struct StatusLine {
    look: Look,
    target: String,
    domain: String,
    note: Option<String>,
}

/// `target`, its `domain` (its registrable one) emphasised where it is.
pub fn status_line(look: Look, target: impl Into<String>, domain: impl Into<String>) -> StatusLine {
    StatusLine {
        look,
        target: target.into(),
        domain: domain.into(),
        note: None,
    }
}

impl StatusLine {
    /// The line under it: "Le texte dit … ; le lien mène à …".
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

impl<'a, Message: 'a> From<StatusLine> for Element<'a, Message> {
    fn from(s: StatusLine) -> Self {
        let t = s.look.t;
        let ink = t.toast_text;
        let plain = |words: String| -> Span<'a, (), iced::Font> {
            span(words).color(ink).font(fonts::MANROPE_SEMIBOLD)
        };
        // The domain's last place in the address: in its host, after any
        // look-alike in its path.
        let host_end = s
            .target
            .find("://")
            .map(|i| i + 3)
            .and_then(|start| {
                s.target[start..]
                    .find(['/', '?', '#'])
                    .map(|end| start + end)
                    .or(Some(s.target.len()))
            })
            .unwrap_or(s.target.len());
        let spans: Vec<Span<'a, (), iced::Font>> = match s.target[..host_end].rfind(&s.domain) {
            Some(at) if !s.domain.is_empty() => vec![
                plain(s.target[..at].to_owned()),
                span(s.domain.clone())
                    .color(DOMAIN)
                    .font(fonts::MANROPE_EXTRABOLD),
                plain(s.target[at + s.domain.len()..].to_owned()),
            ],
            _ => vec![plain(s.target.clone())],
        };
        let mut lines = column![
            rich_text(spans)
                .size(12.0)
                .line_height(1.4)
                .wrapping(Wrapping::Glyph)
        ]
        .spacing(1);
        if let Some(note) = s.note {
            lines = lines.push(text(note).size(12.0).color(NOTE));
        }
        let background = t.toast;
        container(lines)
            .padding([6, 10])
            .style(move |_| container::Style {
                background: Some(background.into()),
                border: iced::Border::default().rounded(8.0),
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
                    offset: Vector::new(0.0, 8.0),
                    blur_radius: 24.0,
                },
                ..container::Style::default()
            })
            .into()
    }
}
