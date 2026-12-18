//! The window's keys (window-reading.md, section 12): the list's and the
//! reader's, triage's (triage.md, section 6), writing's (writing.md,
//! section 8), `g` then a place's key, `/` for the search's field,
//! Alt+1…9 for the accounts.

use std::time::Duration;

use super::{Message, Write};
use crate::list::Place;
use crate::{composer, list, reader, search, sheets, shortcut, triage};

/// How long `g` waits for its place's key (section 12). Past it the key
/// is itself again, and `#` or `!` a gesture on the mail: long enough
/// for a hand that looks for AltGr.
pub const GO_WAIT: Duration = Duration::from_secs(2);

/// What a key is to `g`'s wait (section 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Go {
    /// `g`: its place's key comes.
    Wait,
    /// A place's key: there, when `g` waits for it.
    To(Place),
    /// Any other key: `g` is forgotten.
    Other,
}

/// What the key pressed is to `g`'s wait, by the character it types:
/// `#` is behind Shift or AltGr, which the key iced names first leaves
/// out. None for a modifier alone, on the way to such a character.
fn go(event: &iced::keyboard::Event) -> Option<Go> {
    use iced::keyboard::{Event, Key, key::Named};
    let Event::KeyPressed {
        key,
        modified_key,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if matches!(
        key.as_ref(),
        Key::Named(
            Named::Shift
                | Named::AltGraph
                | Named::Control
                | Named::Alt
                | Named::Super
                | Named::Meta
                | Named::Hyper
                | Named::CapsLock
                | Named::NumLock
                | Named::ScrollLock
                | Named::Fn
                | Named::FnLock
                | Named::Symbol
                | Named::SymbolLock
        )
    ) {
        return None;
    }
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return Some(Go::Other);
    }
    Some(match modified_key.as_ref() {
        Key::Character(shortcut::GO) => Go::Wait,
        Key::Character(typed) => shortcut::PLACES
            .iter()
            .find(|(key, _)| *key == typed)
            .map_or(Go::Other, |(_, place)| Go::To(*place)),
        _ => Go::Other,
    })
}

/// Which map reads a key no field took.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Map {
    /// The list's and the reader's ([`key`]).
    Alone,
    /// The same, a composer open ([`key_with_composer`]).
    BesideComposer,
}

impl Map {
    /// The key pressed: what it is to `g`'s wait, and what it does
    /// without it.
    pub(super) fn read(self, event: iced::keyboard::Event) -> Option<Message> {
        let go = go(&event);
        let does = match self {
            Map::Alone => key(event),
            Map::BesideComposer => key_with_composer(event),
        };
        match go {
            Some(go) => Some(Message::Key(go, does.map(Box::new))),
            None => does,
        }
    }
}

/// The platform's command key (Ctrl on Linux, ⌘ on macOS), with no other
/// modifier but Shift.
fn command_alone(modifiers: iced::keyboard::Modifiers) -> bool {
    modifiers.command() && !modifiers.alt() && !(modifiers.control() && modifiers.logo())
}

