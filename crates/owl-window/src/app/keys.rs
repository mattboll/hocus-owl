//! The window's keys (window-reading.md, section 12): the list's and the
//! reader's, triage's (triage.md, section 6), writing's (writing.md,
//! section 8), `g` then a place's key, `/` for the search's field,
//! Alt+1…9 for the accounts, Ctrl+`,` for the open account's settings.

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

/// A key pressed, as every map here reads it (section 12): what it
/// types, where it is on the keyboard, what is held with it.
///
/// iced names two keys in a press. The first, `key`, is what the place
/// types with nothing held nor locked: `"` for the French `#`, `/` for
/// the US `?`, `&` for the French `1`, End for the keypad's 1. The maps
/// mean the character typed, the second (`modified_key`): they read it
/// here, and the events nowhere else.
#[derive(Debug, Clone, PartialEq)]
struct Stroke {
    typed: Typed,
    /// Where the key is, whatever the layout types there.
    place: iced::keyboard::key::Physical,
    modifiers: iced::keyboard::Modifiers,
}

/// What a key pressed types.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Typed {
    /// Tab, Enter, an arrow: the same whatever is held.
    Named(iced::keyboard::key::Named),
    /// A character as typed, whatever got it (Shift and `3` or AltGr and
    /// `"` for `#`); a letter's key without Shift, the letter small
    /// whatever Caps Lock makes of it.
    Char(String),
    /// Shift and a letter's key (`⇧i`), the letter small.
    Capital(String),
    /// A modifier alone, on its way to a character.
    Modifier,
    /// A key that types nothing by itself (a dead accent).
    Nothing,
}

impl Stroke {
    /// `event` read, when it is a key pressed.
    fn of(event: &iced::keyboard::Event) -> Option<Self> {
        use iced::keyboard::{Event, Key};
        let Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        let typed = match modified_key.as_ref() {
            // Named by either: Shift held makes of AltGr another key on
            // some layouts.
            _ if modifier(key) || modifier(modified_key) => Typed::Modifier,
            Key::Named(named) => Typed::Named(named),
            Key::Character(c) if c.chars().all(char::is_alphabetic) => {
                if modifiers.shift() {
                    Typed::Capital(c.to_lowercase())
                } else {
                    Typed::Char(c.to_lowercase())
                }
            }
            Key::Character(c) => Typed::Char(c.to_owned()),
            Key::Unidentified => Typed::Nothing,
        };
        Some(Self {
            typed,
            place: *physical_key,
            modifiers: *modifiers,
        })
    }

    /// Neither Ctrl, Alt nor Super held.
    fn plain(&self) -> bool {
        !(self.modifiers.control() || self.modifiers.alt() || self.modifiers.logo())
    }

    /// The character typed without Shift on a letter: `j`, `#`, `4`.
    fn char(&self) -> Option<&str> {
        match &self.typed {
            Typed::Char(c) => Some(c),
            _ => None,
        }
    }

    /// The letter of the key, Shift held or not: Ctrl's keys.
    fn letter(&self) -> Option<&str> {
        match &self.typed {
            Typed::Char(c) | Typed::Capital(c) => Some(c),
            _ => None,
        }
    }
}

/// Whether `key` is a modifier or a lock.
fn modifier(key: &iced::keyboard::Key) -> bool {
    use iced::keyboard::{Key, key::Named};
    matches!(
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
    )
}

/// What the key pressed is to `g`'s wait. None for a modifier alone, on
/// the way to `#`; a capital is another key.
fn go(stroke: &Stroke) -> Option<Go> {
    if stroke.typed == Typed::Modifier {
        return None;
    }
    if !stroke.plain() {
        return Some(Go::Other);
    }
    Some(match stroke.char() {
        Some(shortcut::GO) => Go::Wait,
        Some(typed) => shortcut::PLACES
            .iter()
            .find(|(key, _)| *key == typed)
            .map_or(Go::Other, |(_, place)| Go::To(*place)),
        None => Go::Other,
    })
}

/// Which map reads a key no field took.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Map {
    /// The list's and the reader's ([`key`]).
    Alone,
    /// The same, a composer open ([`key_with_composer`]).
    BesideComposer,
    /// The same, the find's field open ([`key_while_finding`]).
    Finding,
}

