//! Find in the open mail (gmail-misses.md, section 3.2; the mockup's
//! S58): Ctrl+F opens a field under the reader's toolbar. Each laid-out
//! mail is searched by the reader process, which marks its places and
//! says how many; the window adds the counts, keeps which mail holds
//! the current place, and brings it on screen. A folded mail, or a
//! folded quoted history, holding the words opens, and folds back when
//! the field closes unless he opened it himself. Nothing is written,
//! nothing fetched: a folded mail's text is read from the copy.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::widget::{Id, container, row, text, text_input};
use iced::{Alignment, Border, Element, Length, Padding, Shadow, Task, Vector};
use owl_reader::{Request, find};
use owl_types::LocalId;
use owl_words::{number, reader as words};

use super::{Body, Ctx, Msg, Reader};
use crate::fonts;
use crate::ui::{self, Icon};

/// The field.
pub fn field_id() -> Id {
    Id::new("reader:find")
}

#[derive(Debug, Clone)]
pub enum FindMsg {
    /// Ctrl+F: the field, focused.
    Open,
    Typed(String),
    /// Enter, F3, Ctrl+G, ↓ (`back`: with Shift, ↑).
    Step {
        back: bool,
    },
    /// Escape, ✕.
    Close,
    /// A folded mail's visible text, read off the loop.
    Text {
        generation: u64,
        message: LocalId,
        text: Arc<str>,
    },
}

/// The find, while its field is open.
#[derive(Debug, Default)]
pub struct Finding {
    pub text: String,
    /// The reader's answers to an older text are left.
    generation: u64,
    /// Each mail's places, by its layout.
    counts: HashMap<u64, usize>,
    /// The current place, counted over the conversation.
    current: usize,
    /// The layout the reader marks the current place in, and its place
    /// there.
    marked: Option<(u64, usize)>,
    /// Folded mails, and quoted histories, the find opened.
    opened: HashSet<LocalId>,
    unfolded: HashSet<LocalId>,
    /// Folded mails' visible text, and those being read.
    texts: HashMap<LocalId, Arc<str>>,
    reading: HashSet<LocalId>,
    /// The current place comes on screen when the reader says where.
    scroll: bool,
}

impl Reader {
    /// The find's field is open.
    pub fn finding(&self) -> bool {
        self.finding.is_some()
    }

    pub(super) fn find_msg(&mut self, msg: FindMsg, cx: &Ctx<'_>) -> Task<Msg> {
        match msg {
            FindMsg::Open => {
                if self.shown.is_none() {
                    return Task::none();
                }
                if self.finding.is_none() {
                    self.find_generation += 1;
                    self.finding = Some(Finding {
                        generation: self.find_generation,
                        ..Finding::default()
                    });
                }
                Task::batch([
                    iced::widget::operation::focus(field_id()),
                    iced::widget::operation::select_all(field_id()),
                ])
            }
            FindMsg::Typed(typed) => {
                self.find_generation += 1;
                let generation = self.find_generation;
                let Some(f) = &mut self.finding else {
                    return Task::none();
                };
                f.text = typed;
                f.generation = generation;
                f.counts.clear();
                f.current = 0;
                f.marked = None;
                f.scroll = true;
                for (_, doc) in self.find_docs() {
                    self.find_in(doc, None);
                }
                self.open_folded(cx)
            }
            FindMsg::Step { back } => {
                let total = self.find_total();
                let Some(f) = &mut self.finding else {
                    return Task::none();
                };
                if total == 0 {
                    return Task::none();
                }
                f.current = if back {
                    (f.current + total - 1) % total
                } else {
                    (f.current + 1) % total
                };
                f.scroll = true;
                self.relocate();
                Task::none()
            }
            FindMsg::Close => {
                self.close_find();
                Task::none()
            }
            FindMsg::Text {
                generation,
                message,
                text,
            } => {
                if !self.generation_is(generation) {
                    return Task::none();
                }
                let Some(f) = &mut self.finding else {
                    return Task::none();
                };
                f.reading.remove(&message);
                f.texts.insert(message, text);
                self.open_folded(cx)
            }
        }
    }

