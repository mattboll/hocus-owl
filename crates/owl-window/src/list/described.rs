//! The list for screen readers (window-reading.md, section 13): a list box
//! named by its place, its account and its size; the rows on screen with
//! their positions ("3 sur 48 213"), each named by who, subject, "non lu",
//! "important", "suspect", time; folds expandable.

use owl_store::{EntryKind, RowRead};
use owl_words::{Lang, a11y as said, list as words, search, when};

use super::{Item, List, Message, Place, Spot};
use crate::a11y::{Acts, Node, Role, join};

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
        acts: &mut Acts<Message>,
    ) -> Node {
        let entries = self.listing.entries.len();
        let name = join(&[
            self.place.title(lang),
            account,
            &search::conversations(lang, entries as u64),
        ]);
        let mut list = Node::new("list", Role::ListBox, name);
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
                Some(Item::Row(n)) => self.conversation(lang, gmail, n, entries, acts),
                Some(Item::Head(f)) => {
                    fold_at(f).and_then(|at| self.fold(lang, f, at, entries, acts))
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
                let time = when::short(lang, self.clock.local(row.date), self.today);
                row_words(lang, row, &time, self.place == Place::Sent, gmail)
            }
            None => String::new(),
        };
        let node = Node::new(format!("row:{id}"), Role::Row, name)
            .selected(self.cursor.as_ref() == Some(&spot))
            .set(n + 1, entries);
        Some(acts.click(node, Message::Press(spot)))
    }

    fn fold(
        &self,
        lang: Lang,
        f: usize,
        at: usize,
        entries: usize,
        acts: &mut Acts<Message>,
    ) -> Option<Node> {
        let fold = self.listing.folds.get(f)?;
        let spot = Spot::Fold(fold.source.clone());
        let name = join(&[
            &fold.title,
            &fold.subject,
            &said::folded(lang, fold.mails.len() as u64),
        ]);
        let node = Node::new(format!("fold:{}", fold.source), Role::Row, name)
            .expanded(self.open_folds.contains(&fold.source))
            .selected(self.cursor.as_ref() == Some(&spot))
            .set(at + 1, entries);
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
pub(crate) fn row_words(lang: Lang, row: &RowRead, time: &str, sent: bool, gmail: bool) -> String {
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
    join(&[
        &who,
        &row.subject,
        flag(row.unread, said::UNREAD.get(lang)),
        flag(row.important, said::IMPORTANT.get(lang)),
        flag(row.suspect, words::SUSPECT.get(lang)),
        flag(row.headers_only, words::NOT_COPIED.get(lang)),
        flag(!row.apart.is_empty(), words::APART.get(lang)),
        flag(row.gone, gone.get(lang)),
        time,
    ])
}
