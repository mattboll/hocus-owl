//! The list for screen readers (window-reading.md, section 13): a list box
//! named by its place, its account and its size; the rows on screen with
//! their positions ("3 sur 48 213"), each named by who, subject, "non lu",
//! "important", "suspect", time; folds expandable.

use owl_store::{EntryKind, Pending, RowRead};
use owl_words::{Lang, a11y as said, list as words, search, triage, when};

use super::{Item, List, Message, Place, Spot};
use crate::a11y::{Acts, Node, Role, join};
use crate::clock::Clock;
use crate::later::{self, From};
use crate::shortcut;
use crate::triage::{Act, Offers, grouped};

impl List {
    /// The key of the node the keys are on, for the screen reader's focus.
    pub fn cursor_key(&self) -> Option<String> {
        Some(match self.cursor.as_ref()? {
            Spot::Conversation(id) => format!("row:{id}"),
            Spot::Fold(source) => format!("fold:{source}"),
            Spot::Mail(message) => format!("mail:{}", message.0),
        })
    }

    /// `gmail`: the account's mail gone from the server is said "plus sur
    /// Gmail".
    pub fn accessible(
        &self,
        lang: Lang,
        account: &str,
        gmail: bool,
        offers: Offers,
        acts: &mut Acts<Message>,
    ) -> Node {
        let entries = self.listing.entries.len();
        let name = join(&[
            self.place.title(lang),
            account,
            &search::conversations(lang, entries as u64),
        ]);
        let mut list = Node::new("list", Role::ListBox, name);
        if entries > 0 {
            let all = self.all_checked();
            let words = if all {
                triage::UNCHECK_ALL
            } else {
                triage::CHECK_ALL
            };
            let node = Node::new("list:check-all", Role::CheckBox, words.get(lang)).checked(all);
            list = list.child(acts.click(node, Message::CheckAll));
        }
        let checked = self.checked();
        if !checked.is_empty() {
            let rows: Vec<&RowRead> = checked.iter().filter_map(|id| self.row_of(*id)).collect();
            list = list.child(batch_bar(
                lang,
                "list:batch",
                checked.len() as u64,
                super::view::first_act(&rows),
                |act| Message::Act(act, None),
                [
                    Message::Later(later::Msg::Open(From::Batch)),
                    Message::Trash,
                    Message::Uncheck,
                ],
                offers,
                acts,
            ));
        }
        // Each fold's place among the entries.
        let fold_at = |f: usize| {
            self.listing
                .entries
                .iter()
                .position(|e| e.kind == EntryKind::Fold(f))
        };
        // An open fold's mails, in a group of their own: their places are
        // among them.
        let mut mails: Option<Node> = None;
        for i in self.on_screen() {
            let node = match self.items.get(i).copied() {
                Some(Item::Row(n)) => self.conversation(lang, gmail, offers, n, entries, acts),
                Some(Item::Head(f)) => {
                    fold_at(f).and_then(|at| self.fold(lang, f, at, entries, offers, acts))
                }
                Some(Item::Mail(f, m)) => {
                    let (Some(fold), Some(mail)) =
                        (self.listing.folds.get(f), self.fold_mail(lang, f, m, acts))
                    else {
                        continue;
                    };
                    mails
                        .get_or_insert_with(|| {
                            Node::new(
                                format!("mails:{}", fold.source),
                                Role::Group,
                                fold.title.clone(),
                            )
                        })
                        .children
                        .push(mail);
                    continue;
                }
                Some(Item::Day(_) | Item::End(_)) | None => None,
            };
            if let Some(group) = mails.take() {
                list = list.child(group);
            }
            if let Some(node) = node {
                list = list.child(node);
            }
        }
        if let Some(group) = mails.take() {
            list = list.child(group);
        }
        list
    }

