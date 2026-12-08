//! The reader for screen readers (window-reading.md, section 13): its
//! tools, the subject a heading, the lines of fact, each message a group
//! holding the body's subtree from the reader process (grafted, its ids
//! its own, links with their real targets), attachments as buttons, the
//! status line a polite live region; the deceptive link's sheet a modal
//! dialog.

use accesskit::{NodeId, TreeUpdate};
use owl_words::{Lang, a11y as said, number, reader as words, triage};

use super::view::{Cx, auth_words, important_said, refused_said, text_status};
use super::{Body, FetchNow, Mail, Msg, Reader, files};
use crate::a11y::{self, Acts, Node, Role, join};
use crate::shortcut;
use crate::triage::Act;
use crate::ui::suspect::CODE;

/// The reader described: its node, the subtrees its grafts name, and the
/// node the keyboard is on when it is in the reader.
pub struct Described {
    pub node: Node,
    pub subtrees: Vec<TreeUpdate>,
    pub focus: Option<String>,
}

impl Reader {
    pub fn accessible(&self, cx: Cx<'_>, acts: &mut Acts<Msg>) -> Option<Described> {
        let lang = cx.lang;
        let shown = self.shown.as_ref()?;
        let mut subtrees = Vec::new();
        let mut focus = None;
        let mut reader = Node::new("reader", Role::Group, said::READER.get(lang));

        // The toolbar.
        let mut tools = Node::new("reader:tools", Role::Toolbar, "");
        if let Some(row) = shown.read.as_ref().and_then(|r| r.row.as_ref()) {
            if !row.trashed && !row.spam && cx.offers.later {
                let node = Node::new(
                    "reader:later",
                    Role::Button,
                    owl_words::later::TITLE.get(lang),
                )
                .shortcut(lang, shortcut::LATER)
                .disabled(!cx.linked);
                tools = tools.child(if cx.linked {
                    acts.click(
                        node,
                        Msg::Later(crate::later::Msg::Open(crate::later::From::Reader)),
                    )
                } else {
                    node
                });
            }
            let (key, words, act, first) = if row.spam {
                (
                    "reader:not-spam",
                    triage::NOT_SPAM,
                    Act::NotSpam,
                    Some(shortcut::SPAM),
                )
            } else if row.trashed {
                ("reader:untrash", triage::UNTRASH, Act::Untrash, None)
            } else if row.inbox {
                (
                    "reader:archive",
                    triage::ARCHIVE,
                    Act::Archive,
                    Some(shortcut::ARCHIVE),
                )
            } else {
                ("reader:to-inbox", triage::TO_INBOX, Act::ToInbox, None)
            };
            for (key, words, act, shortcut) in [
                (key, words, act, first),
                (
                    "reader:unread",
                    triage::UNREAD,
                    Act::Unread,
                    Some(shortcut::unread(lang)),
                ),
                (
                    "reader:spam",
                    triage::REPORT_SPAM,
                    Act::Spam,
                    Some(shortcut::SPAM),
                ),
            ] {
                if !cx.offers.allows(act) || (act == Act::Spam && (row.spam || row.trashed)) {
                    continue;
                }
                let mut node = Node::new(key, Role::Button, words.get(lang)).disabled(!cx.linked);
                if let Some(k) = shortcut {
                    node = node.shortcut(lang, k);
                }
                tools = tools.child(if cx.linked {
                    acts.click(node, Msg::Act(act))
                } else {
                    node
                });
            }
        }
        let by_hand = shown.read.as_ref().is_some_and(|r| r.by_hand);
        let apart = Node::new(
            "reader:apart",
            Role::ToggleButton,
            words::NOT_FOR_AGENTS.get(lang),
        )
        .checked(by_hand || self.popover)
        .disabled(!cx.linked);
        tools = tools.child(if cx.linked {
            acts.click(apart, Msg::Apart)
        } else {
            apart
        });
        reader = reader.child(tools);

        // "Pas pour les agents"'s choices, while they show.
        if self.popover {
            reader = reader.child(self.popover_described(lang, acts));
        }

        let subject = shown
            .mails
            .last()
            .map(|m| m.read.subject.clone())
            .unwrap_or_default();
        // AT-SPI drops the level: the name says it too.
        let name = join(&[&subject, &said::level(lang, 1)]);
        reader = reader.child(Node::new("reader:subject", Role::Heading, name).level(1));
        reader = reader.children(self.facts_described(cx, acts));

        let last = shown.mails.len().saturating_sub(1);
        for (n, mail) in shown.mails.iter().enumerate() {
            if let Some(trust) = mail.trust.as_ref().filter(|t| t.suspect()) {
                let mut facts = Vec::new();
                if let Some(auth) = &trust.auth {
                    facts.push(auth_words(cx, auth).replace(CODE, ""));
                }
                for d in &trust.deceptive_links {
                    facts.push(words::deceptive(
                        lang,
                        words::Deceptive {
                            text: d.text_domain.clone(),
                            target: d.target_domain.clone(),
                        },
                    ));
                }
                reader = reader.child(
                    Node::new(
                        format!("suspect:{}", mail.read.id.0),
                        Role::Group,
                        words::CHECKED_HERE.get(lang),
                    )
                    .children(facts.into_iter().enumerate().map(
                        |(i, fact)| {
                            Node::new(format!("suspect:{}:{i}", mail.read.id.0), Role::Label, fact)
                        },
                    )),
                );
            }
            let message =
                self.message_described(cx, mail, n == last, acts, &mut subtrees, &mut focus);
            reader = reader.child(message);
        }
        // Under the last mail: the reply on its way, else the reply's
        // field (writing.md, sections 6 and 8).
        if let Some(going) = cx.going.filter(|g| g.state != owl_types::OutboxState::Held) {
            let words = join(&[
                owl_words::outbox::YOUR_REPLY.get(lang),
                crate::sending::short(lang, going),
            ]);
            reader = reader.child(Node::new("reader:going", Role::Status, words).polite());
        }
        // The writing at the foot (S40), after the conversation as it
        // shows: Répondre à tous only when the mail has other recipients.
        if self.writes_at_foot(&cx) {
            use crate::composer::Open;
            let others = self.others(&cx);
            let mut foot = Node::new("reader:writing", Role::Toolbar, "");
            for (key, words, open, shortcut, shown) in [
                (
                    "reader:reply",
                    words::REPLY,
                    Open::reply as fn(_, _, _) -> Open,
                    shortcut::REPLY,
                    true,
                ),
                (
                    "reader:reply-all",
                    words::REPLY_ALL,
                    Open::reply_all,
                    shortcut::REPLY_ALL,
                    others,
                ),
                (
                    "reader:forward",
                    words::FORWARD,
                    Open::forward,
                    shortcut::FORWARD,
                    true,
                ),
            ] {
                if shown {
                    let node =
                        Node::new(key, Role::Button, words.get(lang)).shortcut(lang, shortcut);
                    foot = foot.child(acts.click(node, self.write(open)));
                }
            }
            reader = reader.child(foot);
        }

        if let Some(status) = self.status_described(lang) {
            reader = reader.child(status);
        }
        Some(Described {
            node: reader,
            subtrees,
            focus,
        })
    }