    /// The field closed: the marks cleared, what it opened folded again.
    pub(super) fn close_find(&mut self) {
        let Some(f) = self.finding.take() else {
            return;
        };
        self.find_generation += 1;
        let generation = self.find_generation;
        let docs: Vec<u64> = self
            .shown
            .iter()
            .flat_map(|s| s.mails.iter())
            .filter_map(|m| match &m.body {
                Body::Read { doc: Some(doc), .. } => Some(doc.id),
                _ => None,
            })
            .collect();
        for doc in docs {
            self.send(Request::FindIn {
                doc,
                generation,
                text: String::new(),
                current: None,
            });
        }
        for message in &f.opened {
            if let Some(mail) = self.mail_mut(*message) {
                mail.open = false;
            }
        }
        for message in f.unfolded {
            if let Some(mail) = self.mail_mut(message) {
                mail.history_open = false;
            }
            self.reload(message);
        }
    }

    /// He opened or folded `message` himself: it stays as he left it.
    pub(super) fn find_keeps(&mut self, message: LocalId) {
        if let Some(f) = &mut self.finding {
            f.opened.remove(&message);
            f.unfolded.remove(&message);
        }
    }

    /// The open mails' layouts, in the conversation's order.
    fn find_docs(&self) -> Vec<(LocalId, u64)> {
        self.shown
            .iter()
            .flat_map(|s| s.mails.iter())
            .filter(|m| m.open)
            .filter_map(|m| match &m.body {
                Body::Read { doc: Some(doc), .. } if doc.laid.is_some() => {
                    Some((m.read.id, doc.id))
                }
                _ => None,
            })
            .collect()
    }

    fn find_total(&self) -> usize {
        let Some(f) = &self.finding else {
            return 0;
        };
        self.find_docs()
            .iter()
            .filter_map(|(_, doc)| f.counts.get(doc))
            .sum()
    }

    /// Asks the reader to find in layout `doc`, its `current`th place the
    /// current one.
    fn find_in(&self, doc: u64, current: Option<usize>) {
        if let Some(f) = &self.finding {
            self.send(Request::FindIn {
                doc,
                generation: f.generation,
                text: f.text.clone(),
                current,
            });
        }
    }

    /// The current place given to the layout that holds it, once every
    /// layout before it has answered.
    fn relocate(&mut self) {
        let docs = self.find_docs();
        let Some(f) = &mut self.finding else {
            return;
        };
        let total: usize = docs.iter().filter_map(|(_, d)| f.counts.get(d)).sum();
        if total > 0 {
            f.current %= total;
        }
        let mut before = 0;
        let mut at = None;
        for (_, doc) in &docs {
            let Some(count) = f.counts.get(doc) else {
                return;
            };
            if f.current < before + count {
                at = Some((*doc, f.current - before));
                break;
            }
            before += count;
        }
        if at == f.marked {
            return;
        }
        let old = std::mem::replace(&mut f.marked, at);
        if let Some((doc, _)) = old.filter(|(d, _)| docs.iter().any(|(_, x)| x == d)) {
            self.find_in(doc, None);
        }
        if let Some((doc, local)) = at {
            self.find_in(doc, Some(local));
        }
    }

    /// A mail laid out (anew) while the field is open: found in again.
    pub(super) fn find_laid_out(&mut self, doc: u64) {
        let docs = self.find_docs();
        let Some(f) = &mut self.finding else {
            return;
        };
        if find::needle(&f.text).is_none() {
            return;
        }
        if f.marked
            .is_some_and(|(d, _)| !docs.iter().any(|(_, x)| *x == d))
        {
            f.marked = None;
        }
        self.find_in(doc, None);
    }

