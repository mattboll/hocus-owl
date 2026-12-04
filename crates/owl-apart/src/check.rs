//! A message's verdict: which rules it trips, and so which reasons set it
//! apart.

use std::ops::Range;

use owl_types::apart;
use serde::Deserialize;

use crate::fold::fold;
use crate::rules::{Rule, Rules, Shape, Source, Test};

/// Why a message is set apart, as far as its content says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// A password, a code or a key.
    Secret,
    /// A confidentiality marker.
    Confidential,
    /// What could not be checked.
    Unsure,
}

impl Reason {
    fn bit(self) -> u8 {
        match self {
            Reason::Secret => apart::SECRET,
            Reason::Confidential => apart::CONFIDENTIAL,
            Reason::Unsure => apart::UNSURE,
        }
    }
}

/// Reasons as bits, as the store keeps them (`messages.apart`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Reasons(u8);

impl Reasons {
    pub fn bits(self) -> u8 {
        self.0
    }

    /// The bits the store kept; unknown ones are kept as they are.
    pub fn from_bits(bits: u8) -> Reasons {
        Reasons(bits)
    }

    pub fn contains(self, reason: Reason) -> bool {
        self.0 & reason.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn union(self, other: Reasons) -> Reasons {
        Reasons(self.0 | other.0)
    }
}

/// What the check reads of a message, after `owl-mime` parsed it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Message<'a> {
    pub subject: &'a str,
    /// What the user sees.
    pub visible_text: &'a str,
    /// What the sender hid from the user (CONT-18): checked as well.
    pub hidden_text: &'a str,
    pub attachment_names: &'a [&'a str],
    /// Every MIME part's `Content-Type`, as written.
    pub content_types: &'a [&'a str],
    pub parsing: Parsing,
}

/// How far the message could be read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Parsing {
    #[default]
    Whole,
    /// Read, but some of its text is damaged.
    Damaged,
    /// Not read.
    Failed,
}

/// The reasons a message trips, and the rules that gave them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    pub reasons: Reasons,
    /// The tripped rules' ids, in the file's order.
    pub rules: Vec<String>,
}

impl Verdict {
    fn trip(&mut self, rule: &Rule) {
        if !self.rules.contains(&rule.id) {
            self.reasons = self.reasons.union(Reasons(rule.reason.bit()));
            self.rules.push(rule.id.clone());
        }
    }

    /// Both verdicts' reasons and rules: a message and its attachments'
    /// texts.
    pub fn merge(mut self, other: Verdict) -> Verdict {
        self.reasons = self.reasons.union(other.reasons);
        for id in other.rules {
            if !self.rules.contains(&id) {
                self.rules.push(id);
            }
        }
        self
    }
}

impl Rules {
    /// A message's verdict, from its subject, texts, attachments' names
    /// and structure. Each attachment's text is checked as it arrives,
    /// with [`Rules::check_attachment_text`].
    pub fn check(&self, message: &Message<'_>) -> Verdict {
        self.check_folded(message, &fold(message.visible_text))
    }

    /// [`Rules::check`], with the visible text already folded by
    /// [`fold`]: a writer that folds it for its index too folds it once.
    pub fn check_folded(&self, message: &Message<'_>, visible_folded: &str) -> Verdict {
        let subject = fold(message.subject);
        let hidden = fold(message.hidden_text);
        let texts = [visible_folded, hidden.as_str()];
        let names: Vec<String> = message.attachment_names.iter().map(|n| fold(n)).collect();
        let mut verdict = Verdict::default();
        for rule in &self.rules {
            let tripped = match &rule.test {
                Test::ContentType {
                    types,
                    except_params,
                } => message
                    .content_types
                    .iter()
                    .any(|t| content_type_trips(t, types, except_params)),
                Test::Parsing => message.parsing != Parsing::Whole,
                test => {
                    (rule.sources.contains(&Source::Subject) && on_subject(test, &subject))
                        || (rule.sources.contains(&Source::Text)
                            && texts.iter().any(|t| on_text(test, t)))
                        || (rule.sources.contains(&Source::AttachmentNames)
                            && names.iter().any(|n| on_name(test, n)))
                }
            };
            if tripped {
                verdict.trip(rule);
            }
        }
        verdict
    }

