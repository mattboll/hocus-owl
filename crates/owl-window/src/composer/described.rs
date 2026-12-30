//! The composer for screen readers (window-reading.md, section 13): its
//! fields by their names (De, À, Cc, Cci, Objet, the message) with what
//! they hold, each chip's ✕, the quote folded or not, the files, where
//! the draft is, and its buttons, Envoyer saying why it waits.

use owl_types::address;
use owl_words::{composer as words, number};

use owl_compose::rich::{Colour, Kind, Mark};

use super::rich::{self, Format};
use super::{Composing, Draft, Line, Msg, view::Cx};
use crate::a11y::{Acts, Node, Role, Style, join};

impl Composing {
    /// The composer's node, once its draft is open.
    pub fn accessible(&self, cx: Cx<'_>, acts: &mut Acts<Msg>) -> Option<Node> {
        let draft = self.draft()?;
        let lang = cx.lang;
        let mut group = Node::new("composer", Role::Group, words::NAMED.get(lang));
        if let Some(by) = &draft.by {
            let (bold, rest) = by.said(lang, &cx.clock);
            group = group.child(Node::new(
                "composer:prepared",
                Role::Label,
                join(&[&bold, &rest]),
            ));
        }
        match draft.link().filter(|l| l.sender.picks()) {
            // A link from the desktop: De is a choice until a key is typed.
            Some(link) => {
                let mut choice = Node::new(
                    "composer:from",
                    Role::Button,
                    words::from_choice(lang, cx.name()),
                )
                .value(draft.from.address.clone())
                .expanded(link.sender == super::Sender::Menu);
                if link.sender == super::Sender::Menu {
                    for account in cx.accounts.iter().filter(|a| super::sends(a)) {
                        let address = account.settings.as_ref().map(|s| s.address.as_str());
                        let item = Node::new(
                            format!("composer:from:{}", account.id),
                            Role::Button,
                            join(&[&account.name, address.unwrap_or_default()]),
                        );
                        choice = choice.child(acts.click(item, Msg::From(account.id.clone())));
                    }
                }
                group = group.child(acts.click(choice, Msg::FromMenu));
            }
            None if draft.picks_address() || draft.offer.is_some() => {
                group = group.child(super::sender::accessible(draft, lang, cx.name(), acts));
            }
            None => {
                let from = join(&[
                    draft.from.name.as_deref().unwrap_or_default(),
                    &draft.from.address,
                    &words::only_from(lang, cx.name()),
                ]);
                group = group.child(
                    Node::new("composer:from", Role::Label, words::FROM.get(lang)).value(from),
                );
            }
        }
        for line in Line::ALL.into_iter().filter(|l| draft.shows(*l)) {
            let (label, named) = match line {
                Line::To => (words::TO, words::ADD_TO),
                Line::Cc => (words::CC, words::ADD_CC),
                Line::Bcc => (words::BCC, words::ADD_BCC),
            };
            let key = format!("composer:{line:?}").to_lowercase();
            let mut field = Node::new(key.clone(), Role::Group, label.get(lang));
            for (n, p) in draft.recipients(line).iter().enumerate() {
                let who = join(&[
                    p.name.as_deref().unwrap_or_default(),
                    &p.address,
                    if address::valid(&p.address) {
                        ""
                    } else {
                        words::INCOMPLETE.get(lang)
                    },
                ]);
                let remove = Node::new(
                    format!("{key}:{n}"),
                    Role::Button,
                    words::remove(lang, &who),
                );
                field = field.child(acts.click(remove, Msg::Remove(line, n)));
            }
            field = field.child(
                Node::new(format!("{key}:field"), Role::TextField, named.get(lang))
                    .value(draft.typing(line)),
            );
            if let Some(list) = draft.suggested.as_ref().filter(|s| s.line == line) {
                let mut node = Node::new(
                    format!("{key}:suggestions"),
                    Role::ListBox,
                    words::SUGGESTIONS.get(lang),
                );
                let count = list.people.len();
                for (n, p) in list.people.iter().enumerate() {
                    let who = join(&[p.name.as_deref().unwrap_or_default(), &p.address]);
                    let row = Node::new(format!("{key}:suggestion:{n}"), Role::Row, who)
                        .selected(list.chosen == Some(n))
                        .set(n + 1, count);
                    node = node.child(acts.click(row, Msg::Suggestion(line, n)));
                }
                field = field.child(node);
            }
            group = group.child(field);
        }
        if !(draft.shows(Line::Cc) && draft.shows(Line::Bcc)) {
            let more = Node::new("composer:cc-bcc", Role::Button, words::CC_BCC.get(lang));
            group = group.child(acts.click(more, Msg::CcBcc));
        }
        group = group.child(
            Node::new(
                "composer:subject",
                Role::TextField,
                words::SUBJECT.get(lang),
            )
            .value(draft.subject.clone()),
        );
        if let Some(line) = draft.left_out_line(lang) {
            group = group.child(Node::new("composer:left-out", Role::Label, line));
        }
        for (n, line) in draft.why_lines(lang).into_iter().enumerate() {
            group = group.child(Node::new(format!("composer:why:{n}"), Role::Label, line));
        }
        group = group.child(draft.format_bar_node(cx, acts));
        if let Some(said) = draft.rich.said {
            group = group.child(
                Node::new("composer:format:said", Role::Status, said_words(lang, said)).polite(),
            );
        }
        if let Some(line) = super::view::changed_elsewhere(lang, draft.rich.dropped) {
            group = group.child(Node::new("composer:elsewhere", Role::Label, line));
        }
        group = group.child(draft.text_node(cx));
        if let Some(quote) = &draft.quote {
            let mut node = Node::new("composer:quote", Role::Button, quote.who.clone())
                .expanded(draft.quote_open);
            if draft.quote_open {
                node = node.describe(quote.text.clone());
            }
            group = group.child(acts.click(node, Msg::Quote));
        }
        for a in &draft.attachments {
            let name = join(&[&a.name, &number::size(lang, a.size)]);
            let remove = Node::new(
                format!("composer:file:{}", a.id),
                Role::Button,
                words::remove(lang, &name),
            );
            group = group.child(acts.click(remove, Msg::Detach(a.id)));
        }
        if let Some(said) = draft.said() {
            group = group.child(Node::new("composer:said", Role::Status, said).polite());
        }
        if draft.asks_attachment() {
            group = group.child(
                Node::new(
                    "composer:ask",
                    Role::Status,
                    words::ATTACHMENT_ASK.get(lang),
                )
                .polite(),
            );
            let attach = Node::new(
                "composer:ask:attach",
                Role::Button,
                words::ATTACHMENT_ATTACH.get(lang),
            );
            group = group.child(acts.click(attach, Msg::Attach));
            let send = Node::new("composer:ask:send", Role::Button, words::SEND.get(lang));
            group = group.child(acts.click(send, Msg::Send));
        }
        let (_, kept) = draft.kept(cx);
        group = group.child(Node::new("composer:kept", Role::Status, kept).polite());
        if draft.refused().is_some() {
            let retry = Node::new("composer:retry", Role::Button, words::RETRY.get(lang));
            group = group.child(acts.click(retry, Msg::Retry));
        }
        for (key, label, msg, hot) in [
            ("attach", words::ATTACH, Msg::Attach, None),
            ("discard", words::DISCARD, Msg::Discard, None),
            (
                "close",
                words::CLOSE,
                Msg::Close,
                Some(crate::shortcut::escape(lang)),
            ),
        ] {
            let mut button = Node::new(format!("composer:{key}"), Role::Button, label.get(lang));
            if let Some(k) = hot {
                button = button.shortcut(lang, k);
            }
            group = group.child(acts.click(button, msg));
        }
        let why = draft.why_not(lang, cx.gmail());
        let mut send = Node::new("composer:send", Role::Button, words::SEND.get(lang))
            .disabled(why.is_some() || draft.sending());
        let waits = why.is_some();
        if let Some(why) = why {
            send = send.describe(why);
        }
        let send = send.shortcut(lang, crate::shortcut::send(lang));
        if waits {
            group = group.child(send);
        } else {
            group = group.child(acts.click(send, Msg::Send));
        }
        Some(group)
    }
}

