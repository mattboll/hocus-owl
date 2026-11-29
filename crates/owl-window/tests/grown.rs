//! An editor grown inside a scrollable, its text drawn for the lines on
//! screen only (`ui::grown`, #188): the same pixels as iced's own editor,
//! on tiny-skia, at the top, scrolled to a fractional offset, in the
//! middle of a wrapped paragraph, and at the end.

use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::operation::scrollable::scroll_to;
use iced::mouse::Cursor;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{Id, Space, scrollable, text_editor};
use iced::{Color, Element, Length, Padding, Pixels, Size, Theme};
use iced_runtime::user_interface::{Cache, UserInterface};
use owl_window::fonts;
use owl_window::ui::grown;

const WINDOW: Size = Size::new(600.0, 400.0);

/// 400 lines: short ones, empty ones, and paragraphs that wrap over several
/// rows, so that a cut can fall inside one.
fn draft() -> String {
    (0..400)
        .map(|i| match i % 7 {
            0 => String::new(),
            3 => "Une phrase longue qui revient, ".repeat(1 + i % 5),
            _ => format!("Ligne {i}, quelques mots."),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The editor as the composer sets it, on either renderer.
macro_rules! editor {
    ($content:expr) => {
        text_editor($content)
            .on_action(|_| ())
            .font(fonts::LITERATA)
            .size(16)
            .line_height(LineHeight::Relative(1.65))
            .wrapping(Wrapping::Word)
            .padding(Padding::from([12, 16]))
            .height(Length::Shrink)
    };
}

fn pixels(view: Element<'_, ()>, offset: f32, renderer: &mut iced::Renderer) -> Vec<u8> {
    let mut ui = UserInterface::build(view, WINDOW, Cache::default(), renderer);
    ui.operate(
        renderer,
        &mut scroll_to::<()>(
            Id::new("grown"),
            AbsoluteOffset {
                x: None,
                y: Some(offset),
            },
        ),
    );
    let style = Style {
        text_color: Color::WHITE,
    };
    ui.draw(renderer, &Theme::Dark, &style, Cursor::Unavailable);
    renderer.screenshot(
        Size::new(WINDOW.width as u32, WINDOW.height as u32),
        1.0,
        Color::BLACK,
    )
}

#[tokio::test]
async fn the_text_drawn_where_iced_draws_it() {
    let settings = iced::Settings {
        fonts: fonts::all(),
        default_font: fonts::MANROPE,
        ..iced::Settings::default()
    };
    drop(iced_test::Simulator::<()>::with_settings(
        settings,
        Space::new(),
    ));
    let mut renderer = iced::Renderer::new(fonts::MANROPE, Pixels(14.0), Some("tiny-skia"))
        .await
        .expect("a headless renderer");
    let text = draft();
    let ours = grown::Content::with_text(&text);
    let iceds = text_editor::Content::with_text(&text);
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for offset in [0.0, 1234.5, 4321.25, f32::MAX] {
        let theirs = pixels(
            scrollable(editor!(&iceds)).id("grown").into(),
            offset,
            &mut renderer,
        );
        let mine = pixels(
            scrollable(grown::grown(editor!(&ours))).id("grown").into(),
            offset,
            &mut renderer,
        );
        assert!(theirs.iter().any(|&b| b > 0x40), "text drawn at {offset}");
        assert!(mine == theirs, "the same pixels at {offset}");
        assert!(!seen.contains(&mine), "scrolled to {offset}");
        seen.push(mine);
    }
}