    /// An attachment's extracted text, checked as a message's text is.
    pub fn check_attachment_text(&self, text: &str) -> Verdict {
        let text = fold(text);
        let mut verdict = Verdict::default();
        for rule in &self.rules {
            if rule.sources.contains(&Source::Text) && on_text(&rule.test, &text) {
                verdict.trip(rule);
            }
        }
        verdict
    }
}

/// A subject, or an attachment's name: a marker anywhere counts.
fn on_subject(test: &Test, subject: &str) -> bool {
    match test {
        Test::Marker { markers, .. } => markers.iter().any(|m| found(subject, m).next().is_some()),
        test => on_text(test, subject),
    }
}

fn on_name(test: &Test, name: &str) -> bool {
    match test {
        Test::FileName { extensions, names } => {
            let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
            names.iter().any(|n| base == n)
                || extensions
                    .iter()
                    .any(|e| base.len() > e.len() && base.ends_with(e.as_str()))
        }
        test => on_subject(test, name),
    }
}

fn on_text(test: &Test, text: &str) -> bool {
    match test {
        Test::KeywordThenToken {
            keywords,
            within,
            separators,
            min,
            max,
            digit_groups,
        } => keywords.iter().any(|keyword| {
            found(text, keyword).any(|(_, end)| {
                let window = end
                    + text[end..]
                        .char_indices()
                        .nth(*within)
                        .map_or(text.len() - end, |(i, _)| i);
                separators.iter().any(|separator| {
                    found(&text[end..], separator)
                        .map(|(s, e)| (end + s, end + e))
                        .take_while(|(s, _)| *s <= window)
                        .any(|(_, after)| {
                            token_after(text, after, *min, *max)
                                || (*digit_groups
                                    && (*min..=*max).contains(&grouped_digits(text, after)))
                        })
                })
            })
        }),
        Test::Phrase {
            phrases,
            not_followed_by,
        } => phrases.iter().any(|phrase| {
            found(text, phrase).any(|(_, end)| {
                let next = text[end..].trim_start_matches(' ');
                !not_followed_by
                    .iter()
                    .any(|word| next.starts_with(word.as_str()) && bounded_end(next, word.len()))
            })
        }),
        Test::Line { all } => text
            .lines()
            .any(|line| all.iter().all(|part| line.contains(part.as_str()))),
        Test::TokenShape { shapes } => shapes.iter().any(|shape| token_shape(text, shape)),
        Test::Marker { markers, footers } => marker_in_text(text, markers, footers),
        Test::FileName { .. } | Test::ContentType { .. } | Test::Parsing => false,
    }
}

/// A token of `min` to `max` characters right after `from`, holding a
/// digit or a symbol, once its quotes and the sentence's punctuation are
/// left out.
fn token_after(text: &str, from: usize, min: usize, max: usize) -> bool {
    // French quotes stand apart: `« Panda-2026 »`.
    let rest =
        text[from..].trim_start_matches(|c: char| c.is_whitespace() || "\"'«“(<[".contains(c));
    let token = rest.split_whitespace().next().unwrap_or("");
    let token = token.trim_end_matches(|c: char| ".,;:!?)]}>\"'»”".contains(c));
    let length = token.chars().count();
    (min..=max).contains(&length)
        && token
            .chars()
            .any(|c| c.is_ascii_digit() || !c.is_alphanumeric())
}

/// The digits right after `from`, in groups split by single spaces
/// (`482 913`): a code written to be read aloud. A group running into a
/// letter (`3e etage`) is no part of it.
fn grouped_digits(text: &str, from: usize) -> usize {
    let rest =
        text[from..].trim_start_matches(|c: char| c.is_whitespace() || "\"'«“(<[".contains(c));
    let mut chars = rest.chars().peekable();
    let mut digits = 0;
    loop {
        let mut group = 0;
        while chars.next_if(char::is_ascii_digit).is_some() {
            group += 1;
        }
        match chars.peek() {
            Some(c) if c.is_alphanumeric() => return digits,
            _ => digits += group,
        }
        if group == 0 || chars.next_if_eq(&' ').is_none() {
            return digits;
        }
    }
}

