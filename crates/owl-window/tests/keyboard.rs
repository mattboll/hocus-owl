//! A keyboard for the tests: each press as iced_winit gives it on Linux,
//! for a French and a US layout (window-reading.md, section 12).
//!
//! A press names two keys (iced_winit's `conversion.rs`, winit's xkb
//! `KeyContext::process_key_event`): `key` is what the place types with
//! nothing held (xkb's first level: `"` for the French `#`, `/` for the US
//! `?`, End for the keypad's 1), `modified_key` what it types with what is
//! held and locked. `modifiers` holds Shift, Ctrl, Alt and Super, never
//! AltGr nor a lock. `text` is what a field would type: with Ctrl held,
//! xkb makes a control character of a letter, which no field types, and
//! leaves `,` a comma, which the window's root keeps from its fields
//! (`ui::typing`; [`with_ctrl`]). An event written by hand with the same
//! key twice hides every key that needs Shift or AltGr: the tests press
//! through here.
//!
//! The window's own tests take this file too (`src/lib.rs`).

use iced::keyboard::key::{Code, Named, NativeCode, Physical};
use iced::keyboard::{Event, Key, Location, Modifiers};

/// A layout: what each place types alone, with Shift, with AltGr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// xkb's `fr`: AZERTY, the digits behind Shift, `#` and `€` behind
    /// AltGr.
    French,
    /// xkb's `us`: QWERTY, nothing behind AltGr.
    Us,
}

pub const LAYOUTS: [Layout; 2] = [Layout::French, Layout::Us];

/// The places of the four rows, the same on every keyboard.
const ROWS: [&[Code]; 4] = [
    &[
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
        Code::Digit0,
        Code::Minus,
        Code::Equal,
    ],
    &[
        Code::KeyQ,
        Code::KeyW,
        Code::KeyE,
        Code::KeyR,
        Code::KeyT,
        Code::KeyY,
        Code::KeyU,
        Code::KeyI,
        Code::KeyO,
        Code::KeyP,
        Code::BracketLeft,
        Code::BracketRight,
    ],
    &[
        Code::KeyA,
        Code::KeyS,
        Code::KeyD,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::Semicolon,
        Code::Quote,
        Code::Backslash,
    ],
    &[
        Code::KeyZ,
        Code::KeyX,
        Code::KeyC,
        Code::KeyV,
        Code::KeyB,
        Code::KeyN,
        Code::KeyM,
        Code::Comma,
        Code::Period,
        Code::Slash,
    ],
];

/// What the rows type at each level (alone, with Shift, with AltGr), a
/// character a place; a space where the place types no character there
/// (a dead key, nothing).
type Levels = [[&'static str; 4]; 3];

const ALONE: usize = 0;
const SHIFT: usize = 1;

/// `/usr/share/X11/xkb/symbols/fr`, its first layout.
const FRENCH: Levels = [
    [
        "&é\"'(-è_çà)=",
        "azertyuiop $",
        "qsdfghjklmù*",
        "wxcvbn,;:!",
    ],
    ["1234567890°+", "AZERTYUIOP £", "QSDFGHJKLM%µ", "WXCVBN?./§"],
    [" ~#{[|`\\^@]}", "  €", "", ""],
];

const US: Levels = [
    [
        "1234567890-=",
        "qwertyuiop[]",
        "asdfghjkl;'\\",
        "zxcvbnm,./",
    ],
    [
        "!@#$%^&*()_+",
        "QWERTYUIOP{}",
        "ASDFGHJKL:\"|",
        "ZXCVBNM<>?",
    ],
    ["", "", "", ""],
];

impl Layout {
    fn levels(self) -> &'static Levels {
        match self {
            Layout::French => &FRENCH,
            Layout::Us => &US,
        }
    }

    /// The place that types `c`, and the level it is at.
    fn find(self, c: &str) -> (Code, usize) {
        let mut chars = c.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            panic!("{c:?} is not one character");
        };
        assert_ne!(c, ' ', "the space bar is a named key");
        for (level, rows) in self.levels().iter().enumerate() {
            for (row, typed) in rows.iter().enumerate() {
                if let Some(at) = typed.chars().position(|t| t == c) {
                    return (ROWS[row][at], level);
                }
            }
        }
        panic!("no key types {c:?} on {self:?}");
    }

    /// What `place` types at `level`, if a character.
    fn typed(self, place: Code, level: usize) -> Option<String> {
        ROWS.iter().enumerate().find_map(|(row, places)| {
            let at = places.iter().position(|p| *p == place)?;
            self.levels()[level][row]
                .chars()
                .nth(at)
                .filter(|c| *c != ' ')
                .map(String::from)
        })
    }

    /// The press that types `c`: its key, Shift or AltGr held as the
    /// layout wants.
    pub fn typing(self, c: &str) -> Event {
        self.holding(Modifiers::empty(), c)
    }

    /// The same with `held` held too: with Shift, the key that types `c`
    /// alone types what Shift makes of it (`I` for `i`).
    pub fn holding(self, held: Modifiers, c: &str) -> Event {
        let (place, level) = self.find(c);
        let level = if level == ALONE && held.shift() {
            SHIFT
        } else {
            level
        };
        let held = if level == SHIFT {
            held | Modifiers::SHIFT
        } else {
            held
        };
        self.press(place, level, held)
    }

    /// The key at `place`, `held` held.
    pub fn at(self, place: Code, held: Modifiers) -> Event {
        let level = if held.shift() { SHIFT } else { ALONE };
        self.press(place, level, held)
    }

    /// Caps Lock on, the key of the letter `c`, `held` held: a capital,
    /// and the small letter again with Shift (xkb's ALPHABETIC types).
    pub fn locked(self, held: Modifiers, c: &str) -> Event {
        let (place, level) = self.find(c);
        assert_eq!(level, ALONE, "{c:?} is a key alone");
        let level = if held.shift() { ALONE } else { SHIFT };
        self.press(place, level, held)
    }

    fn press(self, place: Code, level: usize, held: Modifiers) -> Event {
        let alone = self.typed(place, ALONE);
        let typed = self.typed(place, level);
        let key = |c: &Option<String>| match c {
            Some(c) => Key::Character(c.as_str().into()),
            None => Key::Unidentified,
        };
        Event::KeyPressed {
            key: key(&alone),
            modified_key: key(&typed),
            physical_key: Physical::Code(place),
            location: Location::Standard,
            modifiers: held,
            text: typed.and_then(|c| text(&c, held)).map(Into::into),
            repeat: false,
        }
    }
}

