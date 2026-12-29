//! What a client asks, by domain: each domain's enum in its own file, so
//! that a request added to one touches no other.
//!
//! On the wire a request is one object tagged `req`, whatever its domain:
//! [`Request`] reads the tag, finds the domain that knows it, and lets
//! that domain read the line (tests/wire.rs pins every line).

mod accounts;
mod drafts;
mod gestures;
mod reading;
mod settings;
mod window;

use std::sync::LazyLock;

use serde::de::{self, DeserializeOwned};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

pub use accounts::{AccountRequest, AddAccount, AppPassword, CopyAction};
pub use drafts::DraftRequest;
pub use gestures::GestureRequest;
pub use reading::ReadingRequest;
pub use settings::SettingsRequest;
pub use window::WindowRequest;

/// What a client asks: a request of one domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Request {
    Reading(ReadingRequest),
    Gesture(GestureRequest),
    Draft(DraftRequest),
    Account(AccountRequest),
    Settings(SettingsRequest),
    Window(WindowRequest),
}

/// A domain, by the requests it knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Domain {
    Reading,
    Gesture,
    Draft,
    Account,
    Settings,
    Window,
}

impl Domain {
    const ALL: [Domain; 6] = [
        Domain::Reading,
        Domain::Gesture,
        Domain::Draft,
        Domain::Account,
        Domain::Settings,
        Domain::Window,
    ];

    /// Its requests' names, as serde reads them.
    fn names(self) -> &'static [&'static str] {
        fn of<T: DeserializeOwned>() -> &'static [&'static str] {
            crate::names::variants::<T>("req")
        }
        static NAMES: LazyLock<[&[&str]; 6]> = LazyLock::new(|| {
            [
                of::<ReadingRequest>(),
                of::<GestureRequest>(),
                of::<DraftRequest>(),
                of::<AccountRequest>(),
                of::<SettingsRequest>(),
                of::<WindowRequest>(),
            ]
        });
        NAMES.get(self as usize).copied().unwrap_or_default()
    }

    /// The domain that knows the request `name`.
    fn of(name: &str) -> Option<Domain> {
        Domain::ALL
            .into_iter()
            .find(|domain| domain.names().contains(&name))
    }
}

impl Request {
    /// Whether `name` is a request this program knows: every domain's
    /// variants' names, as serde reads them.
    pub(crate) fn known(name: &str) -> bool {
        Domain::of(name).is_some()
    }

    /// Every request's name, domain after domain.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static [&'static str]> {
        Domain::ALL.into_iter().map(Domain::names).collect()
    }
}

impl<'de> Deserialize<'de> for Request {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fn read<T: DeserializeOwned, E: de::Error>(line: Map<String, Value>) -> Result<T, E> {
            serde_json::from_value(Value::Object(line)).map_err(E::custom)
        }
        let line = Map::<String, Value>::deserialize(deserializer)?;
        let name = line.get("req").and_then(Value::as_str).unwrap_or("");
        let Some(domain) = Domain::of(name) else {
            return Err(de::Error::custom(format_args!("unknown variant `{name}`")));
        };
        match domain {
            Domain::Reading => read(line).map(Request::Reading),
            Domain::Gesture => read(line).map(Request::Gesture),
            Domain::Draft => read(line).map(Request::Draft),
            Domain::Account => read(line).map(Request::Account),
            Domain::Settings => read(line).map(Request::Settings),
            Domain::Window => read(line).map(Request::Window),
        }
    }
}
