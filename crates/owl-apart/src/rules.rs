//! `rules.toml`, read into rules the check runs: every word folded once,
//! each kind's data checked.

use std::fmt;

use serde::Deserialize;

use crate::check::Reason;
use crate::fold::fold;

/// The rules, built into the program.
const RULES: &str = include_str!("../rules.toml");

/// The set-apart rules, at a version.
#[derive(Debug, Clone)]
pub struct Rules {
    pub(crate) version: u32,
    pub(crate) rules: Vec<Rule>,
}

#[derive(Debug, Clone)]
pub(crate) struct Rule {
    pub(crate) id: String,
    pub(crate) reason: Reason,
    pub(crate) sources: Vec<Source>,
    pub(crate) test: Test,
}

/// Where a rule looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Source {
    Subject,
    /// The visible and the hidden text, and each attachment's text.
    Text,
    AttachmentNames,
}

#[derive(Debug, Clone)]
pub(crate) enum Test {
    KeywordThenToken {
        keywords: Vec<String>,
        within: usize,
        separators: Vec<String>,
        min: usize,
        max: usize,
        /// Digits in groups split by single spaces make one token.
        digit_groups: bool,
    },
    Phrase {
        phrases: Vec<String>,
        not_followed_by: Vec<String>,
    },
    Line {
        all: Vec<String>,
    },
    TokenShape {
        shapes: Vec<Shape>,
    },
    FileName {
        extensions: Vec<String>,
        names: Vec<String>,
    },
    Marker {
        markers: Vec<String>,
        footers: Vec<String>,
    },
    ContentType {
        types: Vec<String>,
        except_params: Vec<String>,
    },
    Parsing,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shape {
    pub(crate) prefix: String,
    pub(crate) tail: usize,
}

/// `rules.toml` could not be read: a mistake in the file, which its tests
/// catch before it ships.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesError(String);

impl fmt::Display for RulesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "rules.toml: {}", self.0)
    }
}

impl std::error::Error for RulesError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    rule: Vec<RawRule>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    KeywordThenToken,
    Phrase,
    Line,
    TokenShape,
    FileName,
    Marker,
    ContentType,
    Parsing,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawRule {
    id: String,
    reason: Reason,
    kind: Kind,
    #[serde(rename = "in", default)]
    sources: Vec<Source>,
    #[serde(default)]
    keywords: Vec<String>,
    within: Option<usize>,
    #[serde(default)]
    separators: Vec<String>,
    token: Option<TokenLength>,
    #[serde(default)]
    phrases: Vec<String>,
    #[serde(default)]
    not_followed_by: Vec<String>,
    #[serde(default)]
    all: Vec<String>,
    #[serde(default)]
    shapes: Vec<Shape>,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
    #[serde(default)]
    markers: Vec<String>,
    #[serde(default)]
    footers: Vec<String>,
    #[serde(default)]
    types: Vec<String>,
    #[serde(default)]
    except_params: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct TokenLength {
    min: usize,
    max: usize,
    #[serde(default)]
    digit_groups: bool,
}

impl Rules {
    /// The rules this program was built with.
    pub fn builtin() -> Result<Rules, RulesError> {
        Rules::from_toml(RULES)
    }

    fn from_toml(text: &str) -> Result<Rules, RulesError> {
        let file: File = toml::from_str(text).map_err(|e| RulesError(e.to_string()))?;
        let mut rules = Vec::with_capacity(file.rule.len());
        for raw in file.rule {
            if rules.iter().any(|r: &Rule| r.id == raw.id) {
                return Err(RulesError(format!("two rules are named {}", raw.id)));
            }
            rules.push(rule(raw)?);
        }
        Ok(Rules {
            version: file.version,
            rules,
        })
    }

    /// The rules' version: a message checked under another is checked
    /// again.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Each rule's name and the reason it gives.
    pub fn ids(&self) -> impl Iterator<Item = (&str, Reason)> {
        self.rules.iter().map(|r| (r.id.as_str(), r.reason))
    }
}

fn rule(raw: RawRule) -> Result<Rule, RulesError> {
    let id = raw.id;
    let needs = |what: &str| RulesError(format!("rule {id} needs {what}"));
    let folded = |words: Vec<String>| words.iter().map(|w| fold(w)).collect::<Vec<_>>();
    let needs_sources = !matches!(raw.kind, Kind::ContentType | Kind::Parsing);
    if needs_sources == raw.sources.is_empty() {
        return Err(needs(if needs_sources {
            "`in`"
        } else {
            "no `in`: it reads no text"
        }));
    }
    let test = match raw.kind {
        Kind::KeywordThenToken => {
            let token = raw.token.ok_or_else(|| needs("`token`"))?;
            if raw.keywords.is_empty() || raw.separators.is_empty() || token.min > token.max {
                return Err(needs("keywords, separators and a token length"));
            }
            Test::KeywordThenToken {
                keywords: folded(raw.keywords),
                within: raw.within.ok_or_else(|| needs("`within`"))?,
                // A line break is a separator as it is: folding keeps it.
                separators: folded(raw.separators),
                min: token.min,
                max: token.max,
                digit_groups: token.digit_groups,
            }
        }
        Kind::Phrase if !raw.phrases.is_empty() => Test::Phrase {
            phrases: folded(raw.phrases),
            not_followed_by: folded(raw.not_followed_by),
        },
        Kind::Line if !raw.all.is_empty() => Test::Line {
            all: folded(raw.all),
        },
        Kind::TokenShape if !raw.shapes.is_empty() => Test::TokenShape {
            shapes: raw
                .shapes
                .into_iter()
                .map(|s| Shape {
                    prefix: fold(&s.prefix),
                    tail: s.tail,
                })
                .collect(),
        },
        Kind::FileName if !(raw.extensions.is_empty() && raw.names.is_empty()) => Test::FileName {
            extensions: folded(raw.extensions),
            names: folded(raw.names),
        },
        Kind::Marker if !raw.markers.is_empty() => Test::Marker {
            markers: folded(raw.markers),
            footers: folded(raw.footers),
        },
        Kind::ContentType if !raw.types.is_empty() => Test::ContentType {
            types: folded(raw.types),
            except_params: folded(raw.except_params),
        },
        Kind::Parsing => Test::Parsing,
        _ => return Err(needs("its kind's words")),
    };
    Ok(Rule {
        id,
        reason: raw.reason,
        sources: raw.sources,
        test,
    })
}

#[cfg(test)]
mod tests {
    use super::Rules;

    #[test]
    fn a_rule_without_its_words_is_refused() {
        let file = "version = 1\n[[rule]]\nid = \"x\"\nreason = \"secret\"\nkind = \"phrase\"\nin = [\"text\"]\n";
        let error = Rules::from_toml(file).unwrap_err();
        assert_eq!(
            error.to_string(),
            "rules.toml: rule x needs its kind's words"
        );
    }
}