    /// The conversation's lines of fact: important, unread, "Ouvrir dans
    /// Gmail", why agents do not read it, gone from the server.
    fn facts_described(&self, cx: Cx<'_>, acts: &mut Acts<Msg>) -> Vec<Node> {
        let lang = cx.lang;
        let mut out = Vec::new();
        let Some(read) = self.shown.as_ref().and_then(|s| s.read.as_ref()) else {
            return out;
        };
        if let Some(row) = &read.row {
            if let Some(refused) = &row.refused {
                let said = refused_said(cx, refused.words.as_deref().unwrap_or_default());
                let record = refused.record.0;
                out.push(Node::new("reader:refused", Role::Label, said));
                for (key, words, retry) in [
                    ("reader:retry", triage::RETRY, true),
                    ("reader:leave", triage::LEAVE, false),
                ] {
                    let node = Node::new(key, Role::Button, words.get(lang)).disabled(!cx.linked);
                    out.push(if cx.linked {
                        acts.click(node, Msg::Refused { retry, record })
                    } else {
                        node
                    });
                }
            }
            if row.important
                && let Some(important) = &read.important
            {
                let (said, mark) = important_said(lang, important);
                out.push(Node::new("reader:important", Role::Label, said));
                if mark {
                    let node = Node::new(
                        "reader:not-important",
                        Role::Button,
                        words::NOT_IMPORTANT.get(lang),
                    )
                    .disabled(!cx.linked);
                    out.push(if cx.linked {
                        acts.click(node, Msg::Act(Act::Unimportant))
                    } else {
                        node
                    });
                }
            }
        }
        if cx.gmail() && read.gm_thrid.is_some() {
            let gmail = Node::new("reader:gmail", Role::Button, words::OPEN_IN_GMAIL.get(lang));
            out.push(acts.click(gmail, Msg::OpenInGmail));
        }
        if let Some(row) = &read.row {
            if !row.apart.is_empty() {
                let reasons: Vec<&str> = row
                    .apart
                    .iter()
                    .map(|r| crate::list::reason(lang, *r))
                    .collect();
                out.push(Node::new(
                    "reader:apart-why",
                    Role::Label,
                    words::apart(lang, reasons.join(" ; ")),
                ));
            }
            if row.gone {
                let words = if cx.gmail() {
                    words::GONE_GMAIL
                } else {
                    words::GONE_SERVER
                };
                out.push(Node::new("reader:gone", Role::Label, words.get(lang)));
            }
        }
        out
    }

