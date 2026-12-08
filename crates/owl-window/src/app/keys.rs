//! The window's keys (window-reading.md, section 12): the list's and the
//! reader's, triage's (triage.md, section 6), writing's (writing.md,
//! section 8), `/` for the search's field, Alt+1…9 for the accounts.

use super::{Message, Write};
use crate::{composer, list, reader, search, sheets, triage};

/// The platform's command key (Ctrl on Linux, ⌘ on macOS), with no other
/// modifier but Shift.
fn command_alone(modifiers: iced::keyboard::Modifiers) -> bool {
    modifiers.command() && !modifiers.alt() && !(modifiers.control() && modifiers.logo())
}

/// The list's and the reader's keys (section 12), without a modifier but
/// Ctrl+C and Shift+Tab, when no field has them.
pub(super) fn key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    let reader = |key| Some(Message::Reader(reader::Msg::Key(key)));
    if command_alone(modifiers) {
        return match key.as_ref() {
            Key::Character("c") => reader(reader::Key::Copy),
            _ => None,
        };
    }
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::Tab) if modifiers.shift() => return reader(reader::Key::Previous),
        Key::Named(Named::Tab) => return reader(reader::Key::Next),
        Key::Character("t") => return reader(reader::Key::Plain),
        Key::Named(Named::Space | Named::PageDown) => return reader(reader::Key::Scroll(PAGE)),
        Key::Named(Named::PageUp) => return reader(reader::Key::Scroll(-PAGE)),
        Key::Named(Named::ArrowDown) => return reader(reader::Key::Scroll(LINE)),
        Key::Named(Named::ArrowUp) => return reader(reader::Key::Scroll(-LINE)),
        _ => {}
    }
    if let Key::Character("?") = key.as_ref() {
        return Some(Message::Sheet(sheets::Msg::OpenKeys));
    }
    // The Plus tard picker's choices, by rank.
    if let Key::Character(c) = key.as_ref()
        && let Some(rank) = crate::later::KEYS.iter().position(|k| *k == c)
    {
        return Some(Message::Triage(triage::Msg::Later(crate::later::Msg::Key(
            rank,
        ))));
    }
    // Writing (writing.md, section 8); `a` is `* a` after a star, else À
    // tous: triage tells them apart.
    let write = |write| Some(Message::Write(write));
    match key.as_ref() {
        Key::Character("c") => return write(Write::New),
        Key::Character("r") => return write(Write::Reply),
        Key::Character("f") => return write(Write::Forward),
        _ => {}
    }
    let triage = |key| Some(Message::Triage(triage::Msg::Key(key)));
    match key.as_ref() {
        Key::Character("e") => return triage(triage::Key::Archive),
        Key::Character("I") => return triage(triage::Key::Read),
        Key::Character("U") => return triage(triage::Key::Unread),
        Key::Character("z") => return triage(triage::Key::Undo),
        Key::Character("b") => return triage(triage::Key::Later),
        Key::Character("#") => return triage(triage::Key::Trash),
        Key::Character("!") => return triage(triage::Key::Spam),
        Key::Character("*") => return triage(triage::Key::Star),
        Key::Character("a") => return triage(triage::Key::All),
        Key::Character("n") => return triage(triage::Key::None),
        _ => {}
    }
    let key = match key.as_ref() {
        Key::Character("j") => list::Key::Next,
        Key::Character("k") => list::Key::Previous,
        Key::Character("o") | Key::Named(Named::Enter) => list::Key::Open,
        Key::Named(Named::ArrowRight) => list::Key::Expand,
        Key::Named(Named::ArrowLeft) => list::Key::Collapse,
        Key::Character("u") | Key::Named(Named::Escape) => list::Key::Back,
        Key::Character("x") => list::Key::Check,
        _ => return None,
    };
    Some(Message::List(list::Message::Key(key)))
}