/// A prefix at a word's start, then enough token characters holding a
/// digit.
fn token_shape(text: &str, shape: &Shape) -> bool {
    text.match_indices(shape.prefix.as_str()).any(|(start, _)| {
        let before_ok = text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let tail: Vec<char> = text[start + shape.prefix.len()..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        before_ok && tail.len() >= shape.tail && tail.iter().any(char::is_ascii_digit)
    })
}

/// A marker alone on its line (with other markers at most) or in the first
/// sentence, outside a paragraph that reads as a legal footer.
fn marker_in_text(text: &str, markers: &[String], footers: &[String]) -> bool {
    let paragraphs = paragraphs(text);
    let not_a_footer = |at: usize| {
        let paragraph = paragraphs
            .iter()
            .find(|p| p.contains(&at))
            .map_or("", |p| &text[p.clone()]);
        !footers.iter().any(|f| found(paragraph, f).next().is_some())
    };
    let mut offset = 0;
    for line in text.split('\n') {
        let mut segments = line
            .split(|c: char| !(c.is_alphanumeric() || c == ' ' || c == '\''))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .peekable();
        if segments.peek().is_some()
            && segments.all(|s| markers.iter().any(|m| m == s))
            && not_a_footer(offset)
        {
            return true;
        }
        offset += line.len() + 1;
    }
    let first = first_sentence(text);
    markers.iter().any(|marker| {
        found(&text[first.clone()], marker).any(|(start, _)| not_a_footer(first.start + start))
    })
}

/// From the text's start to the first `.`, `!` or `?` before a space, or
/// to the first blank line.
fn first_sentence(text: &str) -> Range<usize> {
    let start = text.len() - text.trim_start().len();
    let mut chars = text[start..].char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|&(_, n)| n);
        let ends = match c {
            '.' | '!' | '?' => next.is_none_or(char::is_whitespace),
            '\n' => next == Some('\n'),
            _ => false,
        };
        if ends {
            return start..start + i + c.len_utf8();
        }
    }
    start..text.len()
}

/// Runs of lines between blank lines (folded text has no line holding
/// only spaces).
fn paragraphs(text: &str) -> Vec<Range<usize>> {
    let mut paragraphs = Vec::new();
    let mut start = 0;
    for (i, _) in text.match_indices("\n\n") {
        if i > start {
            paragraphs.push(start..i);
        }
        start = i + 1;
    }
    if start < text.len() {
        paragraphs.push(start..text.len());
    }
    paragraphs
}

/// Where `needle` stands as words of its own: no letter or digit runs on
/// before it or after it.
fn found<'t>(text: &'t str, needle: &'t str) -> impl Iterator<Item = (usize, usize)> + 't {
    text.match_indices(needle).filter_map(move |(start, _)| {
        let end = start + needle.len();
        let starts_word = needle.starts_with(char::is_alphanumeric);
        let before_ok = !starts_word
            || text[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
        (before_ok && bounded_end(&text[start..], needle.len())).then_some((start, end))
    })
}

/// No letter or digit runs on after the first `len` bytes of `text`, when
/// they end in one.
fn bounded_end(text: &str, len: usize) -> bool {
    !text[..len].ends_with(char::is_alphanumeric)
        || text[len..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric())
}

/// A `Content-Type` of one of `types`, unless a parameter says it is only
/// signed.
fn content_type_trips(content_type: &str, types: &[String], except_params: &[String]) -> bool {
    let lower = content_type.to_lowercase();
    let mut fields = lower.split(';');
    let kind = fields.next().unwrap_or("").trim();
    if !types.iter().any(|t| t == kind) {
        return false;
    }
    let params: Vec<String> = fields
        .map(|p| {
            p.chars()
                .filter(|c| !c.is_whitespace() && *c != '"')
                .collect()
        })
        .collect();
    !except_params.iter().any(|e| params.contains(e))
}