/// A change of format in words: "Gras activé", "Liste à puces
/// désactivée", "Couleur du texte : rouge".
pub(super) fn said_words(lang: owl_words::Lang, said: rich::Said) -> String {
    use rich::Said;
    let (name, on, feminine) = match said {
        Said::Colour(c) => {
            return words::text_colour_is(lang, colour_name(lang, c).to_lowercase());
        }
        Said::Mark(Mark::Bold, on) => (words::BOLD, on, false),
        Said::Mark(Mark::Italic, on) => (words::ITALIC, on, false),
        Said::Mark(Mark::Underline, on) => (words::UNDERLINE, on, false),
        Said::Bullets(on) => (words::BULLETS, on, true),
        Said::Numbers(on) => (words::NUMBERS, on, true),
        Said::Quote(on) => (words::QUOTE_FORMAT, on, true),
        Said::Link(on) => (words::LINK, on, false),
        Said::Plain(true) => (words::PLAIN_TEXT, true, false),
        Said::Plain(false) => (words::FORMATTING, true, true),
    };
    let name = name.get(lang);
    match (on, feminine) {
        (true, false) => words::format_said_on(lang, name),
        (false, false) => words::format_said_off(lang, name),
        (true, true) => words::format_said_on_f(lang, name),
        (false, true) => words::format_said_off_f(lang, name),
    }
}

