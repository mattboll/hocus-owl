//! The composer's spell-check (gmail-misses.md section 5): the system's
//! French and English dictionaries, loaded once per process off the event
//! loop; the text's words checked on a blocking task 400 ms after the last
//! keystroke, never on its path (#188's lesson); the red wavy lines drawn
//! by the underlines' canvas from the verdicts; the suggestions' menu; the
//! "abc" switch, for this mail. Spelling is the window's: the draft's
//! bytes never hold a mark.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use iced::{Rectangle, Task};
use owl_spell::Speller;

use super::{Draft, Msg, rich};

/// The idle time after which the text is checked, the word being typed
/// with it.
pub const IDLE: Duration = Duration::from_millis(400);

/// The dictionaries, once loaded, with the user's words.
static SPELLER: RwLock<Option<Speller>> = RwLock::new(None);
/// The user's words, as the background process last said them.
static OWN: RwLock<Vec<String>> = RwLock::new(Vec::new());
/// Bumped when the user's words change: a check made before is stale.
static OWN_VERSION: AtomicU64 = AtomicU64::new(0);
static LOADING: AtomicBool = AtomicBool::new(false);

/// The dictionaries loaded, when they are.
pub fn speller() -> Option<Speller> {
    SPELLER.read().ok()?.clone()
}

/// `speller` is the window's from now on (tests: their own dictionaries).
pub fn install(mut speller: Speller) {
    if let Ok(own) = OWN.read() {
        speller.set_own(&own);
    }
    if let Ok(mut s) = SPELLER.write() {
        *s = Some(speller);
    }
}

/// The user's words, the whole list, as the `accounts` event says them:
/// whether they changed.
pub fn set_own(words: &[String]) -> bool {
    let Ok(mut own) = OWN.write() else {
        return false;
    };
    if own.as_slice() == words {
        return false;
    }
    *own = words.to_vec();
    OWN_VERSION.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut s) = SPELLER.write()
        && let Some(s) = s.as_mut()
    {
        s.set_own(words);
    }
    true
}

/// A word added here, before the background process says it.
fn add_own(word: &str) {
    let words = OWN.read().map(|own| {
        let mut words = own.clone();
        if !words.iter().any(|w| w == word) {
            words.push(word.to_owned());
        }
        words
    });
    if let Ok(words) = words {
        set_own(&words);
    }
}

/// The dictionaries, read off the event loop the first time a composer
/// opens; [`Msg::SpellReady`] once they are.
pub fn load() -> Task<Msg> {
    if speller().is_some() || LOADING.swap(true, Ordering::Relaxed) {
        return Task::none();
    }
    Task::perform(
        async {
            let loaded =
                tokio::task::spawn_blocking(|| Speller::load(&owl_spell::system_dirs())).await;
            match loaded {
                Ok(speller) => {
                    if speller.langs().len() < owl_spell::Lang::ALL.len() {
                        tracing::info!(langs = ?speller.langs(), "a dictionary is not installed");
                    }
                    install(speller);
                }
                Err(e) => tracing::warn!(error = %e, "the dictionaries did not load"),
            }
            LOADING.store(false, Ordering::Relaxed);
        },
        |()| Msg::SpellReady,
    )
}

/// The suggestions' menu, open on a misspelt word.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub line: usize,
    pub range: Range<usize>,
    pub word: String,
    /// The word's box in the editor, its padding taken off.
    pub at: Rectangle,
    /// `None` while they are found.
    pub suggestions: Option<Vec<String>>,
    /// The row ↑ ↓ stand on: a suggestion, or the last, "Ajouter au
    /// dictionnaire".
    pub row: usize,
}

impl Menu {
    fn rows(&self) -> usize {
        self.suggestions.as_ref().map_or(0, Vec::len) + 1
    }
}

/// A draft's spell-check.
#[derive(Debug, Default)]
pub struct Spell {
    /// "abc" pressed: no check for this mail.
    pub off: bool,
    /// Each word of the text checked, right or not.
    pub verdicts: Arc<HashMap<String, bool>>,
    /// Bumped when the words found misspelt change.
    pub version: u64,
    /// Some word is misspelt.
    pub any: bool,
    /// The text's edits, counted: a check due after the idle time goes
    /// only if none came since.
    pub edits: u64,
    /// The caret at the last keystroke: the word there is being typed.
    pub typing: Option<(usize, usize)>,
    /// A check is running.
    checking: bool,
    /// The idle time came while it ran: another follows it.
    again: bool,
    pub menu: Option<Menu>,
}