impl Map {
    /// The key pressed: what it is to `g`'s wait, and what it does
    /// without it. Every key no field took comes through here, `/` and
    /// Alt+1…9 too.
    pub(super) fn read(self, event: iced::keyboard::Event) -> Option<Message> {
        let stroke = Stroke::of(&event)?;
        let does = match self {
            Map::Alone => key(&stroke),
            Map::BesideComposer => key_with_composer(&stroke),
            Map::Finding => key_while_finding(&stroke),
        }
        .or_else(|| slash_key(&stroke))
        .or_else(|| account_key(&stroke));
        match go(&stroke) {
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
/// Ctrl+C, Ctrl+`,`, Shift+Tab and the two capitals, when no field has
/// them.
fn key(stroke: &Stroke) -> Option<Message> {
    use iced::keyboard::key::Named;
    let reader = |key| Some(Message::Reader(reader::Msg::Key(key)));
    let find = |find| Some(Message::Reader(reader::Msg::Find(find)));
    if command_alone(stroke.modifiers) {
        return match stroke.letter() {
            Some("c") => reader(reader::Key::Copy),
            // Find in the open mail (gmail-misses.md, section 3.2).
            Some("f") => find(reader::FindMsg::Open),
            // Print the conversation (gmail-misses.md, section 4.2).
            Some("p") => Some(Message::Reader(reader::Msg::Print(None))),
            Some("g") => find(reader::FindMsg::Step {
                back: stroke.modifiers.shift(),
            }),
            // The comma as typed: its own key on a QWERTY keyboard, the
            // one at that keyboard's `m` on a French one, without Shift
            // on both.
            Some(shortcut::SETTINGS) => Some(Message::SettingsKey),
            _ => None,
        };
    }
    if !stroke.plain() {
        return None;
    }
    let triage = |key| Some(Message::Triage(triage::Msg::Key(key)));
    let list = |key| Some(Message::List(list::Message::Key(key)));
    let c = match &stroke.typed {
        Typed::Named(named) => {
            return match named {
                Named::F3 => find(reader::FindMsg::Step {
                    back: stroke.modifiers.shift(),
                }),
                Named::Tab if stroke.modifiers.shift() => reader(reader::Key::Previous),
                Named::Tab => reader(reader::Key::Next),
                Named::Space | Named::PageDown => reader(reader::Key::Scroll(PAGE)),
                Named::PageUp => reader(reader::Key::Scroll(-PAGE)),
                Named::ArrowDown => reader(reader::Key::Scroll(LINE)),
                Named::ArrowUp => reader(reader::Key::Scroll(-LINE)),
                Named::Enter => list(list::Key::Open),
                Named::ArrowRight => list(list::Key::Expand),
                Named::ArrowLeft => list(list::Key::Collapse),
                Named::Escape => list(list::Key::Back),
                _ => None,
            };
        }
        Typed::Capital(c) => {
            return match c.as_str() {
                "i" => triage(triage::Key::Read),
                "u" => triage(triage::Key::Unread),
                _ => None,
            };
        }
        Typed::Char(c) => c.as_str(),
        Typed::Modifier | Typed::Nothing => return None,
    };
    // The Plus tard picker's choices, by rank: the digit typed.
    let later = |rank| {
        Some(Message::Triage(triage::Msg::Later(crate::later::Msg::Key(
            rank,
        ))))
    };
    if let Some(rank) = crate::later::KEYS.iter().position(|k| *k == c) {
        return later(rank);
    }
    let write = |write| Some(Message::Write(write));
    match c {
        "t" => reader(reader::Key::Plain),
        "?" => Some(Message::Sheet(sheets::Msg::OpenKeys)),
        // Writing (writing.md, section 8); `a` is `* a` after a star,
        // else À tous: triage tells them apart.
        shortcut::NEW => write(Write::New),
        shortcut::REPLY => write(Write::Reply),
        shortcut::FORWARD => write(Write::Forward),
        shortcut::ARCHIVE => triage(triage::Key::Archive),
        "z" => triage(triage::Key::Undo),
        shortcut::LATER => triage(triage::Key::Later),
        shortcut::TRASH => triage(triage::Key::Trash),
        shortcut::SPAM => triage(triage::Key::Spam),
        "*" => triage(triage::Key::Star),
        shortcut::REPLY_ALL => triage(triage::Key::All),
        "n" => triage(triage::Key::None),
        "j" => list(list::Key::Next),
        "k" => list(list::Key::Previous),
        "o" => list(list::Key::Open),
        shortcut::BACK => list(list::Key::Back),
        shortcut::CHECK => list(list::Key::Check),
        // No key by what it types: the picker's, by its place.
        _ => later_place(stroke).and_then(later),
    }
}

/// The Plus tard picker's choice the key's place is, by rank: the top
/// row's first four keys, which type `1`…`4` on a QWERTY keyboard and
/// & é " ' on a French one, where the digits are behind Shift (as
/// Alt+1…9, [`account_key`]). Only for a key that is no other key by
/// what it types: `#` and `!` are typed there too, and stay the Trash and
/// Spam. With Shift the place is what it types, a digit or not.
fn later_place(stroke: &Stroke) -> Option<usize> {
    if stroke.modifiers.shift() {
        return None;
    }
    let rank = top_row(stroke.place)?.checked_sub(1)?;
    (rank < crate::later::KEYS.len()).then_some(rank)
}

/// The digit a QWERTY keyboard types at `place`, a key of the top row:
/// what the picker's choices and Alt+1…9 go by, whatever the layout types
/// there.
fn top_row(place: iced::keyboard::key::Physical) -> Option<usize> {
    use iced::keyboard::key::{Code, Physical};
    let Physical::Code(code) = place else {
        return None;
    };
    [
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ]
    .iter()
    .position(|digit| *digit == code)
}

/// The same, a composer open: Tab, Shift+Tab, Enter and Space go to it
/// first (daily-use.md, section 10), what they do without it carried
/// along for when its focus is elsewhere.
fn key_with_composer(stroke: &Stroke) -> Option<Message> {
    use iced::keyboard::key::Named;
    let otherwise = key(stroke);
    let modifiers = stroke.modifiers;
    // Ctrl+Z out of the text: after ✕, the signature comes back
    // (richer-writing.md section 2.6); the text's own undo otherwise.
    if modifiers.command() && !modifiers.shift() && !modifiers.alt() && stroke.char() == Some("z") {
        return Some(Message::Composer(composer::Msg::Undo));
    }
    if !stroke.plain() {
        return otherwise;
    }
    let Typed::Named(named) = stroke.typed else {
        return otherwise;
    };
    let taken = match named {
        Named::Tab => composer::Key::Tab {
            back: modifiers.shift(),
        },
        Named::Enter | Named::Space => composer::Key::Press,
        Named::ArrowDown => composer::Key::Step { down: true },
        Named::ArrowUp => composer::Key::Step { down: false },
        Named::ArrowLeft => composer::Key::Across { right: false },
        Named::ArrowRight => composer::Key::Across { right: true },
        _ => return otherwise,
    };
    Some(Message::ComposerKey(taken, otherwise.map(Box::new)))
}

/// Space and Page Down scroll the reader this far; an arrow, a line.
const PAGE: f32 = 560.0;
const LINE: f32 = 48.0;

/// The find's field open (gmail-misses.md, section 3.2): Enter, which
/// its field leaves, the next place, Shift+Enter the previous; Escape
/// closes it. The rest as without it.
fn key_while_finding(stroke: &Stroke) -> Option<Message> {
    use iced::keyboard::key::Named;
    let find = |find| Some(Message::Reader(reader::Msg::Find(find)));
    match stroke.typed {
        Typed::Named(Named::Enter) if stroke.plain() => find(reader::FindMsg::Step {
            back: stroke.modifiers.shift(),
        }),
        Typed::Named(Named::Escape) if stroke.plain() => find(reader::FindMsg::Close),
        _ => key(stroke),
    }
}

/// Escape in the find's field, which takes it: the field closed.
pub(super) fn escape_from_find(
    event: iced::Event,
    status: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::key::Named;
    let iced::Event::Keyboard(event) = event else {
        return None;
    };
    let escape = Stroke::of(&event)?.typed == Typed::Named(Named::Escape);
    (escape && status == iced::event::Status::Captured)
        .then_some(Message::Reader(reader::Msg::Find(reader::FindMsg::Close)))
}

/// Escape in the search's field, which takes it: back to the inbox.
pub(super) fn escape_from_field(
    event: iced::Event,
    status: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::key::Named;
    let iced::Event::Keyboard(event) = event else {
        return None;
    };
    let escape = Stroke::of(&event)?.typed == Typed::Named(Named::Escape);
    (escape && status == iced::event::Status::Captured)
        .then_some(Message::Search(search::Msg::Clear))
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
    use iced::keyboard::key::Named;
    let iced::Event::Keyboard(event) = event else {
        return None;
    };
    let stroke = Stroke::of(&event)?;
    if !stroke.plain() {
        return None;
    }
    // The keypad's digits, Num Lock on, are the field's: no arrows.
    let Typed::Named(named) = stroke.typed else {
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
fn slash_key(stroke: &Stroke) -> Option<Message> {
    (stroke.plain() && stroke.char() == Some("/")).then_some(Message::Search(search::Msg::Focus))
}

/// Alt+1…9: the accounts, in the sidebar's order (section 12).
///
/// The top row's keys go by their place: a French keyboard types & é "
/// there without Shift, and the digits with it. Any other key (the
/// numeric keypad's) goes by the digit it types.
fn account_key(stroke: &Stroke) -> Option<Message> {
    let modifiers = stroke.modifiers;
    if !modifiers.alt() || modifiers.control() || modifiers.logo() {
        return None;
    }
    let n = match top_row(stroke.place) {
        // The top row's tenth key is no account, whatever it types.
        Some(0) => return None,
        Some(n) => n,
        None => stroke
            .char()?
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=9).contains(n))?,
    };
    Some(Message::Nth(n - 1))
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{Event, Key, Modifiers, key};

    use super::*;
    use crate::keyboard::Layout::{French, Us};
    use crate::keyboard::{LAYOUTS, keypad, named, pressed};

    const NONE: Modifiers = Modifiers::empty();

    /// What `message` does, `g`'s wait apart.
    fn own(message: Option<Message>) -> Option<Message> {
        match message {
            Some(Message::Key(_, own)) => own.map(|m| *m),
            other => other,
        }
    }

    /// What a press does, `g`'s wait apart, as the window's subscription
    /// reads it.
    fn does(event: Event) -> Option<Message> {
        own(Map::Alone.read(event))
    }

    /// The same, in words.
    fn said(event: Event) -> Option<String> {
        does(event).map(|m| format!("{m:?}"))
    }

    /// What a press is to `g`'s wait.
    fn goes(event: Event) -> Option<Go> {
        match Map::Alone.read(event) {
            Some(Message::Key(go, _)) => Some(go),
            _ => None,
        }
    }

    #[test]
    fn slash_finds_the_field_and_escape_leaves_the_search() {
        for layout in LAYOUTS {
            assert!(matches!(
                does(layout.typing("/")),
                Some(Message::Search(search::Msg::Focus))
            ));
            assert!(does(layout.holding(Modifiers::CTRL, "/")).is_none());
        }
        let escape = |status| {
            escape_from_field(
                iced::Event::Keyboard(named(key::Named::Escape, NONE)),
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
        let chooser = |event, status| {
            chooser_key(
                iced::Event::Keyboard(event),
                status,
                iced::window::Id::unique(),
            )
            .and_then(|m| match m {
                Message::Triage(triage::Msg::Later(msg)) => Some(msg),
                _ => None,
            })
        };
        let named = |k, status| chooser(named(k, NONE), status);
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
        // Digits are the field's, the keypad's too: its 2 is ↓ only
        // without Num Lock.
        for layout in LAYOUTS {
            assert_eq!(chooser(layout.typing("1"), Status::Captured), None);
        }
        assert_eq!(chooser(keypad(2, true, NONE), Status::Captured), None);
        assert_eq!(
            chooser(keypad(2, false, NONE), Status::Captured),
            Some(Msg::Move(Move::Days(7)))
        );
    }

    #[test]
    fn ctrl_f_finds_in_the_open_mail_and_its_field_keeps_its_keys() {
        let find = |m: Option<Message>| match m {
            Some(Message::Reader(reader::Msg::Find(find))) => Some(format!("{find:?}")),
            _ => None,
        };
        let step = |back: bool| Some(format!("{:?}", reader::FindMsg::Step { back }));
        for layout in LAYOUTS {
            assert_eq!(
                find(does(layout.holding(Modifiers::CTRL, "f"))),
                Some("Open".to_owned())
            );
            assert_eq!(
                find(does(layout.holding(Modifiers::CTRL, "g"))),
                step(false)
            );
            assert_eq!(
                find(does(
                    layout.holding(Modifiers::CTRL | Modifiers::SHIFT, "g")
                )),
                step(true)
            );
        }
        assert_eq!(find(does(named(key::Named::F3, NONE))), step(false));
        assert_eq!(
            find(does(named(key::Named::F3, Modifiers::SHIFT))),
            step(true)
        );
        // The field open: Enter steps, Escape closes; `j` is still the list's.
        let finding = |event| own(Map::Finding.read(event));
        assert_eq!(find(finding(named(key::Named::Enter, NONE))), step(false));
        assert_eq!(
            find(finding(named(key::Named::Enter, Modifiers::SHIFT))),
            step(true)
        );
        assert_eq!(
            find(finding(named(key::Named::Escape, NONE))),
            Some("Close".to_owned())
        );
        assert!(matches!(
            finding(Us.typing("j")),
            Some(Message::List(list::Message::Key(list::Key::Next)))
        ));
        let escape = escape_from_find(
            iced::Event::Keyboard(named(key::Named::Escape, NONE)),
            iced::event::Status::Captured,
            iced::window::Id::unique(),
        );
        assert_eq!(find(escape), Some("Close".to_owned()));
    }

    #[test]
    fn a_question_mark_opens_the_keyboard_sheet() {
        for layout in LAYOUTS {
            assert!(matches!(
                does(layout.typing("?")),
                Some(Message::Sheet(sheets::Msg::OpenKeys))
            ));
            assert!(does(layout.holding(Modifiers::CTRL, "?")).is_none());
        }
    }

    #[test]
    fn c_r_f_write_and_a_is_left_to_triage() {
        for layout in LAYOUTS {
            for (c, write) in [
                ("c", Write::New),
                ("r", Write::Reply),
                ("f", Write::Forward),
            ] {
                assert!(
                    matches!(does(layout.typing(c)), Some(Message::Write(w)) if w == write),
                    "{c}"
                );
            }
            // `a` is `* a` after a star, else À tous: triage tells them
            // apart.
            assert!(matches!(
                does(layout.typing("a")),
                Some(Message::Triage(triage::Msg::Key(triage::Key::All)))
            ));
        }
    }

    #[test]
    fn a_composer_open_takes_tab_enter_and_space_first() {
        let beside = |event| own(Map::BesideComposer.read(event));
        // Tab, and what it does without the composer: the reader's links.
        assert!(matches!(
            beside(named(key::Named::Tab, Modifiers::SHIFT)),
            Some(Message::ComposerKey(composer::Key::Tab { back: true }, Some(otherwise)))
                if matches!(*otherwise, Message::Reader(reader::Msg::Key(reader::Key::Previous)))
        ));
        assert!(matches!(
            beside(named(key::Named::Enter, NONE)),
            Some(Message::ComposerKey(composer::Key::Press, Some(_)))
        ));
        // The rest as without it, `/` and the accounts too.
        for layout in LAYOUTS {
            assert!(matches!(
                beside(layout.typing("c")),
                Some(Message::Write(Write::New))
            ));
            assert!(matches!(
                beside(layout.typing("/")),
                Some(Message::Search(search::Msg::Focus))
            ));
            assert!(matches!(
                beside(layout.at(key::Code::Digit2, Modifiers::ALT)),
                Some(Message::Nth(1))
            ));
            // Ctrl+Z out of the text, Caps Lock on or not; with Shift,
            // nothing of the composer's.
            assert!(matches!(
                beside(layout.holding(Modifiers::CTRL, "z")),
                Some(Message::Composer(composer::Msg::Undo))
            ));
            assert!(matches!(
                beside(layout.locked(Modifiers::CTRL, "z")),
                Some(Message::Composer(composer::Msg::Undo))
            ));
            assert!(beside(layout.holding(Modifiers::CTRL | Modifiers::SHIFT, "z")).is_none());
        }
        assert!(beside(named(key::Named::Tab, Modifiers::CTRL)).is_none());
    }

    #[test]
    fn g_waits_and_each_place_has_its_key() {
        let read = |c| Map::Alone.read(Us.typing(c));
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
            Map::Alone.read(named(key::Named::Enter, NONE)),
            Some(Message::Key(Go::Other, Some(_)))
        ));
        // With Ctrl or Alt, a place's key is another key.
        assert!(matches!(
            Map::Alone.read(Us.holding(Modifiers::ALT, "i")),
            Some(Message::Key(Go::Other, None))
        ));
        // Ctrl+G is not `g`: the find's next place.
        assert!(matches!(
            Map::Alone.read(Us.holding(Modifiers::CTRL, "g")),
            Some(Message::Key(Go::Other, Some(_)))
        ));
    }

    #[test]
    fn a_place_s_key_goes_by_the_character_typed() {
        // A French keyboard: `#` is AltGr and the key that types `"`
        // alone; AltGr on its way is no key, and `g` goes on waiting.
        assert!(Map::Alone.read(named(key::Named::AltGraph, NONE)).is_none());
        assert_eq!(goes(French.typing("#")), Some(Go::To(Place::Trash)));
        assert_eq!(goes(French.typing("!")), Some(Go::To(Place::Spam)));
        // A QWERTY one: Shift and the keys that type 3 and 1 alone.
        assert!(
            Map::Alone
                .read(named(key::Named::Shift, Modifiers::SHIFT))
                .is_none()
        );
        assert_eq!(goes(Us.typing("#")), Some(Go::To(Place::Trash)));
        assert_eq!(goes(Us.typing("!")), Some(Go::To(Place::Spam)));
        // The key alone types something else: no place.
        assert_eq!(goes(Us.typing("3")), Some(Go::Other));
        assert_eq!(goes(French.typing("\"")), Some(Go::Other));
        for layout in LAYOUTS {
            // A capital is another key: Shift and the letter's.
            assert_eq!(goes(layout.holding(Modifiers::SHIFT, "i")), Some(Go::Other));
            assert_eq!(goes(layout.holding(Modifiers::SHIFT, "g")), Some(Go::Other));
            // Caps Lock is not Shift: the same keys as without it.
            assert_eq!(goes(layout.locked(NONE, "g")), Some(Go::Wait));
            assert_eq!(goes(layout.locked(NONE, "i")), Some(Go::To(Place::Inbox)));
            assert_eq!(goes(layout.locked(Modifiers::SHIFT, "i")), Some(Go::Other));
        }
    }

    #[test]
    fn a_composer_open_keeps_g_and_its_places() {
        let read = |event| Map::BesideComposer.read(event);
        assert!(matches!(
            read(French.typing("g")),
            Some(Message::Key(Go::Wait, None))
        ));
        assert!(matches!(
            read(French.typing("#")),
            Some(Message::Key(Go::To(Place::Trash), Some(_)))
        ));
        // What the composer takes first is another key to `g`.
        assert!(matches!(
            read(named(key::Named::Tab, NONE)),
            Some(Message::Key(Go::Other, Some(taken)))
                if matches!(*taken, Message::ComposerKey(composer::Key::Tab { back: false }, _))
        ));
    }

    #[test]
    fn alt_and_a_digit_choose_an_account() {
        use key::Code;
        assert!(matches!(
            does(Us.at(Code::Digit3, Modifiers::ALT)),
            Some(Message::Nth(2))
        ));
        assert!(does(Us.at(Code::Digit0, Modifiers::ALT)).is_none());
        assert!(does(Us.at(Code::Digit3, Modifiers::ALT | Modifiers::CTRL)).is_none());
        // Without Alt, the key is what it types.
        assert_eq!(
            said(Us.at(Code::Digit3, NONE)).as_deref(),
            Some("Triage(Later(Key(2)))")
        );
    }

    #[test]
    fn alt_and_the_top_row_choose_an_account_on_any_layout() {
        use key::{Code, Physical};
        let top = |code, held| does(French.at(code, held));
        // A French keyboard: the top row types & é " without Shift, and
        // the digits with it.
        assert!(matches!(
            top(Code::Digit1, Modifiers::ALT),
            Some(Message::Nth(0))
        ));
        assert!(matches!(
            top(Code::Digit3, Modifiers::ALT),
            Some(Message::Nth(2))
        ));
        assert!(matches!(
            top(Code::Digit9, Modifiers::ALT),
            Some(Message::Nth(8))
        ));
        assert!(matches!(
            top(Code::Digit9, Modifiers::ALT | Modifiers::SHIFT),
            Some(Message::Nth(8))
        ));
        assert!(top(Code::Digit0, Modifiers::ALT).is_none());
        // Without Alt, the place is the picker's first choice.
        assert_eq!(
            said(French.at(Code::Digit1, NONE)).as_deref(),
            Some("Triage(Later(Key(0)))")
        );
        assert!(top(Code::Digit1, Modifiers::ALT | Modifiers::CTRL).is_none());
        // The place wins over the character: a layout whose top row
        // types its digits in another order.
        let seven = || Key::Character("7".into());
        assert!(matches!(
            does(pressed(
                seven(),
                seven(),
                Physical::Code(Code::Digit1),
                Modifiers::ALT
            )),
            Some(Message::Nth(0))
        ));
        // The numeric keypad's digits, as typed: Num Lock on.
        assert!(matches!(
            does(keypad(3, true, Modifiers::ALT)),
            Some(Message::Nth(2))
        ));
        assert!(does(keypad(3, false, Modifiers::ALT)).is_none());
    }

    /// Ctrl and the comma typed: the open account's settings. The comma
    /// is the key at a QWERTY keyboard's `m` on a French one, its own on
    /// a US one, without Shift on both.
    #[test]
    fn ctrl_and_a_comma_are_the_open_account_s_settings_on_both_layouts() {
        use key::{Code, Physical};
        let ctrl = Modifiers::CTRL;
        for (layout, place) in [(French, Code::KeyM), (Us, Code::Comma)] {
            let event = layout.holding(ctrl, ",");
            assert!(
                matches!(
                    &event,
                    Event::KeyPressed { physical_key, modifiers, .. }
                        if *physical_key == Physical::Code(place) && *modifiers == ctrl
                ),
                "{event:?}"
            );
            assert_eq!(said(event).as_deref(), Some("SettingsKey"), "{layout:?}");
            // `g` does not wait through it.
            assert_eq!(goes(layout.holding(ctrl, ",")), Some(Go::Other));
            for (event, does_this) in [
                // The comma alone is no key, nor with Alt or Super too.
                (layout.typing(","), None),
                (layout.holding(Modifiers::ALT, ","), None),
                (layout.holding(ctrl | Modifiers::ALT, ","), None),
                (layout.holding(ctrl | Modifiers::LOGO, ","), None),
                // With Shift the place types another character: `?`
                // there on a French keyboard, `<` on a US one.
                (layout.at(place, ctrl | Modifiers::SHIFT), None),
                // The other layout's place types no comma here.
                (French.at(Code::Comma, ctrl), None),
                (Us.at(Code::KeyM, ctrl), None),
                // Ctrl+C stays.
                (layout.holding(ctrl, "c"), Some("Reader(Key(Copy))")),
            ] {
                assert_eq!(said(event.clone()).as_deref(), does_this, "{event:?}");
            }
            // A composer open: the same key, when no field of it took it.
            assert!(matches!(
                own(Map::BesideComposer.read(layout.holding(ctrl, ","))),
                Some(Message::SettingsKey)
            ));
        }
    }

    /// The picker's `1`…`4`: the top row's first four keys by their
    /// place, without Shift on a French keyboard too; the digit typed
    /// wherever it is typed; `#` and `!`, typed on those keys, stay the
    /// Trash and Spam.
    #[test]
    fn the_picker_s_choices_are_the_top_row_s_places_and_the_digits_typed() {
        use key::{Code, Physical};
        let places = [Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4];
        let choice = |rank: usize| format!("Triage(Later(Key({rank})))");
        for layout in LAYOUTS {
            for (rank, place) in places.into_iter().enumerate() {
                // The key alone: & é " ' on a French keyboard.
                assert_eq!(
                    said(layout.at(place, NONE)),
                    Some(choice(rank)),
                    "{layout:?} {place:?}"
                );
                // The digit typed, behind Shift on a French keyboard.
                let digit = (rank + 1).to_string();
                assert_eq!(
                    said(layout.typing(&digit)),
                    Some(choice(rank)),
                    "{layout:?} {digit}"
                );
                // With Ctrl, another key; with Alt, the account's.
                assert_eq!(said(layout.at(place, Modifiers::CTRL)), None);
                assert_eq!(
                    said(layout.at(place, Modifiers::ALT)),
                    Some(format!("Nth({rank})"))
                );
            }
            // The fifth key is no choice.
            assert_eq!(said(layout.at(Code::Digit5, NONE)), None);
            // `#` and `!` as typed, on the top row or not.
            assert_eq!(
                said(layout.typing("#")).as_deref(),
                Some("Triage(Key(Trash))")
            );
            assert_eq!(
                said(layout.typing("!")).as_deref(),
                Some("Triage(Key(Spam))")
            );
        }
        // A French keyboard's digits are those keys with Shift: all four.
        for (rank, place) in places.into_iter().enumerate() {
            assert_eq!(said(French.at(place, Modifiers::SHIFT)), Some(choice(rank)));
        }
        // A US keyboard's top row with Shift is what it types: `!` and
        // `#` their gestures, `@` and `$` no key.
        assert_eq!(said(Us.typing("@")), None);
        assert_eq!(said(Us.typing("$")), None);
        // Caps Lock makes a capital of the French `é`: its place still.
        let capital = pressed(
            Key::Character("é".into()),
            Key::Character("É".into()),
            Physical::Code(Code::Digit2),
            NONE,
        );
        assert_eq!(said(capital), Some(choice(1)));
        // The numeric keypad, by the digit typed: Num Lock on.
        for digit in 1..=4u8 {
            assert_eq!(
                said(keypad(digit, true, NONE)),
                Some(choice(usize::from(digit) - 1))
            );
        }
        assert_eq!(said(keypad(1, false, NONE)), None);
        assert_eq!(
            said(keypad(4, false, NONE)).as_deref(),
            Some("List(Key(Collapse))")
        );
        // A composer open: the same.
        assert!(matches!(
            own(Map::BesideComposer.read(French.at(Code::Digit3, NONE))),
            Some(Message::Triage(triage::Msg::Later(crate::later::Msg::Key(
                2
            ))))
        ));
    }

    /// `⇧i` is Shift and the key of `i`, whatever Caps Lock makes the key
    /// type; Caps Lock alone leaves every letter its key.
    #[test]
    fn a_capital_is_shift_and_a_letter_whatever_caps_lock() {
        for layout in LAYOUTS {
            let shift = Modifiers::SHIFT;
            for (event, does_this) in [
                (layout.holding(shift, "i"), Some("Triage(Key(Read))")),
                (layout.locked(shift, "i"), Some("Triage(Key(Read))")),
                (layout.locked(NONE, "i"), None),
                (layout.holding(shift, "u"), Some("Triage(Key(Unread))")),
                (layout.locked(shift, "u"), Some("Triage(Key(Unread))")),
                (layout.locked(NONE, "u"), Some("List(Key(Back))")),
                (layout.locked(NONE, "j"), Some("List(Key(Next))")),
                (layout.locked(NONE, "a"), Some("Triage(Key(All))")),
                // No other capital is a key.
                (layout.holding(shift, "j"), None),
                (layout.holding(shift, "e"), None),
                (layout.locked(shift, "c"), None),
                // Ctrl+C, with Shift or the lock too.
                (
                    layout.holding(Modifiers::CTRL | shift, "c"),
                    Some("Reader(Key(Copy))"),
                ),
                (
                    layout.locked(Modifiers::CTRL, "c"),
                    Some("Reader(Key(Copy))"),
                ),
            ] {
                assert_eq!(said(event.clone()).as_deref(), does_this, "{event:?}");
            }
        }
    }

    /// The key a place types alone is not the one it types with Shift or
    /// AltGr: `3` is not `#`, nor `"`; `/` is not `?`.
    #[test]
    fn a_key_alone_is_not_what_shift_or_alt_gr_makes_of_it() {
        for (event, does_this) in [
            (Us.typing("3"), Some("Triage(Later(Key(2)))")),
            (Us.typing("1"), Some("Triage(Later(Key(0)))")),
            (Us.typing("8"), None),
            (Us.typing("/"), Some("Search(Focus)")),
            (French.typing("("), None),
            (French.typing("-"), None),
            (French.typing(","), None),
            (French.typing(":"), None),
            (French.typing("3"), Some("Triage(Later(Key(2)))")),
            (French.typing("§"), None),
            (French.typing("µ"), None),
        ] {
            assert_eq!(said(event.clone()).as_deref(), does_this, "{event:?}");
        }
    }

    /// Every key of the `?` sheet, pressed as a real keyboard gives it,
    /// French and US: the key iced names first is the place's alone (`"`
    /// for the French `#`, `/` for the US `?`), not the one typed.
    #[test]
    fn every_key_of_the_map_is_read_as_typed_on_both_layouts() {
        use key::Code;
        let none = NONE;
        let mut wrong = Vec::new();
        for layout in LAYOUTS {
            let mut check = |shown: &str, event: Event, does_this: &str| {
                let did = said(event);
                if did.as_deref() != Some(does_this) {
                    wrong.push(format!("{layout:?} {shown}: {did:?}, not {does_this}"));
                }
            };
            for (c, does_this) in [
                ("j", "List(Key(Next))"),
                ("k", "List(Key(Previous))"),
                ("o", "List(Key(Open))"),
                ("u", "List(Key(Back))"),
                ("x", "List(Key(Check))"),
                ("t", "Reader(Key(Plain))"),
                ("/", "Search(Focus)"),
                ("?", "Sheet(OpenKeys)"),
                ("e", "Triage(Key(Archive))"),
                ("b", "Triage(Key(Later))"),
                ("1", "Triage(Later(Key(0)))"),
                ("2", "Triage(Later(Key(1)))"),
                ("3", "Triage(Later(Key(2)))"),
                ("4", "Triage(Later(Key(3)))"),
                ("#", "Triage(Key(Trash))"),
                ("!", "Triage(Key(Spam))"),
                ("*", "Triage(Key(Star))"),
                ("a", "Triage(Key(All))"),
                ("n", "Triage(Key(None))"),
                ("z", "Triage(Key(Undo))"),
                ("c", "Write(New)"),
                ("r", "Write(Reply)"),
                ("f", "Write(Forward)"),
            ] {
                check(c, layout.typing(c), does_this);
            }
            check(
                "⇧i",
                layout.holding(Modifiers::SHIFT, "i"),
                "Triage(Key(Read))",
            );
            check(
                "⇧u",
                layout.holding(Modifiers::SHIFT, "u"),
                "Triage(Key(Unread))",
            );
            check(
                "Ctrl+C",
                layout.holding(Modifiers::CTRL, "c"),
                "Reader(Key(Copy))",
            );
            check(
                "Ctrl+,",
                layout.holding(Modifiers::CTRL, shortcut::SETTINGS),
                "SettingsKey",
            );
            for (shown, k, held, does_this) in [
                ("↵", key::Named::Enter, none, "List(Key(Open))"),
                ("→", key::Named::ArrowRight, none, "List(Key(Expand))"),
                ("←", key::Named::ArrowLeft, none, "List(Key(Collapse))"),
                ("Échap", key::Named::Escape, none, "List(Key(Back))"),
                (
                    "Espace",
                    key::Named::Space,
                    none,
                    "Reader(Key(Scroll(560.0)))",
                ),
                (
                    "↓",
                    key::Named::ArrowDown,
                    none,
                    "Reader(Key(Scroll(48.0)))",
                ),
                ("↑", key::Named::ArrowUp, none, "Reader(Key(Scroll(-48.0)))"),
                ("Tab", key::Named::Tab, none, "Reader(Key(Next))"),
                (
                    "⇧Tab",
                    key::Named::Tab,
                    Modifiers::SHIFT,
                    "Reader(Key(Previous))",
                ),
            ] {
                check(shown, named(k, held), does_this);
            }
            // The accounts, by the top row's places.
            for (n, place) in [
                Code::Digit1,
                Code::Digit2,
                Code::Digit3,
                Code::Digit4,
                Code::Digit5,
                Code::Digit6,
                Code::Digit7,
                Code::Digit8,
                Code::Digit9,
            ]
            .into_iter()
            .enumerate()
            {
                check(
                    &format!("Alt+{}", n + 1),
                    layout.at(place, Modifiers::ALT),
                    &format!("Nth({n})"),
                );
            }
            // `g`, then each place's key.
            if goes(layout.typing(shortcut::GO)) != Some(Go::Wait) {
                wrong.push(format!("{layout:?} g"));
            }
            for (c, place) in shortcut::PLACES {
                let went = goes(layout.typing(c));
                if went != Some(Go::To(place)) {
                    wrong.push(format!("{layout:?} g {c}: {went:?}"));
                }
            }
        }
        // The numeric keypad, Num Lock on: its digits, not the arrows
        // its places are without the lock.
        for (shown, event, does_this) in [
            ("keypad 2", keypad(2, true, none), "Triage(Later(Key(1)))"),
            (
                "keypad ↓",
                keypad(2, false, none),
                "Reader(Key(Scroll(48.0)))",
            ),
            ("Alt+keypad 3", keypad(3, true, Modifiers::ALT), "Nth(2)"),
        ] {
            let did = said(event);
            if did.as_deref() != Some(does_this) {
                wrong.push(format!("{shown}: {did:?}, not {does_this}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