/// A palette colour's name, or "Automatique".
pub(super) fn colour_name(lang: owl_words::Lang, c: Option<Colour>) -> &'static str {
    match c {
        None => words::AUTOMATIC,
        Some(Colour::Red) => words::RED,
        Some(Colour::Orange) => words::ORANGE,
        Some(Colour::Green) => words::GREEN,
        Some(Colour::Blue) => words::BLUE,
        Some(Colour::Violet) => words::VIOLET,
    }
    .get(lang)
}

impl Draft {
    /// The bar (richer-writing.md 4.3): each toggle's name and state, the
    /// colour at the caret in "Couleur du texte"'s name, "Mise en forme"
    /// or "Texte brut".
    fn format_bar_node(&self, cx: Cx<'_>, acts: &mut Acts<Msg>) -> Node {
        let lang = cx.lang;
        let marks = rich::marks(self.content(), &self.rich);
        let kind = rich::kind(self.content(), &self.rich);
        let plain = self.rich.plain;
        let mut bar = Node::new(
            "composer:format",
            Role::Toolbar,
            words::FORMATTING.get(lang),
        );
        let toggles = [
            (
                "bold",
                words::BOLD,
                "Ctrl+B",
                marks.bold,
                Format::Mark(Mark::Bold),
            ),
            (
                "italic",
                words::ITALIC,
                "Ctrl+I",
                marks.italic,
                Format::Mark(Mark::Italic),
            ),
            (
                "underline",
                words::UNDERLINE,
                "Ctrl+U",
                marks.underline,
                Format::Mark(Mark::Underline),
            ),
            (
                "bullets",
                words::BULLETS,
                "Ctrl+Maj+8",
                matches!(kind, Kind::Bullet(_)),
                Format::Bullets,
            ),
            (
                "numbers",
                words::NUMBERS,
                "Ctrl+Maj+7",
                matches!(kind, Kind::Numbered(_)),
                Format::Numbers,
            ),
            (
                "link",
                words::LINK,
                "Ctrl+K",
                marks.link.is_some(),
                Format::Link,
            ),
            (
                "quote",
                words::QUOTE_FORMAT,
                "Ctrl+Maj+9",
                kind == Kind::Quote,
                Format::Quote,
            ),
        ];
        for (n, (key, name, shortcut, on, format)) in toggles.into_iter().enumerate() {
            let node = Node::new(
                format!("composer:format:{key}"),
                Role::ToggleButton,
                name.get(lang),
            )
            .checked(on && !plain)
            .disabled(plain)
            .shortcut(lang, shortcut);
            bar = bar.child(if plain {
                node
            } else {
                acts.click(node, Msg::Format(format))
            });
            if n == 2 {
                let colour = Node::new(
                    "composer:format:colour",
                    Role::Button,
                    words::text_colour_is(lang, colour_name(lang, marks.colour).to_lowercase()),
                )
                .expanded(self.rich.palette.is_some())
                .disabled(plain);
                bar = bar.child(if plain {
                    colour
                } else {
                    acts.click(colour, Msg::Palette)
                });
                if let Some(at) = self.rich.palette {
                    let mut menu = Node::new(
                        "composer:format:palette",
                        Role::ListBox,
                        words::TEXT_COLOUR.get(lang),
                    );
                    let choices = std::iter::once(None).chain(Colour::ALL.into_iter().map(Some));
                    for (i, c) in choices.enumerate() {
                        let choice = Node::new(
                            format!("composer:format:palette:{i}"),
                            Role::Row,
                            colour_name(lang, c),
                        )
                        .selected(i == at)
                        .checked(marks.colour == c)
                        .set(i + 1, Colour::ALL.len() + 1);
                        menu = menu.child(acts.click(choice, Msg::Format(Format::Colour(c))));
                    }
                    bar = bar.child(menu);
                }
            }
        }
        // "Vérifier l'orthographe", for this mail (gmail-misses.md 5.2);
        // plain text keeps it. Its menu, open on a misspelt word.
        let spell = Node::new(
            "composer:format:spell",
            Role::ToggleButton,
            words::SPELL_CHECK.get(lang),
        )
        .checked(!self.spell.off);
        bar = bar.child(acts.click(spell, Msg::SpellSwitch));
        if let Some(m) = &self.spell.menu {
            let mut menu = Node::new("composer:spell:menu", Role::ListBox, m.word.clone());
            let suggestions = m.suggestions.clone().unwrap_or_default();
            let rows = suggestions.len() + 1;
            let names = suggestions
                .into_iter()
                .chain([words::SPELL_ADD.get(lang).to_owned()]);
            for (i, name) in names.enumerate() {
                let row = Node::new(format!("composer:spell:{i}"), Role::Row, name)
                    .selected(i == m.row)
                    .set(i + 1, rows);
                menu = menu.child(acts.click(row, Msg::SpellPick(i)));
            }
            bar = bar.child(menu);
        }
        // "Mise en forme" and "Texte brut", the one on chosen, as the bar
        // shows them.
        let modes = [
            ("composer:format:formatting", words::FORMATTING, false),
            ("composer:format:plain", words::PLAIN_TEXT, true),
        ];
        for (n, (key, words, mode)) in modes.into_iter().enumerate() {
            let choice = Node::new(key, Role::RadioButton, words.get(lang))
                .checked(plain == mode)
                .set(n + 1, 2);
            bar = bar.child(acts.click(choice, Msg::Plain(mode)));
        }
        bar
    }