    /// The reader's answer for layout `doc`.
    pub(super) fn found(
        &mut self,
        doc: u64,
        generation: u64,
        count: usize,
        current: Option<owl_reader::Rect>,
        folded: bool,
    ) {
        let message = self.mail_of_doc(doc);
        let Some(f) = &mut self.finding else {
            return;
        };
        if f.generation != generation {
            return;
        }
        f.counts.insert(doc, count);
        if let Some(rect) = current
            && f.scroll
            && f.marked.is_some_and(|(d, _)| d == doc)
        {
            f.scroll = false;
            self.reveal = Some((doc, rect));
            self.reveal_centre = true;
        }
        if folded
            && let Some(message) = message
            && let Some(f) = &mut self.finding
            && f.unfolded.insert(message)
        {
            if let Some(mail) = self.mail_mut(message) {
                mail.history_open = true;
            }
            self.reload(message);
        }
        self.relocate();
    }

    /// Folded mails holding the words opened; those whose text is not
    /// known yet read.
    fn open_folded(&mut self, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(f) = &self.finding else {
            return Task::none();
        };
        let Some(needle) = find::needle(&f.text) else {
            return Task::none();
        };
        let mut tasks = Vec::new();
        let folded: Vec<(LocalId, bool)> = self
            .shown
            .iter()
            .flat_map(|s| s.mails.iter())
            .filter(|m| !m.open && !m.read.headers_only)
            .map(|m| (m.read.id, matches!(m.body, Body::Waiting)))
            .collect();
        for (message, waiting) in folded {
            let Some(f) = &mut self.finding else {
                break;
            };
            match f.texts.get(&message) {
                Some(text) => {
                    if find::holds(text, &needle) {
                        f.opened.insert(message);
                        tasks.push(self.open_mail(message, cx));
                        // Its body is read already: laid out now.
                        self.load(message);
                    }
                }
                None if f.reading.insert(message) => {
                    tasks.push(if waiting {
                        self.read_body(message, cx.client.clone())
                    } else {
                        self.read_text(message)
                    });
                }
                None => {}
            }
        }
        Task::batch(tasks)
    }

    /// A folded mail's body came while the field is open: its text read.
    pub(super) fn find_body_came(&mut self, message: LocalId) -> Task<Msg> {
        let folded = self.mail(message).is_some_and(|m| !m.open);
        match &self.finding {
            Some(f) if folded && f.reading.contains(&message) => self.read_text(message),
            _ => Task::none(),
        }
    }