    fn conversation(
        &self,
        lang: Lang,
        gmail: bool,
        offers: Offers,
        n: usize,
        entries: usize,
        acts: &mut Acts<Message>,
    ) -> Option<Node> {
        let EntryKind::Conversation { id, newest, .. } = self.listing.entries.get(n)?.kind else {
            return None;
        };
        let spot = Spot::Conversation(id);
        // Not read yet: said by its place only.
        let name = match self.rows.get(&newest) {
            Some(row) => {
                let time = when::short(
                    lang,
                    self.clock.local(super::view::shown_at(row)),
                    self.today,
                );
                row_words(
                    lang,
                    row,
                    &time,
                    self.place == Place::Sent,
                    gmail,
                    &self.clock,
                )
            }
            None => String::new(),
        };
        let mut node = Node::new(format!("row:{id}"), Role::Row, name)
            .selected(self.cursor.as_ref() == Some(&spot))
            .set(n + 1, entries);
        if let Some(row) = self.rows.get(&newest) {
            node = node.children(row_tools(
                lang,
                &format!("row:{id}"),
                row,
                self.is_checked(id),
                Message::Check {
                    conversation: id,
                    range: false,
                },
                |act| Message::Act(act, Some(id)),
                Message::Later(later::Msg::Open(From::Row(id))),
                offers,
                acts,
            ));
        }
        Some(acts.click(node, Message::Press(spot)))
    }

    fn fold(
        &self,
        lang: Lang,
        f: usize,
        at: usize,
        entries: usize,
        offers: Offers,
        acts: &mut Acts<Message>,
    ) -> Option<Node> {
        let fold = self.listing.folds.get(f)?;
        let spot = Spot::Fold(fold.source.clone());
        let name = join(&[
            &fold.title,
            &super::view::fold_line(fold),
            &said::folded(lang, fold.mails.len() as u64),
        ]);
        let key = format!("fold:{}", fold.source);
        let archive = Node::new(
            format!("{key}:archive"),
            Role::Button,
            triage::READ_AND_ARCHIVE.get(lang),
        );
        let archive = acts.click(archive, Message::ArchiveFold(fold.source.clone()));
        let mut node = Node::new(key, Role::Row, name)
            .expanded(self.open_folds.contains(&fold.source))
            .selected(self.cursor.as_ref() == Some(&spot))
            .set(at + 1, entries);
        if offers.archive {
            node = node.child(archive);
        }
        Some(acts.click(node, Message::Press(spot)))
    }

    fn fold_mail(&self, lang: Lang, f: usize, m: usize, acts: &mut Acts<Message>) -> Option<Node> {
        let fold = self.listing.folds.get(f)?;
        let mail = fold.mails.get(m)?;
        let spot = Spot::Mail(mail.message);
        let name = match self.rows.get(&mail.message) {
            Some(row) => {
                let time = when::short(lang, self.clock.local(row.date), self.today);
                let unread = if row.unread {
                    said::UNREAD.get(lang)
                } else {
                    ""
                };
                join(&[&row.who, &row.subject, unread, &time])
            }
            None => String::new(),
        };
        let node = Node::new(format!("mail:{}", mail.message.0), Role::Row, name)
            .selected(self.cursor.as_ref() == Some(&spot))
            .set(m + 1, fold.mails.len());
        Some(acts.click(node, Message::Press(spot)))
    }
}

/// A conversation's row in words, as it shows: who (or to whom, in
/// Envoyés), its subject, unread, important, suspect, its chips, when.
pub(crate) fn row_words(
    lang: Lang,
    row: &RowRead,
    time: &str,
    sent: bool,
    gmail: bool,
    clock: &Clock,
) -> String {
    let who = match (&row.to, sent) {
        (Some(to), true) => words::to(lang, to),
        _ => row.who.clone(),
    };
    let flag = |on: bool, word: &'static str| if on { word } else { "" };
    let gone = if gmail {
        words::GONE_GMAIL
    } else {
        words::GONE_SERVER
    };
    let back = row
        .back
        .map(|back| {
            let (chip, line) = super::view::back_words(lang, back, clock);
            join(&[&chip, &line])
        })
        .unwrap_or_default();
    let comes_back = row
        .later
        .map(|due| {
            owl_words::later::comes_back(lang, later::said(lang, clock.local(due), clock.today()))
        })
        .unwrap_or_default();
    join(&[
        &who,
        &row.subject,
        flag(row.unread, said::UNREAD.get(lang)),
        flag(row.important, said::IMPORTANT.get(lang)),
        flag(row.suspect, words::SUSPECT.get(lang)),
        flag(row.headers_only, words::NOT_COPIED.get(lang)),
        flag(!row.apart.is_empty(), words::APART.get(lang)),
        flag(row.gone, gone.get(lang)),
        flag(
            row.pending == Some(Pending::Refused),
            super::refused_words(lang, gmail),
        ),
        flag(
            row.pending == Some(Pending::Waiting),
            triage::WAITING.get(lang),
        ),
        &back,
        &comes_back,
        time,
    ])
}

