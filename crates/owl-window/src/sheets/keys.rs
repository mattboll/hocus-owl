//! The keyboard sheet, on `?` (window-reading.md, section 12; the
//! mockup's "Raccourcis"): reading, searching, triage (triage.md, section
//! 6), going to a place and, from Sprint 7, writing (writing.md, section
//! 8), Gmail's keys where Gmail has them.

use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Length};
use owl_words::{Lang, a11y, keys as words, sheet};

use super::{Msg, Seen};
use crate::a11y::{Acts, Node, Role, join};
use crate::app::Message;
use crate::fonts;
use crate::shortcut;
use crate::theme::Look;
use crate::ui::{self, sheet::Sheet};

/// Ctrl and [`shortcut::SETTINGS`], as the sheet draws a key held with
/// Ctrl.
const SETTINGS: &str = "Ctrl+,";

/// A key's line: its keys, one after the other, and what they do.
struct Line {
    keys: Vec<&'static str>,
    does: &'static str,
}

/// The groups, their titles and lines.
fn groups(lang: Lang) -> [(&'static str, Vec<Line>); 5] {
    let line = |keys: &[&'static str], does: owl_words::Text| Line {
        keys: keys.to_vec(),
        does: does.get(lang),
    };
    let escape = a11y::ESCAPE.get(lang);
    let space = a11y::SPACE.get(lang);
    [
        (
            words::READ.get(lang),
            vec![
                line(&["j"], words::NEXT),
                line(&["k"], words::PREVIOUS),
                line(&["↵", "o"], words::OPEN),
                line(&["→", "←"], words::FOLD),
                line(&["u", escape], words::BACK),
                line(&["t"], words::PLAIN),
                line(&[space, "↑", "↓"], words::SCROLL),
                line(&["Tab", "⇧Tab"], words::LINKS),
                line(&["Ctrl+C"], words::COPY),
                line(&["Alt+1", "Alt+2"], words::ACCOUNTS),
                line(&[SETTINGS], words::SETTINGS),
            ],
        ),
        (
            words::SEARCH.get(lang),
            vec![
                line(&["/"], words::FIND),
                line(&["↵"], words::RUN),
                line(&[escape], words::LEAVE),
                line(&["?"], words::KEYS),
            ],
        ),
        // `g`, then the place's key, each place by its own name.
        (
            words::GO.get(lang),
            shortcut::PLACES
                .iter()
                .map(|(key, place)| Line {
                    keys: vec![shortcut::GO, key],
                    does: place.title(lang),
                })
                .collect(),
        ),
        (
            words::SORT.get(lang),
            vec![
                line(&["x"], words::CHECK),
                line(&["e"], words::ARCHIVE),
                line(&["⇧i"], words::MARK_READ),
                line(&["⇧u"], words::MARK_UNREAD),
                line(&["b"], words::LATER),
                line(&["b", "4"], words::LATER_AT),
                line(&["#"], words::TRASH),
                line(&["!"], words::SPAM),
                line(&["*", "a"], words::CHECK_ALL),
                line(&["*", "n"], words::UNCHECK_ALL),
                line(&["z"], words::UNDO),
            ],
        ),
        (
            words::WRITE.get(lang),
            vec![
                line(&["c"], words::NEW_MESSAGE),
                line(&["r"], words::REPLY),
                line(&["a"], words::REPLY_ALL),
                line(&["f"], words::FORWARD),
                line(&[shortcut::send(lang)], words::SEND),
                line(&[escape], words::CLOSE_COMPOSER),
            ],
        ),
    ]
}

/// The groups of the first column: reading, searching and going; triage
/// and writing make the second, about as tall, so that the sheet and its
/// button hold in a window 800 px high.
const LEFT: usize = 3;

pub(super) fn view<'a>(see: &Seen<'_>) -> Sheet<'a, Message> {
    let lang = see.lang;
    let look = see.current_look();
    let mut groups = groups(lang)
        .into_iter()
        .map(|(title, lines)| group(look, title, lines));
    let left: Vec<_> = groups.by_ref().take(LEFT).collect();
    let columns = [left, groups.collect()].map(|part| column(part).spacing(14).into());
    ui::sheet(look, words::TITLE.get(lang))
        .push(row(columns).spacing(24).wrap().vertical_spacing(14))
        .action(
            ui::button(look, sheet::CLOSE.get(lang))
                .primary()
                .on_press(Message::Sheet(Msg::Close)),
        )
}

/// A group (`.keys > div`): its title, then each line, the keys at the
/// right of a column of their own.
fn group<'a>(look: Look, title: &'static str, lines: Vec<Line>) -> Element<'a, Message> {
    let t = look.t;
    let mut part = column![
        text(title)
            .size(13.0)
            .font(fonts::MANROPE_EXTRABOLD)
            .color(t.text)
    ]
    .spacing(6)
    .width(270);
    for line in lines {
        let keys = row(line.keys.into_iter().map(|k| ui::key(look, k, false)))
            .spacing(4)
            .align_y(Alignment::Center);
        part = part.push(
            row![
                container(keys).width(96).align_x(Alignment::End),
                text(line.does)
                    .size(13.0)
                    .font(fonts::MANROPE)
                    .color(t.text2)
                    .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }
    part.into()
}

/// The sheet for screen readers: a modal dialog, each group a heading and
/// each line its keys and what they do.
pub(super) fn accessible(lang: Lang, acts: &mut Acts<Message>) -> Node {
    let mut dialog = Node::new("keys", Role::Dialog, words::TITLE.get(lang));
    for (g, (title, lines)) in groups(lang).into_iter().enumerate() {
        dialog = dialog.child(
            Node::new(
                format!("keys:{g}"),
                Role::Heading,
                join(&[title, &a11y::level(lang, 2)]),
            )
            .level(2),
        );
        for (n, line) in lines.into_iter().enumerate() {
            let keys: Vec<&str> = line
                .keys
                .iter()
                .map(|k| {
                    if *k == "↵" {
                        a11y::ENTER.get(lang)
                    } else {
                        k
                    }
                })
                .collect();
            dialog = dialog.child(Node::new(
                format!("keys:{g}:{n}"),
                Role::Label,
                join(&[&keys.join(" "), line.does]),
            ));
        }
    }
    let close = Node::new("keys:close", Role::Button, sheet::CLOSE.get(lang));
    dialog.child(acts.click(close, Message::Sheet(Msg::Close)))
}