/// The same, a composer open: Tab, Shift+Tab, Enter and Space go to it
/// first (daily-use.md, section 10), what they do without it carried
/// along for when its focus is elsewhere.
pub(super) fn key_with_composer(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let otherwise = key(event.clone()).map(Box::new);
    let Event::KeyPressed { key, modifiers, .. } = &event else {
        return otherwise.map(|m| *m);
    };
    // Ctrl+Z out of the text: after ✕, the signature comes back
    // (richer-writing.md section 2.6); the text's own undo otherwise.
    if modifiers.command()
        && !modifiers.shift()
        && !modifiers.alt()
        && matches!(key.as_ref(), Key::Character(c) if c.eq_ignore_ascii_case("z"))
    {
        return Some(Message::Composer(composer::Msg::Undo));
    }
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return otherwise.map(|m| *m);
    }
    let taken = match key.as_ref() {
        Key::Named(Named::Tab) => composer::Key::Tab {
            back: modifiers.shift(),
        },
        Key::Named(Named::Enter | Named::Space) => composer::Key::Press,
        Key::Named(Named::ArrowDown) => composer::Key::Step { down: true },
        Key::Named(Named::ArrowUp) => composer::Key::Step { down: false },
        Key::Named(Named::ArrowLeft) => composer::Key::Across { right: false },
        Key::Named(Named::ArrowRight) => composer::Key::Across { right: true },
        _ => return otherwise.map(|m| *m),
    };
    Some(Message::ComposerKey(taken, otherwise))
}

/// Space and Page Down scroll the reader this far; an arrow, a line.
const PAGE: f32 = 560.0;
const LINE: f32 = 48.0;

/// Escape in the search's field, which takes it: back to the inbox.
pub(super) fn escape_from_field(
    event: iced::Event,
    status: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    match (event, status) {
        (
            iced::Event::Keyboard(Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }),
            iced::event::Status::Captured,
        ) => Some(Message::Search(search::Msg::Clear)),
        _ => None,
    }
}

/// The Plus tard chooser's keys (triage.md, section 8), its field focused
/// or not: the arrows and Page↑ Page↓ move the day, `↵` acts; Escape,
/// which the field takes, closes it (left alone, it is the list's Escape,
/// which closes it too).
pub(super) fn chooser_key(
    event: iced::Event,
    status: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    use crate::later::{Move, Msg};
    use iced::keyboard::{Event, Key, key::Named};
    let iced::Event::Keyboard(Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    let Key::Named(named) = key else {
        return None;
    };
    let msg = match named {
        Named::ArrowLeft => Msg::Move(Move::Days(-1)),
        Named::ArrowRight => Msg::Move(Move::Days(1)),
        Named::ArrowUp => Msg::Move(Move::Days(-7)),
        Named::ArrowDown => Msg::Move(Move::Days(7)),
        Named::PageUp => Msg::Move(Move::Months(-1)),
        Named::PageDown => Msg::Move(Move::Months(1)),
        Named::Enter => Msg::Go,
        Named::Escape if status == iced::event::Status::Captured => Msg::Close,
        _ => return None,
    };
    Some(Message::Triage(triage::Msg::Later(msg)))
}

/// `/`, when no field has it: the search's field.
pub(super) fn slash_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key};
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    matches!(key.as_ref(), Key::Character("/")).then_some(Message::Search(search::Msg::Focus))
}