/// A row's box and its actions, for screen readers: "Cocher <qui>",
/// then what its hover offers.
#[allow(clippy::too_many_arguments)]
pub(crate) fn row_tools<M: Clone>(
    lang: Lang,
    key: &str,
    row: &RowRead,
    checked: bool,
    check: M,
    act: impl Fn(Act) -> M,
    later: M,
    offers: Offers,
    acts: &mut Acts<M>,
) -> Vec<Node> {
    let mut out = Vec::new();
    let node = Node::new(
        format!("{key}:check"),
        Role::CheckBox,
        triage::check(lang, row.who.as_str()),
    )
    .checked(checked)
    .shortcut(lang, shortcut::CHECK);
    out.push(acts.click(node, check));
    let first = if row.trashed {
        (Act::Untrash, triage::UNTRASH, "untrash", None)
    } else if row.inbox {
        (
            Act::Archive,
            triage::READ_AND_ARCHIVE,
            "archive",
            Some(shortcut::ARCHIVE),
        )
    } else {
        (Act::ToInbox, triage::TO_INBOX, "to-inbox", None)
    };
    let second = if row.unread {
        (Act::Read, triage::MARK_READ, "read", Some(shortcut::READ))
    } else {
        (
            Act::Unread,
            triage::KEEP_UNREAD,
            "unread",
            Some(shortcut::UNREAD),
        )
    };
    let (a, words, name, hot) = first;
    if offers.allows(a) {
        let mut node = Node::new(format!("{key}:{name}"), Role::Button, words.get(lang));
        if let Some(k) = hot {
            node = node.shortcut(lang, k);
        }
        out.push(acts.click(node, act(a)));
    }
    if !row.trashed && offers.later {
        let node = Node::new(
            format!("{key}:later"),
            Role::Button,
            owl_words::later::TITLE.get(lang),
        )
        .shortcut(lang, shortcut::LATER);
        out.push(acts.click(node, later));
    }
    let (a, words, name, hot) = second;
    let mut node = Node::new(format!("{key}:{name}"), Role::Button, words.get(lang));
    if let Some(k) = hot {
        node = node.shortcut(lang, k);
    }
    out.push(acts.click(node, act(a)));
    out
}

/// The batch bar, for screen readers: a toolbar named by its count.
#[allow(clippy::too_many_arguments)]
pub(crate) fn batch_bar<M: Clone>(
    lang: Lang,
    key: &str,
    n: u64,
    first: Act,
    act: impl Fn(Act) -> M,
    [later, trash, uncheck]: [M; 3],
    offers: Offers,
    acts: &mut Acts<M>,
) -> Node {
    let mut bar = Node::new(key, Role::Toolbar, triage::checked(lang, grouped(lang, n)));
    let first = match first {
        Act::Untrash => (Act::Untrash, triage::UNTRASH, "untrash", None),
        Act::ToInbox => (Act::ToInbox, triage::TO_INBOX, "to-inbox", None),
        _ => (
            Act::Archive,
            triage::READ_AND_ARCHIVE,
            "archive",
            Some(shortcut::ARCHIVE),
        ),
    };
    let read = (Act::Read, triage::READ, "read", Some(shortcut::READ));
    for (a, words, name, hot) in [first, read] {
        if !offers.allows(a) {
            continue;
        }
        let mut node = Node::new(format!("{key}:{name}"), Role::Button, words.get(lang));
        if let Some(k) = hot {
            node = node.shortcut(lang, k);
        }
        bar = bar.child(acts.click(node, act(a)));
    }
    for (name, words, message, offered, hot) in [
        (
            "later",
            owl_words::later::TITLE.get(lang),
            later,
            offers.later,
            Some(shortcut::LATER),
        ),
        (
            "trash",
            triage::TRASH.get(lang),
            trash,
            offers.trash,
            Some(shortcut::TRASH),
        ),
        ("uncheck", triage::UNCHECK.get(lang), uncheck, true, None),
    ] {
        if !offered {
            continue;
        }
        let mut node = Node::new(format!("{key}:{name}"), Role::Button, words);
        if let Some(k) = hot {
            node = node.shortcut(lang, k);
        }
        bar = bar.child(acts.click(node, message));
    }
    bar
}