    /// A mail's visible text, off the loop: its HTML's as a person sees
    /// it, else its plain text.
    fn read_text(&self, message: LocalId) -> Task<Msg> {
        let Some(shown) = &self.shown else {
            return Task::none();
        };
        let generation = shown.generation;
        let Some(Body::Read { content, .. }) = self.mail(message).map(|m| &m.body) else {
            return Task::none();
        };
        let content = content.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let display = &content.display;
                    match (&display.html, &display.text) {
                        _ if display.encrypted => String::new(),
                        (Some(html), _) => owl_mime::visible_text(html).visible,
                        (None, Some(text)) => text.clone(),
                        (None, None) => String::new(),
                    }
                })
                .await
                .unwrap_or_default()
            },
            move |text| {
                Msg::Find(FindMsg::Text {
                    generation,
                    message,
                    text: text.into(),
                })
            },
        )
    }

    /// Every open mail and every folded one has answered: the count is
    /// whole.
    pub fn find_settled(&self) -> bool {
        self.finding.as_ref().is_some_and(|f| {
            f.reading.is_empty()
                && self
                    .find_docs()
                    .iter()
                    .all(|(_, d)| f.counts.contains_key(d))
        })
    }

    /// What the field says beside its words: "3 sur 12", "Aucun
    /// résultat" (`true`: nothing found), the mails not copied yet.
    pub fn find_said(&self) -> Option<(String, bool)> {
        let f = self.finding.as_ref()?;
        let lang = self.lang;
        let needle = find::needle(&f.text);
        let total = self.find_total();
        let none = needle.is_some() && total == 0 && self.find_settled();
        let skipped = self
            .shown
            .iter()
            .flat_map(|s| s.mails.iter())
            .filter(|m| m.read.headers_only)
            .count();
        let mut count = match (&needle, total) {
            (None, _) => String::new(),
            (Some(_), 0) if none => words::FIND_NONE.get(lang).to_owned(),
            (Some(_), 0) => String::new(),
            (Some(_), total) => words::find_of(
                lang,
                words::FindOf {
                    at: number::grouped(lang, (f.current + 1) as u64),
                    count: number::grouped(lang, total as u64),
                },
            ),
        };
        if needle.is_some() && skipped > 0 {
            if !count.is_empty() {
                count.push(' ');
            }
            count.push_str(&words::find_not_copied(lang, skipped as u64));
        }
        Some((count, none))
    }

    /// The field under the toolbar (`.f15`): its words, the count, ↑ ↓ ✕.
    pub(super) fn find_bar<'a>(&'a self, cx: super::Cx<'a>) -> Option<Element<'a, Msg>> {
        let f = self.finding.as_ref()?;
        let (count, none) = self.find_said()?;
        let (t, lang) = (cx.look.t, cx.lang);
        let accent = cx.look.accent;
        let field = text_input(words::FIND_PLACEHOLDER.get(lang), &f.text)
            .id(field_id())
            .on_input(|typed| Msg::Find(FindMsg::Typed(typed)))
            .size(14.0)
            .font(fonts::MANROPE_SEMIBOLD)
            .padding(Padding::from([5.0, 4.0]))
            .style(move |_, _| text_input::Style {
                background: iced::Color::TRANSPARENT.into(),
                border: Border::default(),
                icon: t.dim,
                placeholder: t.faint,
                value: t.text,
                selection: accent.bg,
            })
            .width(Length::Fill);
        let (rim, ink) = if none {
            (t.stuck, t.stuck_t)
        } else {
            (accent.line, accent.text)
        };
        let said = text(count)
            .size(if none { 12.5 } else { 12.0 })
            .font(if none {
                fonts::MANROPE_EXTRABOLD
            } else {
                fonts::MANROPE
            })
            .color(if none { t.stuck_t } else { t.text });
        let tool = |glyph, hint: ui::Hint, msg| ui::tool(cx.look, glyph, 28.0, hint, msg);
        let bar = row![
            ui::icon(Icon::Search, 16.0, ink),
            field,
            container(said).padding(Padding::from([0.0, 8.0])),
            tool(
                Icon::ChevronUp,
                ui::hint(words::FIND_PREVIOUS.get(lang)).key(words::FIND_PREVIOUS_KEY.get(lang)),
                Msg::Find(FindMsg::Step { back: true }),
            ),
            tool(
                Icon::ChevronDown,
                ui::hint(words::FIND_NEXT.get(lang)).key(words::FIND_NEXT_KEY.get(lang)),
                Msg::Find(FindMsg::Step { back: false }),
            ),
            tool(
                Icon::X,
                ui::hint(words::FIND_CLOSE.get(lang)).key(crate::shortcut::escape(lang)),
                Msg::Find(FindMsg::Close),
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        Some(
            container(
                container(bar)
                    .padding(Padding {
                        top: 3.0,
                        right: 4.0,
                        bottom: 3.0,
                        left: 12.0,
                    })
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(t.ctl.into()),
                        border: Border::default().rounded(11.0).color(rim).width(2.0),
                        shadow: Shadow {
                            color: t.shadow,
                            offset: Vector::new(0.0, 8.0),
                            blur_radius: 22.0,
                        },
                        ..container::Style::default()
                    }),
            )
            .padding(Padding {
                top: 8.0,
                right: 12.0,
                bottom: 2.0,
                left: 12.0,
            })
            .into(),
        )
    }
}
