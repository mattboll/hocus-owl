//! What the sheets share, drawn and for screen readers: the colours, the
//! presences, a button, a field, a note.

use iced::widget::{row, text};
use iced::{Alignment, Element};
use owl_config::{Colour, Presence};
use owl_words::{Lang, Text, account as account_words};

use super::COLOURS;
use crate::a11y::{Acts, Node, Role, join};
use crate::app::Message;
use crate::fonts;
use crate::theme::{Look, parse};
use crate::ui;

/// "Couleur": the six colours as swatches, `chosen` ringed.
pub(super) fn colours<'a>(
    look: Look,
    lang: Lang,
    chosen: &Colour,
    on: impl Fn(Colour) -> Message,
) -> Element<'a, Message> {
    let name = account_words::COLOUR.get(lang);
    let swatches = COLOURS.iter().enumerate().filter_map(|(n, hex)| {
        let colour = Colour::try_from((*hex).to_owned()).ok()?;
        // As screen readers have it: "Couleur, 3".
        let said = join(&[name, &(n + 1).to_string()]);
        Some((parse(hex)?, said, on(colour)))
    });
    row![
        text(account_words::COLOUR.get(lang))
            .size(12.5)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(look.t.dim)
            .width(110),
        ui::swatches(look, swatches, parse(chosen.as_str())),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// The three presences, each its words.
const PRESENCES: [(Presence, Text, Text); 3] = [
    (
        Presence::Notify,
        account_words::NOTIFY,
        account_words::NOTIFY_LINE,
    ),
    (
        Presence::Window,
        account_words::WINDOW,
        account_words::WINDOW_LINE,
    ),
    (
        Presence::OnDemand,
        account_words::ON_DEMAND,
        account_words::ON_DEMAND_LINE,
    ),
];

/// "Ce compte": the three presences, `chosen` checked.
pub(super) fn presences<'a>(
    look: Look,
    lang: Lang,
    chosen: Presence,
    on: impl Fn(Presence) -> Message,
) -> Element<'a, Message> {
    let cards = PRESENCES.into_iter().map(|(presence, title, line)| {
        ui::choice(look, title.get(lang), chosen == presence)
            .line(line.get(lang))
            .on_press(on(presence))
            .into()
    });
    ui::choices(look, account_words::PRESENCE.get(lang), cards)
}

/// "Couleur" for screen readers: the six swatches, `chosen` checked.
pub(super) fn colours_described(
    lang: Lang,
    key: &str,
    chosen: &Colour,
    on: impl Fn(Colour) -> Message,
    acts: &mut Acts<Message>,
) -> Node {
    let name = account_words::COLOUR.get(lang);
    let mut group = Node::new(format!("{key}:colour"), Role::RadioGroup, name);
    for (n, hex) in COLOURS.iter().enumerate() {
        let Ok(colour) = Colour::try_from((*hex).to_owned()) else {
            continue;
        };
        let swatch = Node::new(
            format!("{key}:colour:{n}"),
            Role::RadioButton,
            join(&[name, &(n + 1).to_string()]),
        )
        .checked(chosen.as_str().eq_ignore_ascii_case(hex))
        .set(n + 1, COLOURS.len());
        group = group.child(acts.click(swatch, on(colour)));
    }
    group
}

/// "Ce compte" for screen readers: the three presences, `chosen` checked.
pub(super) fn presences_described(
    lang: Lang,
    key: &str,
    chosen: Presence,
    on: impl Fn(Presence) -> Message,
    acts: &mut Acts<Message>,
) -> Node {
    let mut group = Node::new(
        format!("{key}:presence"),
        Role::RadioGroup,
        account_words::PRESENCE.get(lang),
    );
    for (n, (presence, title, line)) in PRESENCES.into_iter().enumerate() {
        let card = Node::new(
            format!("{key}:presence:{n}"),
            Role::RadioButton,
            title.get(lang),
        )
        .describe(line.get(lang))
        .checked(chosen == presence)
        .set(n + 1, PRESENCES.len());
        group = group.child(acts.click(card, on(presence)));
    }
    group
}

/// A sheet's button for screen readers: pressed as by the pointer, or
/// shown disabled when it cannot be yet.
pub(super) fn button_described(
    acts: &mut Acts<Message>,
    key: impl Into<String>,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Node {
    let node = Node::new(key, Role::Button, label);
    match on_press {
        Some(message) => acts.click(node, message),
        None => node.disabled(true),
    }
}

/// A field for screen readers: its label and what it holds; a password's
/// never.
pub(super) fn field_described(
    key: impl Into<String>,
    label: &str,
    value: &str,
    password: bool,
) -> Node {
    if password {
        Node::new(key, Role::PasswordField, label)
    } else {
        Node::new(key, Role::TextField, label).value(value)
    }
}

/// What a sheet says as it changes (a refusal, a wait, what was found):
/// read out politely.
pub(super) fn note_described(key: impl Into<String>, words: impl Into<String>) -> Node {
    Node::new(key, Role::Status, words).polite()
}