impl Spell {
    /// What the underlines draw from; `None` when off.
    pub fn spelt(&self) -> Option<rich::under::Spelt<'_>> {
        (!self.off).then_some(rich::under::Spelt {
            verdicts: &self.verdicts,
            version: self.version,
            any: self.any,
            edits: self.edits,
            typing: self.typing,
        })
    }

    /// New verdicts: the underlines follow only when what is misspelt
    /// changed.
    fn take(&mut self, verdicts: Arc<HashMap<String, bool>>) {
        let wrong = |v: &HashMap<String, bool>| {
            let mut w: Vec<&String> = v.iter().filter(|(_, ok)| !**ok).map(|(w, _)| w).collect();
            w.sort();
            w.into_iter().cloned().collect::<Vec<String>>()
        };
        if wrong(&verdicts) != wrong(&self.verdicts) {
            self.version += 1;
        }
        self.any = verdicts.values().any(|ok| !ok);
        self.verdicts = verdicts;
    }
}

/// Each word of `lines` that is checked, right or not; `known`'s
/// verdicts kept, the others asked of the dictionaries.
fn check(
    speller: &Speller,
    lines: &[String],
    quoted: &[bool],
    known: &HashMap<String, bool>,
) -> HashMap<String, bool> {
    let mut out = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        if quoted.get(i).copied().unwrap_or(false) {
            continue;
        }
        for r in owl_spell::words(line) {
            let Some(w) = line.get(r) else { continue };
            if out.contains_key(w) {
                continue;
            }
            let right = known.get(w).copied().unwrap_or_else(|| speller.right(w));
            out.insert(w.to_owned(), right);
        }
    }
    out
}

impl Draft {
    /// A change of the text: the check waits for the idle time.
    pub(super) fn spell_edited(&mut self) -> Task<Msg> {
        self.spell.edits += 1;
        let at = self.content.cursor().position;
        self.spell.typing = Some((at.line, at.column));
        self.spell.menu = None;
        let (id, edits) = (self.id.0, self.spell.edits);
        Task::perform(tokio::time::sleep(IDLE), move |()| Msg::SpellDue {
            draft: id,
            edits,
        })
    }

