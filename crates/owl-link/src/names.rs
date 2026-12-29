//! The names of an internally tagged enum's variants, as serde reads them:
//! asked of serde itself, so a variant added to one of [`Request`]'s
//! domains or to [`Event`] is known at once, under the name its
//! `rename_all` gives, with no list kept by hand.
//!
//! How: the enum is read from an object whose tag names no variant, and
//! serde's refusal, `unknown_variant`, carries every name it knows.
//!
//! [`Request`]: crate::Request
//! [`Event`]: crate::Event

use std::fmt;

use serde::de::{self, Deserialize, DeserializeSeed, Deserializer, MapAccess, Visitor};

/// The names of `T`'s variants, an enum tagged by `tag`; empty when `T` is
/// not one.
pub(crate) fn variants<T: for<'de> Deserialize<'de>>(tag: &'static str) -> &'static [&'static str] {
    match T::deserialize(Tagged { tag }) {
        Err(Refused(Some(names))) => names,
        _ => &[],
    }
}

/// No variant has this name: serde's internals never start with a NUL.
const NO_VARIANT: &str = "\0";

/// Serde's refusal, with the variants it expected when it said them.
#[derive(Debug)]
struct Refused(Option<&'static [&'static str]>);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("refused")
    }
}

impl std::error::Error for Refused {}

impl de::Error for Refused {
    fn custom<M: fmt::Display>(_: M) -> Self {
        Refused(None)
    }

    fn unknown_variant(_: &str, expected: &'static [&'static str]) -> Self {
        Refused(Some(expected))
    }
}

/// An object whose one key is the tag, its value no variant's name.
struct Tagged {
    tag: &'static str,
}

impl<'de> Deserializer<'de> for Tagged {
    type Error = Refused;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_map(TagOnly {
            tag: Some(self.tag),
        })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map struct enum
        identifier ignored_any
    }
}

struct TagOnly {
    tag: Option<&'static str>,
}

impl<'de> MapAccess<'de> for TagOnly {
    type Error = Refused;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Refused> {
        match self.tag.take() {
            Some(tag) => seed.deserialize(Name(tag)).map(Some),
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Refused> {
        seed.deserialize(Name(NO_VARIANT))
    }
}

/// A string: the tag as a key, or its value.
struct Name(&'static str);

impl<'de> Deserializer<'de> for Name {
    type Error = Refused;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_borrowed_str(self.0)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map struct enum
        identifier ignored_any
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::variants;
    use crate::{Event, Request};

    /// Each name read is one serde knows, and none other is.
    fn each_known<T: DeserializeOwned + std::fmt::Debug>(tag: &str, names: &[&str]) {
        let unknown = |name: &str| {
            serde_json::from_value::<T>(json!({ tag: name }))
                .is_err_and(|e| e.to_string().contains("unknown variant"))
        };
        for name in names {
            assert!(!unknown(name), "{name}");
        }
        assert!(unknown("nope"));
    }

    #[test]
    fn every_request_and_event_is_named_as_on_the_wire() {
        let domains = Request::names();
        let requests: Vec<&str> = domains.concat();
        assert!(requests.len() > 30, "{requests:?}");
        for name in ["status", "add_account", "set_apart_list", "damaged"] {
            assert!(requests.contains(&name), "{name}");
        }
        // One domain a name: the tag alone says which reads the line.
        let distinct: BTreeSet<&str> = requests.iter().copied().collect();
        assert_eq!(distinct.len(), requests.len(), "{requests:?}");
        assert!(domains.iter().all(|names| !names.is_empty()));
        each_known::<Request>("req", &requests);

        let events = variants::<Event>("event");
        assert_eq!(
            events,
            [
                "changed",
                "sync",
                "show",
                "close",
                "accounts",
                "desktop_accounts",
                "survey",
                "gesture",
                "draft",
                "outbox",
                "upgrading"
            ]
        );
        each_known::<Event>("event", events);
    }

    /// Every request has its line in the wire format's pin
    /// (tests/wire.rs), and that file names no other.
    #[test]
    fn every_request_is_pinned_on_the_wire() {
        let pinned: BTreeSet<String> = include_str!("../tests/fixtures/requests.jsonl")
            .lines()
            .filter_map(|line| {
                let line: serde_json::Value = serde_json::from_str(line).ok()?;
                Some(line.get("req")?.as_str()?.to_owned())
            })
            .collect();
        let known: BTreeSet<String> = Request::names()
            .concat()
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(pinned, known);
    }
}