    /// The text as runs, one for each stretch in one format, linked on
    /// their line (spike 13), with the caret; a run's colour said by its
    /// name, a list's or a quote's line by its kind.
    fn text_node(&self, cx: Cx<'_>) -> Node {
        let lang = cx.lang;
        let mut field = Node::new(
            "composer:text",
            Role::TextField,
            words::TEXT_NAMED.get(lang),
        )
        .value(self.text());
        if self.rich.plain {
            return field;
        }
        let content = self.content();
        let caret = content.cursor().position;
        let link = cx.look.accent.text;
        let lines: Vec<String> = content.lines().map(|l| l.text.into_owned()).collect();
        let last = lines.len().saturating_sub(1);
        let mut runs = Vec::new();
        let mut at_caret = None;
        for (i, text) in lines.iter().enumerate() {
            let line = self.rich.formats.lines.get(i);
            let mut cuts = vec![0, text.len()];
            for r in line.map(|l| l.runs.as_slice()).unwrap_or_default() {
                cuts.extend([r.range.start.min(text.len()), r.range.end.min(text.len())]);
            }
            cuts.sort_unstable();
            cuts.dedup();
            let pieces: Vec<(usize, usize)> = if text.is_empty() {
                vec![(0, 0)]
            } else {
                cuts.windows(2).map(|w| (w[0], w[1])).collect()
            };
            let end = pieces.len() - 1;
            for (k, (a, b)) in pieces.into_iter().enumerate() {
                let marks = line
                    .and_then(|l| {
                        l.runs
                            .iter()
                            .find(|r| r.range.start <= a && b <= r.range.end && a < b)
                    })
                    .map(|r| r.marks.clone())
                    .unwrap_or_default();
                let mut value = text.get(a..b).unwrap_or_default().to_owned();
                if k == end && i < last {
                    value.push('\n');
                }
                if caret.line == i && a <= caret.column && (caret.column < b || k == end) {
                    let chars = text
                        .get(a..caret.column.min(b))
                        .map_or(0, |t| t.chars().count());
                    at_caret = Some((runs.len(), chars));
                }
                let colour = if marks.link.is_some() {
                    Some(link)
                } else {
                    marks.colour.map(rich::hl::colour)
                };
                let style = Style {
                    bold: marks.bold,
                    italic: marks.italic,
                    underline: marks.underline || marks.link.is_some(),
                    colour: colour.map(|c| {
                        let [r, g, b, _] = c.into_rgba8();
                        [r, g, b]
                    }),
                };
                let mut said = Vec::new();
                if k == 0 {
                    let kind = line.map_or(Kind::Para, |l| l.kind);
                    match kind {
                        Kind::Bullet(_) => said.push(words::BULLETS.get(lang)),
                        Kind::Numbered(_) => said.push(words::NUMBERS.get(lang)),
                        Kind::Quote => said.push(words::QUOTE_FORMAT.get(lang)),
                        Kind::Para => {}
                    }
                }
                if marks.colour.is_some() {
                    said.push(colour_name(lang, marks.colour));
                }
                let mut run = Node::run(format!("composer:text:{}", runs.len()), value, style);
                if !said.is_empty() {
                    run = run.describe(said.join(", "));
                }
                if let Some(address) = &marks.link {
                    run = run.url(address.clone());
                }
                runs.push(run);
            }
        }
        if let Some((run, character)) = at_caret {
            field = field.caret(run, character);
        }
        field.children(runs)
    }
}