    /// A message: folded, a button that opens it; open, a group of its
    /// head, its lines, its body (the reader's subtree), its attachments.
    fn message_described(
        &self,
        cx: Cx<'_>,
        mail: &Mail,
        last: bool,
        acts: &mut Acts<Msg>,
        subtrees: &mut Vec<TreeUpdate>,
        focus: &mut Option<String>,
    ) -> Node {
        let lang = cx.lang;
        let id = mail.read.id;
        let head = self.head(cx, mail);
        if !mail.open {
            let name = join(&[&head.name, &head.start, &head.date]);
            let node = Node::new(format!("message:{}", id.0), Role::Button, name).expanded(false);
            return acts.click(node, Msg::Toggle(id));
        }
        let name = join(&[&head.name, &head.address, &head.to, &head.date]);
        let mut message = Node::new(format!("message:{}", id.0), Role::Group, name);
        if !last {
            message = acts.click(message.expanded(true), Msg::Toggle(id));
        }
        for (i, line) in self.said_lines(cx, mail).into_iter().enumerate() {
            let key = format!("line:{}:{i}", id.0);
            message = message.child(Node::new(key.clone(), Role::Label, line.words));
            for (j, (label, on_press)) in line.links.into_iter().enumerate() {
                let button = Node::new(format!("{key}:{j}"), Role::Button, label);
                message = message.child(match on_press {
                    Some(on_press) => acts.click(button, on_press),
                    None => button.disabled(true),
                });
            }
        }
        message = message.child(self.body_described(cx, mail, acts, subtrees, focus));
        if !mail.read.attachments.is_empty() && !mail.read.headers_only {
            message = message.children(attachments_described(lang, mail, acts));
        }
        if let Some(notice) = &mail.notice {
            message = message.child(
                Node::new(format!("notice:{}", id.0), Role::Status, notice.clone()).polite(),
            );
        }
        message
    }

    /// A mail's body: the reader's subtree, grafted; else what stands for
    /// it.
    fn body_described(
        &self,
        cx: Cx<'_>,
        mail: &Mail,
        acts: &mut Acts<Msg>,
        subtrees: &mut Vec<TreeUpdate>,
        focus: &mut Option<String>,
    ) -> Node {
        let lang = cx.lang;
        let id = mail.read.id;
        let key = format!("body:{}", id.0);
        let label = |words: &str| Node::new(key.clone(), Role::Label, words.to_owned());
        match &mail.body {
            Body::Waiting | Body::Damaged => Node::new(key.clone(), Role::Group, ""),
            Body::HeadersOnly => {
                let mut part = Node::new(key.clone(), Role::Group, words::HEADERS_ONLY.get(lang));
                match &mail.fetch_now {
                    FetchNow::Asking => {}
                    fetch => {
                        let button = Node::new(
                            format!("{key}:fetch"),
                            Role::Button,
                            words::FETCH_NOW.get(lang),
                        );
                        part = part.child(if cx.linked {
                            acts.click(button, Msg::FetchNow(id))
                        } else {
                            button.disabled(true)
                        });
                        if let FetchNow::Said(said) = fetch {
                            part = part.child(
                                Node::new(format!("{key}:said"), Role::Status, said.clone())
                                    .polite(),
                            );
                        }
                    }
                }
                part
            }
            Body::Missing | Body::Unreadable => label(words::NOT_SHOWN.get(lang)),
            Body::Read {
                content,
                doc,
                fallback,
            } => {
                let display = &content.display;
                if display.encrypted {
                    return label(words::ENCRYPTED.get(lang));
                }
                let laid = doc
                    .as_ref()
                    .and_then(|d| d.laid.as_ref().map(|l| (d.id, l)));
                match laid {
                    Some((doc, laid)) if !*fallback => {
                        let mut subtree = a11y::said_in_names(lang, &laid.tree);
                        let graft = Node::new(key.clone(), Role::Group, "").graft(subtree.tree_id);
                        // The link the keyboard is on, in the reader's
                        // order: its subtree's focus, and the window's.
                        if let Some((d, index)) = self.focus
                            && d == doc
                            && let Some(link) = match laid.fold {
                                Some(fold) if fold.stop == index => first_button(&subtree),
                                _ => nth_link(&subtree, index),
                            }
                        {
                            subtree.focus = link;
                            *focus = Some(key.clone());
                        }
                        subtrees.push(subtree);
                        graft
                    }
                    _ => match &display.text {
                        Some(plain) => label(plain.trim()),
                        None => label(words::NOT_SHOWN.get(lang)),
                    },
                }
            }
        }
    }