/// The text a press that types `typed` carries, `held` held.
fn text(typed: &str, held: Modifiers) -> Option<String> {
    let mut chars = typed.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if held.control() => with_ctrl(c).map(String::from),
        _ => Some(typed.to_owned()),
    }
}

/// What xkb makes of the character `c` typed with Ctrl held
/// (`xkb_state_key_get_utf8`, as winit asks it): a control character of
/// an ASCII letter, of `@ [ \ ] ^ _` and the like, of the space, of `3`…`8`
/// and of `/`; nothing of `2` (NUL); `c` itself of any other, `,` `;` `1`
/// `&` `é` among them. Checked against libxkbcommon 1.13 for `fr` and `us`.
fn with_ctrl(c: char) -> Option<char> {
    Some(match c {
        '@'..='~' | ' ' => char::from(c as u8 & 0x1f),
        '2' => return None,
        '3'..='7' => char::from(c as u8 - b'3' + 0x1b),
        '8' => '\u{7f}',
        '/' => '\u{1f}',
        _ => c,
    })
}

/// A named key, the same at every level: Enter, Tab, an arrow, Escape; a
/// modifier on its way (AltGr before `#`), which `modifiers` does not
/// hold yet.
pub fn named(named: Named, held: Modifiers) -> Event {
    pressed(
        Key::Named(named),
        Key::Named(named),
        Physical::Unidentified(NativeCode::Unidentified),
        held,
    )
}

/// The numeric keypad's `digit`: it types the digit with Num Lock on;
/// alone, its place is an arrow's, Home's, End's or a page key's, and
/// that is the key named first with the lock on too.
pub fn keypad(digit: u8, num_lock: bool, held: Modifiers) -> Event {
    let (place, alone) = match digit {
        1 => (Code::Numpad1, Named::End),
        2 => (Code::Numpad2, Named::ArrowDown),
        3 => (Code::Numpad3, Named::PageDown),
        4 => (Code::Numpad4, Named::ArrowLeft),
        6 => (Code::Numpad6, Named::ArrowRight),
        7 => (Code::Numpad7, Named::Home),
        8 => (Code::Numpad8, Named::ArrowUp),
        9 => (Code::Numpad9, Named::PageUp),
        _ => panic!("no keypad key {digit} here"),
    };
    let typed = if num_lock {
        Key::Character(digit.to_string().as_str().into())
    } else {
        Key::Named(alone)
    };
    let mut event = pressed(Key::Named(alone), typed, Physical::Code(place), held);
    if let Event::KeyPressed { location, .. } = &mut event {
        *location = Location::Numpad;
    }
    event
}

/// A press that no layout here gives: `alone` what its place types with
/// nothing held, `typed` what it types now.
pub fn pressed(alone: Key, typed: Key, place: Physical, held: Modifiers) -> Event {
    let text = match &typed {
        Key::Character(c) => text(c.as_str(), held),
        _ => None,
    };
    Event::KeyPressed {
        key: alone,
        modified_key: typed,
        physical_key: place,
        location: Location::Standard,
        modifiers: held,
        text: text.map(Into::into),
        repeat: false,
    }
}