/// Alt+1…9: the accounts, in the sidebar's order (section 12).
pub(super) fn account_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key};
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if !modifiers.alt() || modifiers.control() || modifiers.logo() {
        return None;
    }
    let Key::Character(c) = key.as_ref() else {
        return None;
    };
    let n = c.parse::<usize>().ok().filter(|n| (1..=9).contains(n))?;
    Some(Message::Nth(n - 1))
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{Event, Key, Location, Modifiers, key};

    use super::*;

    fn pressed(c: &str, modifiers: Modifiers) -> Event {
        Event::KeyPressed {
            key: Key::Character(c.into()),
            modified_key: Key::Character(c.into()),
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn slash_finds_the_field_and_escape_leaves_the_search() {
        assert!(matches!(
            slash_key(pressed("/", Modifiers::SHIFT)),
            Some(Message::Search(search::Msg::Focus))
        ));
        assert!(slash_key(pressed("/", Modifiers::CTRL)).is_none());
        let escape = |status| {
            escape_from_field(
                iced::Event::Keyboard(Event::KeyPressed {
                    key: Key::Named(key::Named::Escape),
                    modified_key: Key::Named(key::Named::Escape),
                    physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
                    location: Location::Standard,
                    modifiers: Modifiers::empty(),
                    text: None,
                    repeat: false,
                }),
                status,
                iced::window::Id::unique(),
            )
        };
        // From the field, which takes it; else the results' key does.
        assert!(matches!(
            escape(iced::event::Status::Captured),
            Some(Message::Search(search::Msg::Clear))
        ));
        assert!(escape(iced::event::Status::Ignored).is_none());
    }

    #[test]
    fn the_chooser_s_keys_move_the_day_and_act() {
        use crate::later::{Move, Msg};
        use iced::event::Status;
        let named = |named, status| {
            chooser_key(
                iced::Event::Keyboard(Event::KeyPressed {
                    key: Key::Named(named),
                    modified_key: Key::Named(named),
                    physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
                    location: Location::Standard,
                    modifiers: Modifiers::empty(),
                    text: None,
                    repeat: false,
                }),
                status,
                iced::window::Id::unique(),
            )
            .and_then(|m| match m {
                Message::Triage(triage::Msg::Later(msg)) => Some(msg),
                _ => None,
            })
        };
        // The field takes the arrows and `↵`, or not: the same either way.
        for status in [Status::Captured, Status::Ignored] {
            for (k, msg) in [
                (key::Named::ArrowLeft, Msg::Move(Move::Days(-1))),
                (key::Named::ArrowRight, Msg::Move(Move::Days(1))),
                (key::Named::ArrowUp, Msg::Move(Move::Days(-7))),
                (key::Named::ArrowDown, Msg::Move(Move::Days(7))),
                (key::Named::PageUp, Msg::Move(Move::Months(-1))),
                (key::Named::PageDown, Msg::Move(Move::Months(1))),
                (key::Named::Enter, Msg::Go),
            ] {
                assert_eq!(named(k, status), Some(msg), "{k:?}");
            }
        }
        // Escape from the field; out of it, the list's Escape closes.
        assert_eq!(
            named(key::Named::Escape, Status::Captured),
            Some(Msg::Close)
        );
        assert_eq!(named(key::Named::Escape, Status::Ignored), None);
        assert_eq!(named(key::Named::Tab, Status::Ignored), None);
        // Digits are the field's.
        assert!(
            chooser_key(
                iced::Event::Keyboard(pressed("1", Modifiers::empty())),
                Status::Captured,
                iced::window::Id::unique(),
            )
            .is_none()
        );
    }

    #[test]
    fn a_question_mark_opens_the_keyboard_sheet() {
        assert!(matches!(
            key(pressed("?", Modifiers::SHIFT)),
            Some(Message::Sheet(sheets::Msg::OpenKeys))
        ));
        assert!(key(pressed("?", Modifiers::CTRL)).is_none());
    }

    #[test]
    fn c_r_f_write_and_a_is_left_to_triage() {
        for (c, write) in [
            ("c", Write::New),
            ("r", Write::Reply),
            ("f", Write::Forward),
        ] {
            assert!(
                matches!(key(pressed(c, Modifiers::empty())), Some(Message::Write(w)) if w == write),
                "{c}"
            );
        }
        // `a` is `* a` after a star, else À tous: triage tells them apart.
        assert!(matches!(
            key(pressed("a", Modifiers::empty())),
            Some(Message::Triage(triage::Msg::Key(triage::Key::All)))
        ));
    }

    #[test]
    fn a_composer_open_takes_tab_enter_and_space_first() {
        let named = |named, modifiers| Event::KeyPressed {
            key: Key::Named(named),
            modified_key: Key::Named(named),
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        };
        // Tab, and what it does without the composer: the reader's links.
        assert!(matches!(
            key_with_composer(named(key::Named::Tab, Modifiers::SHIFT)),
            Some(Message::ComposerKey(composer::Key::Tab { back: true }, Some(otherwise)))
                if matches!(*otherwise, Message::Reader(reader::Msg::Key(reader::Key::Previous)))
        ));
        assert!(matches!(
            key_with_composer(named(key::Named::Enter, Modifiers::empty())),
            Some(Message::ComposerKey(composer::Key::Press, Some(_)))
        ));
        // The rest as without it.
        assert!(matches!(
            key_with_composer(pressed("c", Modifiers::empty())),
            Some(Message::Write(Write::New))
        ));
        assert!(key_with_composer(named(key::Named::Tab, Modifiers::CTRL)).is_none());
    }

    #[test]
    fn alt_and_a_digit_choose_an_account() {
        assert!(matches!(
            account_key(pressed("3", Modifiers::ALT)),
            Some(Message::Nth(2))
        ));
        assert!(account_key(pressed("0", Modifiers::ALT)).is_none());
        assert!(account_key(pressed("3", Modifiers::empty())).is_none());
        assert!(account_key(pressed("3", Modifiers::ALT | Modifiers::CTRL)).is_none());
    }
}