    /// The status line: the link under the pointer or focused, its real
    /// target, and what its text says otherwise.
    fn status_described(&self, lang: Lang) -> Option<Node> {
        let (doc, index) = self.hover.or(self.focus)?;
        let (_, _, link) = self
            .links()
            .into_iter()
            .find(|(d, i, _)| *d == doc && *i == index)?;
        let said = super::mailto_said(lang, link.target.trim())
            .map_or_else(|| link.target.clone(), |(said, _)| said);
        let mut status = Node::new("reader:status", Role::Status, said).polite();
        if let Some(d) = owl_facts::links::deceptive(&link.text, &link.target) {
            status = status.describe(words::text_says_lead(
                lang,
                words::TextSaysLead {
                    text: d.text_domain,
                    target: d.target_domain,
                },
            ));
        }
        Some(status)
    }

    /// "Pas pour les agents"'s choices: this mail, its sender, its domain.
    fn popover_described(&self, lang: Lang, acts: &mut Acts<Msg>) -> Node {
        let mut group = Node::new(
            "reader:apart-choices",
            Role::Group,
            words::NOT_FOR_AGENTS.get(lang),
        );
        for (key, label, apart) in self.apart_choices(lang) {
            let choice = Node::new(key, Role::Button, label);
            group = group.child(acts.click(choice, Msg::ApartChosen(apart)));
        }
        group
    }

    /// The deceptive link's sheet, while it shows: a modal dialog.
    pub fn link_sheet_accessible(&self, lang: Lang, acts: &mut Acts<Msg>) -> Option<Node> {
        let sheet = self.sheet.as_ref()?;
        let anyway = Node::new("link-sheet:open", Role::Button, sheet.anyway(lang));
        let close = Node::new(
            "link-sheet:close",
            Role::Button,
            words::DO_NOT_OPEN.get(lang),
        );
        Some(
            Node::new("link-sheet", Role::Dialog, words::LINK_TITLE.get(lang)).children([
                Node::new(
                    "link-sheet:shows",
                    Role::Label,
                    join(&[words::LINK_SHOWS.get(lang), &sheet.text]),
                ),
                Node::new(
                    "link-sheet:leads",
                    Role::Label,
                    join(&[words::LINK_LEADS.get(lang), &sheet.target]),
                ),
                acts.click(anyway, Msg::OpenAnyway),
                acts.click(close, Msg::CloseSheet),
            ]),
        )
    }
}

/// The attachments: each a button that opens it (one that only saves,
/// a program, saves it), named by its name, size and what became of its
/// text.
fn attachments_described(lang: Lang, mail: &Mail, acts: &mut Acts<Msg>) -> Vec<Node> {
    let kinds = match &mail.body {
        Body::Read { content, .. } => Some(&content.kinds),
        _ => None,
    };
    let id = mail.read.id;
    mail.read
        .attachments
        .iter()
        .enumerate()
        .map(|(n, a)| {
            let kind = kinds.and_then(|k| k.get(n));
            let name = files::display_name(a.name.as_deref().unwrap_or_default());
            let (status, _) = text_status(lang, a, kind);
            let node = Node::new(
                format!("attachment:{}:{n}", id.0),
                Role::Button,
                join(&[
                    &said::attachment(lang, name),
                    &number::size(lang, a.size),
                    &status,
                ]),
            );
            match kind {
                Some(kind) if !kind.program => acts.click(node, Msg::OpenAttachment(id, n)),
                Some(_) => acts.click(node, Msg::SaveAttachment(id, n)),
                None => node.disabled(true),
            }
        })
        .collect()
}

/// The `index`-th link of a subtree, in its order: the reader numbers
/// the links it shows as it walks the page.
/// The history's line: the one button of a mail's subtree.
fn first_button(subtree: &TreeUpdate) -> Option<NodeId> {
    subtree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == accesskit::Role::Button)
        .map(|(id, _)| *id)
}

fn nth_link(subtree: &TreeUpdate, index: usize) -> Option<NodeId> {
    subtree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::Link)
        .nth(index)
        .map(|(id, _)| *id)
}