/// The list's and the reader's keys (section 12), without a modifier but
/// Ctrl+C and Shift+Tab, when no field has them.
fn key(event: iced::keyboard::Event) -> Option<Message> {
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
fn key_with_composer(event: iced::keyboard::Event) -> Option<Message> {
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
///
/// The top row's keys go by their place: a French keyboard types & é "
/// there without Shift, and the key iced gives is the one typed without
/// the modifiers. Any other key (the numeric keypad's) goes by the digit
/// it types.
pub(super) fn account_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{
        Event, Key,
        key::{Code, Physical},
    };
    let Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if !modifiers.alt() || modifiers.control() || modifiers.logo() {
        return None;
    }
    let n = match physical_key {
        Physical::Code(Code::Digit1) => 1,
        Physical::Code(Code::Digit2) => 2,
        Physical::Code(Code::Digit3) => 3,
        Physical::Code(Code::Digit4) => 4,
        Physical::Code(Code::Digit5) => 5,
        Physical::Code(Code::Digit6) => 6,
        Physical::Code(Code::Digit7) => 7,
        Physical::Code(Code::Digit8) => 8,
        Physical::Code(Code::Digit9) => 9,
        // The top row's tenth key is no account, whatever it types.
        Physical::Code(Code::Digit0) => return None,
        _ => match key.as_ref() {
            Key::Character(c) => c.parse::<usize>().ok().filter(|n| (1..=9).contains(n))?,
            _ => return None,
        },
    };
    Some(Message::Nth(n - 1))
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{Event, Key, Location, Modifiers, key};

    use super::*;

    fn pressed(c: &str, modifiers: Modifiers) -> Event {
        let nowhere = key::Physical::Unidentified(key::NativeCode::Unidentified);
        pressed_at(c, nowhere, modifiers)
    }

    /// The key at `place` pressed, which types `c` on the layout in use.
    fn pressed_at(c: &str, place: key::Physical, modifiers: Modifiers) -> Event {
        Event::KeyPressed {
            key: Key::Character(c.into()),
            modified_key: Key::Character(c.into()),
            physical_key: place,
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

    /// The key that names `key` alone pressed, typing `typed` with the
    /// modifiers held.
    fn typing(key: &str, typed: &str, modifiers: Modifiers) -> Event {
        Event::KeyPressed {
            key: Key::Character(key.into()),
            modified_key: Key::Character(typed.into()),
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    fn named(named: key::Named, modifiers: Modifiers) -> Event {
        Event::KeyPressed {
            key: Key::Named(named),
            modified_key: Key::Named(named),
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn g_waits_and_each_place_has_its_key() {
        let read = |c| Map::Alone.read(pressed(c, Modifiers::empty()));
        assert!(matches!(read("g"), Some(Message::Key(Go::Wait, None))));
        // Each key carries what it does without `g`.
        let own = |c| match read(c) {
            Some(Message::Key(go, own)) => (go, own.map(|m| *m)),
            other => panic!("{c}: {other:?}"),
        };
        assert!(matches!(own("i"), (Go::To(Place::Inbox), None)));
        assert!(matches!(own("d"), (Go::To(Place::Drafts), None)));
        assert!(matches!(
            own("b"),
            (
                Go::To(Place::Later),
                Some(Message::Triage(triage::Msg::Key(triage::Key::Later)))
            )
        ));
        assert!(matches!(
            own("t"),
            (
                Go::To(Place::Sent),
                Some(Message::Reader(reader::Msg::Key(reader::Key::Plain)))
            )
        ));
        assert!(matches!(
            own("a"),
            (
                Go::To(Place::AllMail),
                Some(Message::Triage(triage::Msg::Key(triage::Key::All)))
            )
        ));
        assert!(matches!(
            own("#"),
            (
                Go::To(Place::Trash),
                Some(Message::Triage(triage::Msg::Key(triage::Key::Trash)))
            )
        ));
        assert!(matches!(
            own("!"),
            (
                Go::To(Place::Spam),
                Some(Message::Triage(triage::Msg::Key(triage::Key::Spam)))
            )
        ));
        // No key for Boîte d'envoi nor "Pas pour les agents".
        let keyed: Vec<Place> = shortcut::PLACES.iter().map(|(_, place)| *place).collect();
        assert!(!keyed.contains(&Place::Outbox) && !keyed.contains(&Place::SetApart));
        // Any other key forgets `g`, with what it does.
        assert!(matches!(
            own("j"),
            (
                Go::Other,
                Some(Message::List(list::Message::Key(list::Key::Next)))
            )
        ));
        assert!(matches!(own("q"), (Go::Other, None)));
        assert!(matches!(
            Map::Alone.read(named(key::Named::Enter, Modifiers::empty())),
            Some(Message::Key(Go::Other, Some(_)))
        ));
        // With Ctrl or Alt, a place's key is another key.
        assert!(matches!(
            Map::Alone.read(pressed("i", Modifiers::ALT)),
            Some(Message::Key(Go::Other, None))
        ));
        assert!(matches!(
            Map::Alone.read(pressed("g", Modifiers::CTRL)),
            Some(Message::Key(Go::Other, None))
        ));
    }

    #[test]
    fn a_place_s_key_goes_by_the_character_typed() {
        let go = |event| match Map::Alone.read(event) {
            Some(Message::Key(go, _)) => Some(go),
            _ => None,
        };
        // A French keyboard: `#` is AltGr and the key that types `"`
        // alone; AltGr on its way is no key, and `g` goes on waiting.
        assert!(
            Map::Alone
                .read(named(key::Named::AltGraph, Modifiers::empty()))
                .is_none()
        );
        assert_eq!(
            go(typing("\"", "#", Modifiers::empty())),
            Some(Go::To(Place::Trash))
        );
        assert_eq!(
            go(typing("!", "!", Modifiers::empty())),
            Some(Go::To(Place::Spam))
        );
        // A QWERTY one: Shift and the keys that type 3 and 1 alone.
        assert!(
            Map::Alone
                .read(named(key::Named::Shift, Modifiers::SHIFT))
                .is_none()
        );
        assert_eq!(
            go(typing("3", "#", Modifiers::SHIFT)),
            Some(Go::To(Place::Trash))
        );
        assert_eq!(
            go(typing("1", "!", Modifiers::SHIFT)),
            Some(Go::To(Place::Spam))
        );
        // The key alone types something else: no place.
        assert_eq!(go(typing("3", "3", Modifiers::empty())), Some(Go::Other));
        assert_eq!(go(typing("\"", "\"", Modifiers::empty())), Some(Go::Other));
        // A capital is another character.
        assert_eq!(go(typing("i", "I", Modifiers::SHIFT)), Some(Go::Other));
        assert_eq!(go(typing("g", "G", Modifiers::SHIFT)), Some(Go::Other));
    }

    #[test]
    fn a_composer_open_keeps_g_and_its_places() {
        let read = |event| Map::BesideComposer.read(event);
        assert!(matches!(
            read(pressed("g", Modifiers::empty())),
            Some(Message::Key(Go::Wait, None))
        ));
        assert!(matches!(
            read(pressed("#", Modifiers::empty())),
            Some(Message::Key(Go::To(Place::Trash), Some(_)))
        ));
        // What the composer takes first is another key to `g`.
        assert!(matches!(
            read(named(key::Named::Tab, Modifiers::empty())),
            Some(Message::Key(Go::Other, Some(taken)))
                if matches!(*taken, Message::ComposerKey(composer::Key::Tab { back: false }, _))
        ));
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

    #[test]
    fn alt_and_the_top_row_choose_an_account_on_any_layout() {
        use key::{Code, Physical};
        let top = |c, code, modifiers| account_key(pressed_at(c, Physical::Code(code), modifiers));
        // A French keyboard: the top row types & é " without Shift, and
        // iced gives the key as typed without the modifiers.
        assert!(matches!(
            top("&", Code::Digit1, Modifiers::ALT),
            Some(Message::Nth(0))
        ));
        assert!(matches!(
            top("\"", Code::Digit3, Modifiers::ALT),
            Some(Message::Nth(2))
        ));
        assert!(matches!(
            top("ç", Code::Digit9, Modifiers::ALT),
            Some(Message::Nth(8))
        ));
        assert!(top("à", Code::Digit0, Modifiers::ALT).is_none());
        assert!(top("&", Code::Digit1, Modifiers::empty()).is_none());
        assert!(top("&", Code::Digit1, Modifiers::ALT | Modifiers::CTRL).is_none());
        // A QWERTY one: the same keys, by their place.
        assert!(matches!(
            top("1", Code::Digit1, Modifiers::ALT),
            Some(Message::Nth(0))
        ));
        assert!(matches!(
            top("9", Code::Digit9, Modifiers::ALT),
            Some(Message::Nth(8))
        ));
        assert!(top("0", Code::Digit0, Modifiers::ALT).is_none());
        // The place wins over the character: a layout whose top row
        // types its digits in another order.
        assert!(matches!(
            top("7", Code::Digit1, Modifiers::ALT),
            Some(Message::Nth(0))
        ));
        // The numeric keypad's digits, as typed.
        assert!(matches!(
            top("3", Code::Numpad3, Modifiers::ALT),
            Some(Message::Nth(2))
        ));
    }
}