    /// The whole text checked now, on a blocking task; `fresh` forgets
    /// the verdicts known (the user's words changed).
    pub(super) fn spell_check(&mut self, fresh: bool) -> Task<Msg> {
        if self.spell.off {
            return Task::none();
        }
        let Some(speller) = speller() else {
            return load();
        };
        if self.spell.checking && !fresh {
            self.spell.again = true;
            return Task::none();
        }
        self.spell.checking = true;
        let lines: Vec<String> = self.content.lines().map(|l| l.text.into_owned()).collect();
        let quoted: Vec<bool> = if self.rich.plain {
            Vec::new()
        } else {
            self.rich
                .formats
                .lines
                .iter()
                .map(|l| l.kind == owl_compose::rich::Kind::Quote)
                .collect()
        };
        let known = if fresh {
            Arc::default()
        } else {
            self.spell.verdicts.clone()
        };
        let own = OWN_VERSION.load(Ordering::Relaxed);
        let id = self.id.0;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || check(&speller, &lines, &quoted, &known))
                    .await
                    .ok()
            },
            move |verdicts| Msg::Spelt {
                draft: id,
                own,
                verdicts: verdicts.map(Arc::new),
            },
        )
    }

    /// The spell-check's messages.
    pub(super) fn on_spell(
        &mut self,
        msg: Msg,
        client: Option<Arc<owl_link::Client>>,
    ) -> Task<Msg> {
        match msg {
            Msg::SpellReady => self.spell_check(false),
            Msg::SpellAgain => self.spell_check(true),
            Msg::SpellDue { draft, edits } if draft == self.id.0 && edits == self.spell.edits => {
                // Idle: the word being typed is checked with the rest.
                self.spell.typing = None;
                self.spell_check(false)
            }
            Msg::Spelt {
                draft,
                own,
                verdicts,
            } if draft == self.id.0 => {
                self.spell.checking = false;
                let Some(verdicts) = verdicts else {
                    return Task::none();
                };
                if own != OWN_VERSION.load(Ordering::Relaxed) {
                    // The user's words changed meanwhile: again.
                    return self.spell_check(true);
                }
                self.spell.take(verdicts);
                if std::mem::take(&mut self.spell.again) {
                    return self.spell_check(false);
                }
                Task::none()
            }
            Msg::SpellSwitch => {
                self.spell.off = !self.spell.off;
                self.spell.menu = None;
                if self.spell.off {
                    Task::none()
                } else {
                    self.spell_check(false)
                }
            }
            Msg::SpellAt(p) => {
                let found = self
                    .rich
                    .under
                    .borrow()
                    .word_at(p, super::view::line_height());
                match found {
                    Some((line, range, at)) => self.spell_open(line, range, at),
                    None => Task::none(),
                }
            }
            Msg::SpellKey => {
                let c = self.content.cursor().position;
                let found = self.rich.under.borrow().word_around(
                    c.line,
                    c.column,
                    super::view::line_height(),
                );
                match found {
                    Some((range, at)) => self.spell_open(c.line, range, at),
                    None => Task::none(),
                }
            }
            Msg::Suggested {
                draft,
                word,
                suggestions,
            } if draft == self.id.0 => {
                if let Some(menu) = &mut self.spell.menu
                    && menu.word == word
                {
                    menu.suggestions = Some(suggestions);
                }
                Task::none()
            }
            Msg::SpellStep { down } => {
                if let Some(menu) = &mut self.spell.menu {
                    let rows = menu.rows();
                    menu.row = if down {
                        (menu.row + 1) % rows
                    } else {
                        (menu.row + rows - 1) % rows
                    };
                }
                Task::none()
            }
            Msg::SpellPick(row) => self.spell_pick(row, client),
            Msg::SpellClose => {
                self.spell.menu = None;
                iced::widget::operation::focus(super::text_id())
            }
            _ => Task::none(),
        }
    }

    /// The menu open on `range` of `line`, its suggestions found on a
    /// blocking task, the paragraph's language first. The editor gives its
    /// focus to the menu's keys.
    fn spell_open(&mut self, line: usize, range: Range<usize>, at: Rectangle) -> Task<Msg> {
        let Some(text) = self.content.line(line).map(|l| l.text.into_owned()) else {
            return Task::none();
        };
        let Some(word) = text.get(range.clone()).map(str::to_owned) else {
            return Task::none();
        };
        self.spell.menu = Some(Menu {
            line,
            range,
            word: word.clone(),
            at,
            suggestions: None,
            row: 0,
        });
        let unfocus = iced::advanced::widget::operate(
            iced::advanced::widget::operation::focusable::unfocus(),
        );
        let Some(speller) = speller() else {
            return unfocus;
        };
        let id = self.id.0;
        let find = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let words: Vec<&str> = owl_spell::words(&text)
                        .into_iter()
                        .filter_map(|r| text.get(r))
                        .collect();
                    let first = speller.guess(words);
                    let suggestions = speller.suggest(&word, first);
                    (word, suggestions)
                })
                .await
                .ok()
            },
            move |found| match found {
                Some((word, suggestions)) => Msg::Suggested {
                    draft: id,
                    word,
                    suggestions,
                },
                None => Msg::Done,
            },
        );
        Task::batch([unfocus, find])
    }

    /// A row of the menu: a suggestion replaces the word, one step of
    /// Ctrl+Z; the last adds the word to the user's dictionary, through
    /// the background process (the one writer of the configuration).
    fn spell_pick(&mut self, row: usize, client: Option<Arc<owl_link::Client>>) -> Task<Msg> {
        let Some(menu) = self.spell.menu.take() else {
            return Task::none();
        };
        let focus = iced::widget::operation::focus(super::text_id());
        let still = self
            .content
            .line(menu.line)
            .is_some_and(|l| l.text.get(menu.range.clone()) == Some(menu.word.as_str()));
        if !still {
            return focus;
        }
        let suggestions = menu.suggestions.unwrap_or_default();
        if let Some(chosen) = suggestions.get(row) {
            self.ed().replace(menu.line, menu.range, chosen);
            let edited = self.spell_edited();
            // The word is no longer being typed: checked at once.
            self.spell.typing = None;
            return Task::batch([focus, edited, self.changed()]);
        }
        add_own(&menu.word);
        let mut verdicts = (*self.spell.verdicts).clone();
        verdicts.insert(menu.word.clone(), true);
        self.spell.take(Arc::new(verdicts));
        let Some(client) = client else {
            return focus;
        };
        let word = menu.word;
        let ask = Task::perform(
            async move {
                let request =
                    owl_link::Request::Settings(owl_link::SettingsRequest::AddSpellingWord {
                        word,
                    });
                if let Err(e) = client.call(request).await {
                    tracing::warn!(error = %e, "a word was not added to the dictionary");
                }
            },
            |()| Msg::Done,
        );
        Task::batch([focus, ask])
    }
}
