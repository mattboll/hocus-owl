//! The list as the window draws it (the mockup's `.list`): its title and
//! the account's name, then the virtual list of rows, folds and day
//! headers, the group on screen kept at the top as the list scrolls.

use iced::widget::{Space, column, container, row, sensor, stack};
use iced::{Alignment, Element, Length, Padding};
use owl_store::{ApartReason, EntryKind, Pending, RowRead};
use owl_words::when::Day;
use owl_words::{Lang, apart, date, list as words, triage, when};

use super::moves::{Gone, Posed};
use super::{Days, Item, List, Message, Piece, Place, Spot, piece_of, scrollable_id};
use crate::clock::Clock;
use crate::fonts;
use crate::later::{self, From, Picker};
use crate::theme::Look;
use crate::triage::{Act, BatchTools, Offers, Tools, grouped};
use crate::ui::motion::Glow;
use crate::ui::{self, Icon, chip, day_header};

/// The list's width (section 4).
pub const WIDTH: f32 = 400.0;
/// The line at its right, between it and the reader.
pub const LINE: f32 = 1.0;
/// Its title's height.
const HEAD: f32 = 41.0;

/// The list's pane, or the search's in its place: `content` at the list's
/// width, or filling a narrow window, and its line at the right. While a
/// line is `open`, that edge takes the account's colour, drawn under the
/// lines so the open band covers it at its height (opening.md, section
/// 6.4.2): band, edge and reader read as one shape.
pub fn pane<'a, M: 'a>(
    look: Look,
    fill: bool,
    open: bool,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let win = look.t.win;
    let (edge, width) = if open {
        (look.marks().brim, OPEN_LINE)
    } else {
        (look.t.div, LINE)
    };
    let ground = container(
        container(Space::new().width(width).height(Length::Fill)).style(move |_| {
            container::Style {
                background: Some(edge.into()),
                ..container::Style::default()
            }
        }),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::End)
    .style(move |_| container::Style {
        background: Some(win.into()),
        ..container::Style::default()
    });
    stack![ground, container(content).height(Length::Fill)]
        .width(if fill {
            Length::Fill
        } else {
            Length::Fixed(WIDTH + LINE)
        })
        .height(Length::Fill)
        .into()
}

/// The list's edge while a line is open (`.list:has(.open)`).
const OPEN_LINE: f32 = 1.5;

/// A list's title and its account's name, what `right` holds at its right
/// end (`.lh`).
pub(crate) fn head<'a, M: 'a>(
    look: Look,
    title: &str,
    account: &str,
    right: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    let t = look.t;
    let title = row![
        ui::text(title.to_owned())
            .size(16.0)
            .font(fonts::MANROPE_EXTRABOLD)
            .color(t.text),
        ui::text(account.to_owned())
            .size(12.0)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(t.faint),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut line = row![title, Space::new().width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    for part in right {
        line = line.push(part);
    }
    // 10 + 23.2 + 8, rounded: the list below starts on a whole pixel,
    // where the folds' pieces meet without a seam.
    container(line)
        .padding(Padding::default().left(12.0).right(12.0).top(10.0))
        .height(HEAD)
        .into()
}

impl Place {
    /// Its name: the list's title, the sidebar's place.
    pub fn title(self, lang: Lang) -> &'static str {
        match self {
            Place::Inbox => words::INBOX.get(lang),
            Place::Sent => words::SENT.get(lang),
            Place::AllMail => words::ALL_MAIL.get(lang),
            Place::SetApart => words::SET_APART.get(lang),
            Place::Later => owl_words::later::TITLE.get(lang),
            Place::Drafts => words::DRAFTS.get(lang),
            Place::Outbox => words::OUTBOX.get(lang),
            // The gesture's own word: one name a thing.
            Place::Trash => triage::TRASH.get(lang),
            Place::Spam => words::SPAM.get(lang),
        }
    }
}

impl Days {
    /// Its header's title, and what shows at its right: today's date;
    /// Plus tard's label (`root`, as the store names it).
    pub fn words(
        self,
        lang: Lang,
        today: Day,
        root: Option<&str>,
    ) -> (&'static str, Option<String>) {
        match self {
            Days::Later => (
                owl_words::later::SET_ASIDE.get(lang),
                root.map(|root| owl_words::later::label(lang, root)),
            ),
            Days::Today => (
                date::header::TODAY.get(lang),
                Some(when::long_day(lang, today, today)),
            ),
            Days::Yesterday => (date::header::YESTERDAY.get(lang), None),
            Days::ThisWeek => (date::header::THIS_WEEK.get(lang), None),
            Days::Earlier => (date::header::EARLIER.get(lang), None),
        }
    }
}

pub(crate) fn reason(lang: Lang, reason: ApartReason) -> &'static str {
    match reason {
        ApartReason::Secret => apart::SECRET.get(lang),
        ApartReason::Confidential => apart::CONFIDENTIAL.get(lang),
        ApartReason::Sender => apart::SENDER.get(lang),
        ApartReason::ByHand => apart::BY_HAND.get(lang),
        ApartReason::Unsure => apart::UNSURE.get(lang),
        ApartReason::Unchecked => apart::UNCHECKED.get(lang),
    }
}

/// What the list's view reads besides the list.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub look: Look,
    pub lang: Lang,
    /// The account's name, beside the title.
    pub account: &'a str,
    /// A Gmail account: "plus sur Gmail", else "plus sur le serveur".
    pub gmail: bool,
    /// The window is narrow: the list fills it (section 4).
    pub fill: bool,
    /// The Plus tard picker, when open: hung under its row or the batch
    /// bar's button.
    pub picker: Option<&'a Picker>,
    /// What the account's server lets the window offer.
    pub offers: Offers,
    /// The account's drafts here: a row's "brouillon en cours".
    pub drafts: Option<&'a crate::sending::Kept>,
    /// The account's copy is still listing its mail: an empty inbox is
    /// not yet one (smoothness.md, section 3.2).
    pub filling: bool,
    /// "Se désabonner" is offered: the account writes. The mails whose
    /// unsubscribing is held show none.
    pub unsubscribe: Option<&'a std::collections::HashSet<owl_types::LocalId>>,
}

impl List {
    pub fn view<'a>(&'a self, cx: Context<'a>) -> Element<'a, Message> {
        let look = cx.look;
        let t = look.t;
        let mut right: Vec<Element<'a, Message>> = Vec::new();
        if self.conversations().next().is_some() {
            let all = self.all_checked();
            if all && self.over_most() {
                right.push(
                    ui::text(triage::NEWEST.get(cx.lang))
                        .size(12.0)
                        .color(t.faint)
                        .into(),
                );
            }
            let words = if all {
                triage::UNCHECK_ALL
            } else {
                triage::CHECK_ALL
            };
            right.push(ui::check_all(
                look,
                words.get(cx.lang),
                all,
                Message::CheckAll,
            ));
        }
        let head = head(look, self.place.title(cx.lang), cx.account, right);
        let body: Element<'a, Message> = if self.asleep(cx.filling) {
            container(ui::asleep(look, self.width, self.settling()))
                .center(Length::Fill)
                .into()
        } else {
            ui::virtual_list(
                look,
                scrollable_id(),
                &self.heights,
                self.on_screen(),
                |i| self.item(cx, i),
                |viewport| Message::Scrolled {
                    offset: viewport.absolute_offset().y,
                    height: viewport.bounds().height,
                },
                self.motion.still,
            )
        };
        let body = sensor(body)
            .on_show(Message::Resized)
            .on_resize(Message::Resized);
        let mut list = stack![body];
        if let Some(sticky) = self.sticky(cx) {
            list = list.push(sticky);
        }
        let mut parts = column![head];
        if let Some(batch) = self.batch(cx.offers) {
            let picker = cx
                .picker
                .filter(|p| p.from == From::Batch)
                .map(|p| p.view(look, cx.lang, &self.clock, Message::Later));
            parts = parts.push(batch_bar(look, cx.lang, batch, picker));
        }
        pane(cx.look, cx.fill, self.opened.is_some(), parts.push(list))
    }

    /// The batch bar while conversations are checked, for the view and
    /// for screen readers.
    pub(crate) fn batch(&self, offers: Offers) -> Option<Batch<Message>> {
        let checked = self.checked();
        if checked.is_empty() {
            return None;
        }
        let rows: Vec<&RowRead> = checked.iter().filter_map(|id| self.row_of(*id)).collect();
        Some(Batch::new(
            checked.len(),
            &rows,
            offers,
            |act| Message::Act(act, None),
            [
                Message::Later(later::Msg::Open(From::Batch)),
                Message::Trash,
                Message::Uncheck,
                Message::Later(later::Msg::Close),
            ],
        ))
    }

    /// The group of the first item on screen, over the list's top; pushed
    /// up by the next header as it comes.
    fn sticky<'a>(&'a self, cx: Context<'a>) -> Option<Element<'a, Message>> {
        if self.offset <= 0.0 {
            return None;
        }
        let (item, room) = day_header::sticky_at(&self.heights, &self.days, self.offset)?;
        let Item::Day(days) = self.items[item] else {
            return None;
        };
        let (title, aside) = days.words(cx.lang, self.today, self.listing.later_root.as_deref());
        Some(day_header::sticky(cx.look, title, aside, room))
    }

    /// Item `i`, where what moves is now (opening.md, section 6.1).
    fn item<'a>(&'a self, cx: Context<'a>, i: usize) -> Element<'a, Message> {
        let item = self.items[i];
        if !self.moves().moving() || matches!(item, Item::Day(_)) {
            return self.still(cx, i);
        }
        let now = self.motion_now();
        let (posed, inert) = match item {
            Item::Gone(g, piece) => (
                Some(Posed {
                    pose: self.moves().ghost(g, piece, now),
                    glow: 0.0,
                }),
                true,
            ),
            _ => (
                self.entering_key(item)
                    .and_then(|key| self.moves().entering(&key, piece_of(item), now)),
                false,
            ),
        };
        let Some(Posed { pose, glow }) = posed else {
            return self.still(cx, i);
        };
        let height = self.heights.height(i);
        // Faded out, it is only the room it keeps while that closes.
        if pose.opacity <= 0.0 {
            return Space::new().width(Length::Fill).height(height).into();
        }
        let look = cx.look;
        let row = matches!(item, Item::Row(_) | Item::Gone(_, Piece::Row));
        let mut moved =
            ui::moving(container(self.still(cx, i)).height(height)).pose(pose, look.t.win);
        if row {
            let wash = Glow {
                ground: look.accent.bg,
                line: look.accent.line,
                radius: 0.0,
                // Edge to edge, as the row.
                inset: Padding::default(),
                over: false,
            };
            moved = moved.glow(wash, glow);
        }
        if pose.height < 1.0 {
            moved = moved.clip();
        }
        if inert {
            moved = moved.inert();
        }
        moved.into()
    }

    /// Item `i`, standing still.
    fn still<'a>(&'a self, cx: Context<'a>, i: usize) -> Element<'a, Message> {
        let look = cx.look;
        let height = self.heights.height(i);
        let content: Element<'a, Message> = match self.items[i] {
            Item::Day(days) => {
                let (title, aside) =
                    days.words(cx.lang, self.today, self.listing.later_root.as_deref());
                return day_header::in_list(look, title, aside);
            }
            Item::Row(n) => {
                let row = match self.listing.entries.get(n).map(|e| e.kind) {
                    Some(EntryKind::Conversation { newest, .. }) => self.rows.get(&newest),
                    _ => None,
                };
                match row {
                    Some(row) => self.row(cx, row),
                    None => Space::new().width(Length::Fill).height(height).into(),
                }
            }
            Item::Head(f) => {
                let Some(fold) = self.listing.folds.get(f) else {
                    return Space::new().height(height).into();
                };
                return self.head_piece(cx, fold, false);
            }
            Item::Mail(f, m) => {
                let Some(fold) = self.listing.folds.get(f) else {
                    return Space::new().height(height).into();
                };
                return self.mail_piece(cx, fold, m);
            }
            Item::End(_) => return ui::fold_end(look),
            Item::Gone(g, piece) => match (self.moves().ghosts.get(g).map(|g| &g.gone), piece) {
                (Some(Gone::Row { row, .. }), _) => self.row(cx, row),
                (Some(Gone::Fold { fold, .. }), Piece::Head) => {
                    return self.head_piece(cx, fold, true);
                }
                (Some(Gone::Fold { fold, .. }), Piece::Mail(m)) => {
                    return self.mail_piece(cx, fold, m);
                }
                (Some(Gone::Fold { .. }), _) => return ui::fold_end(look),
                (None, _) => return Space::new().height(height).into(),
            },
        };
        // The entry said its height: the row keeps to it, whatever its data
        // says until the entries are read again.
        container(content).height(height).clip(true).into()
    }

    /// A fold's head; `leaving`, archived whole and going.
    fn head_piece<'a>(
        &'a self,
        cx: Context<'a>,
        fold: &'a owl_store::Fold,
        leaving: bool,
    ) -> Element<'a, Message> {
        let spot = Spot::Fold(fold.source.clone());
        let focused = self.cursor.as_ref() == Some(&spot);
        let open = if leaving {
            self.ghost_open(&fold.source)
        } else {
            self.open_folds.contains(&fold.source)
        };
        let piece = ui::fold_head(
            cx.look,
            &fold.title,
            fold.mails.len() as u64,
            fold_line(fold),
        )
        .unread(fold.unread)
        .open(open)
        .cursor(!leaving && self.cursor.as_ref() == Some(&spot))
        .leaving(leaving)
        .on_press(Message::Press(spot));
        let piece = if cx.offers.archive {
            piece.archive(
                triage::ARCHIVE.get(cx.lang),
                Message::ArchiveFold(fold.source.clone()),
            )
        } else {
            piece
        };
        // On hover, on the focused head, always on the open one.
        let shows = open || focused || self.hovered.as_deref() == Some(fold.source.as_str());
        let piece = match unsubscribe_offer(
            cx,
            fold.mails.first().map(|m| m.message),
            fold.unsubscribe.way.as_ref(),
        ) {
            Some(message) if !leaving && shows => {
                piece.unsubscribe(owl_words::unsubscribe::BUTTON.get(cx.lang), message)
            }
            _ => piece,
        };
        let piece = match fold.unsubscribe.left {
            Some(left) => piece.left(left_words(cx.lang, &self.clock, left), left.since > 0),
            None => piece,
        };
        if leaving {
            return piece.into();
        }
        iced::widget::mouse_area(piece)
            .on_enter(Message::Hover(Some(fold.source.clone())))
            .on_exit(Message::Hover(None))
            .into()
    }

    /// A fold's mail `m`, opened.
    fn mail_piece<'a>(
        &'a self,
        cx: Context<'a>,
        fold: &'a owl_store::Fold,
        m: usize,
    ) -> Element<'a, Message> {
        let mail = fold.mails.get(m);
        let row = mail.and_then(|mail| self.rows.get(&mail.message));
        let piece = match (mail, row) {
            (Some(mail), Some(row)) => {
                let spot = Spot::Mail(mail.message);
                let time = when::short(cx.lang, self.clock.local(row.date), self.today);
                ui::fold_mail(cx.look, &row.who, &row.subject, time)
                    .unread(row.unread)
                    .open(self.opened.is_some_and(|o| o.message == mail.message))
                    .cursor(self.cursor.as_ref() == Some(&spot))
                    .on_press(Message::Press(spot))
            }
            // Not read yet: its line, empty.
            _ => ui::fold_mail(cx.look, "", "", ""),
        };
        piece.into()
    }

    /// A fold leaving was open.
    fn ghost_open(&self, source: &str) -> bool {
        self.moves()
            .ghosts
            .iter()
            .any(|g| matches!(&g.gone, Gone::Fold { fold, open: true } if fold.source == source))
    }

    fn row<'a>(&'a self, cx: Context<'a>, row: &'a RowRead) -> Element<'a, Message> {
        let time = when::short(cx.lang, self.clock.local(shown_at(row)), self.today);
        let spot = Spot::Conversation(row.conversation);
        let r = conversation_row(
            cx.look,
            cx.lang,
            row,
            time,
            Shown {
                sent: self.place == Place::Sent,
                gmail: cx.gmail,
                reasons: self.place == Place::SetApart,
            },
            &self.clock,
        )
        .open(
            self.opened
                .is_some_and(|o| o.conversation == row.conversation),
        )
        .cursor(self.cursor.as_ref() == Some(&spot))
        .check(
            self.is_checked(row.conversation),
            !self.checked.is_empty(),
            check_hint(cx.lang),
            Message::Check {
                conversation: row.conversation,
                range: false,
            },
        );
        let r = match cx.drafts.and_then(|k| k.draft_in(row.conversation)) {
            Some(draft) => r
                .chip_pressed(
                    chip::Kind::Draft,
                    match draft.agent {
                        Some(_) => words::AGENT_DRAFT.get(cx.lang),
                        None => words::DRAFT.get(cx.lang),
                    },
                    Message::OpenDraft {
                        draft: draft.id,
                        conversation: row.conversation,
                    },
                )
                .tagline(Some(words::draft_saved(
                    cx.lang,
                    saved_when(cx.lang, &self.clock, draft.saved_at),
                ))),
            None => r,
        };
        let r = with_actions(
            cx.lang,
            r,
            row,
            |act| Message::Act(act, Some(row.conversation)),
            Message::Later(later::Msg::Open(From::Row(row.conversation))),
            cx.offers,
        );
        let r = match unsubscribe_offer(cx, Some(row.message), row.unsubscribe.as_ref()) {
            Some(message) => r.worded_action(
                owl_words::unsubscribe::BUTTON.get(cx.lang),
                ui::Icon::Unsubscribe,
                message,
            ),
            None => r,
        };
        let r = r.on_press(Message::Press(spot));
        match cx.picker.filter(|p| p.from == From::Row(row.conversation)) {
            Some(picker) => ui::anchored(
                r,
                Some(picker.view(cx.look, cx.lang, &self.clock, Message::Later)),
                Message::Later(later::Msg::Close),
            )
            .into(),
            None => r.into(),
        }
    }
}

/// "Se désabonner"'s press for `message`'s `way`, when offered: the
/// account writes and no unsubscribing of it is held.
fn unsubscribe_offer(
    cx: Context<'_>,
    message: Option<owl_types::LocalId>,
    way: Option<&owl_facts::Unsubscribe>,
) -> Option<Message> {
    let (held, message, way) = (cx.unsubscribe?, message?, way?);
    (!held.contains(&message)).then(|| Message::Unsubscribe(message, way.clone()))
}

/// "Désabonné le 14 nov., 2 mails depuis" (gmail-misses.md section 1.3).
pub fn left_words(lang: Lang, clock: &Clock, left: owl_store::Unsubscribed) -> String {
    use owl_words::unsubscribe as words;
    let day = when::date(lang, clock.local(left.at).day, clock.today());
    if left.since == 0 {
        words::left(lang, day)
    } else {
        words::left_since(
            lang,
            words::LeftSince {
                n: crate::triage::grouped(lang, left.since),
                day,
            },
        )
    }
}

/// When a draft was saved, as its row says it: "8:52" today, else "hier
/// 17:48".
pub(crate) fn saved_when(lang: Lang, clock: &Clock, at: i64) -> String {
    let at = clock.local(at);
    let today = clock.today();
    if at.day >= today {
        when::time(lang, at)
    } else {
        format!("{} {}", when::short(lang, at, today), when::time(lang, at))
    }
}

/// When a row says it came: back in the inbox, when it came back (the
/// mockup's), else its newest mail's date.
pub(crate) fn shown_at(row: &RowRead) -> i64 {
    row.back.map_or(row.date, |back| back.at)
}

/// A fold's line under its title (triage.md, section 7): the labels
/// agents put on its mails, counted, in their own words, then its source.
pub(crate) fn fold_line(fold: &owl_store::Fold) -> String {
    let mut parts: Vec<String> = fold
        .labels
        .iter()
        .map(|(label, n)| format!("{label} {n}"))
        .collect();
    parts.push(fold.source.clone());
    parts.join(" · ")
}

/// The first gesture of the batch bar for `rows` checked: "Remettre"
/// when all are in the trash, "Remettre dans la boîte" when none is in
/// the inbox, else "Ranger".
pub(crate) fn first_act(rows: &[&RowRead]) -> Act {
    if rows.is_empty() {
        Act::Archive
    } else if rows.iter().all(|r| r.spam) {
        Act::NotSpam
    } else if rows.iter().all(|r| r.trashed) {
        Act::Untrash
    } else if rows.iter().all(|r| !r.inbox) {
        Act::ToInbox
    } else {
        Act::Archive
    }
}

/// A row's actions on hover (section 6): "Ranger", or "Remettre
/// dans la boîte" out of the inbox; Plus tard (its picker); "Lu", or "Non
/// lu" once read. In the Trash, "Remettre" alone (section 11). Each says
/// its words and key on hover (daily-use.md, section 9).
pub(crate) fn with_actions<Message>(
    lang: Lang,
    mut r: ui::row::Row<Message>,
    row: &RowRead,
    act: impl Fn(Act) -> Message,
    later: Message,
    offers: Offers,
) -> ui::row::Row<Message> {
    let button = |r: ui::row::Row<Message>, a: Act| {
        let face = a.face(lang);
        let hint = ui::hint(face.words);
        let hint = match face.key {
            Some(key) => hint.key(key),
            None => hint,
        };
        r.action(face.icon, hint, act(a))
    };
    let tools = Tools::of(row, offers);
    if let Some(moving) = tools.moving {
        r = button(r, moving);
    }
    if tools.later {
        let hint = ui::hint(owl_words::later::TITLE.get(lang)).key(crate::shortcut::LATER);
        r = r.action(Icon::Clock, hint, later);
    }
    if !tools.marks {
        return r;
    }
    button(r, if row.unread { Act::Read } else { Act::Unread })
}

/// A row's box says "Cocher `x`" on hover.
pub(crate) fn check_hint(lang: Lang) -> ui::Hint {
    ui::hint(triage::CHECK_TIP.get(lang)).key(crate::shortcut::CHECK)
}

/// The batch bar while conversations are checked (section 6): how many,
/// the first gesture, what the accounts checked offer, and what each
/// button sends. The list and the search each build theirs in one place
/// (their `batch`), drawn by [`batch_bar`] and said to screen readers by
/// `described::batch_bar`.
pub(crate) struct Batch<M> {
    pub n: u64,
    /// "Ranger", "Remettre dans la boîte" or "Remettre".
    pub first: Act,
    /// What the accounts checked let the window offer.
    pub offers: Offers,
    /// A gesture sent at once.
    pub act: fn(Act) -> M,
    /// "Plus tard": its picker.
    pub later: M,
    /// "Corbeille": its sheet.
    pub trash: M,
    pub uncheck: M,
    /// The picker's close, when open from the bar.
    pub close: M,
}

impl<M> Batch<M> {
    /// The bar for `rows`, those of the `n` checked the window has read.
    pub(crate) fn new(
        n: usize,
        rows: &[&RowRead],
        offers: Offers,
        act: fn(Act) -> M,
        [later, trash, uncheck, close]: [M; 4],
    ) -> Batch<M> {
        Batch {
            n: n as u64,
            first: first_act(rows),
            offers,
            act,
            later,
            trash,
            uncheck,
            close,
        }
    }

    /// What it offers: what it draws, and what the keys over the rows
    /// checked do.
    pub(crate) fn tools(&self) -> BatchTools {
        BatchTools::of(self.first, self.offers)
    }
}

/// The bar over a list: how many, the first gesture, "Lu", "Plus tard"
/// (`picker` hung under it when open from the bar), "Corbeille",
/// "Décocher"; what [`BatchTools`] leaves of them.
pub(crate) fn batch_bar<'a, M: Clone + 'a>(
    look: Look,
    lang: Lang,
    batch: Batch<M>,
    picker: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let Batch {
        n,
        first,
        offers,
        act,
        later,
        trash,
        uncheck,
        close,
    } = batch;
    // In Spam: "Pas un spam", "Lu", "Décocher" (spam.md, section 5). In the
    // Trash: "Remettre", "Décocher" (triage.md, section 11).
    let BatchTools {
        first,
        read,
        later: later_offered,
        trash: trash_offered,
        report,
    } = BatchTools::of(first, offers);
    let first = first.map(|a| {
        let face = a.face(lang);
        let button = ui::button(look, face.words)
            .small()
            .primary()
            .icon(face.icon)
            .on_press(act(a));
        match face.key {
            Some(key) => button.tip_key(key),
            None => button,
        }
    });
    let later = ui::button(look, owl_words::later::TITLE.get(lang))
        .small()
        .tip_key(crate::shortcut::LATER)
        .on_press(later);
    let later: Element<'a, M> = match picker {
        Some(picker) => ui::anchored(later, Some(picker), close).into(),
        None => later.into(),
    };
    let mut bar = ui::batch(look, triage::checked(lang, grouped(lang, n)));
    if let Some(first) = first {
        bar = bar.action(first);
    }
    if read {
        bar = bar.action(
            ui::button(look, triage::READ.get(lang))
                .small()
                .tip_key(crate::shortcut::read(lang))
                .on_press(act(Act::Read)),
        );
    }
    if later_offered {
        bar = bar.action(later);
    }
    if trash_offered {
        bar = bar.action(
            ui::button(look, triage::TRASH.get(lang))
                .small()
                .kind(ui::button::Kind::GhostWarning)
                .tip_key(crate::shortcut::TRASH)
                .on_press(trash),
        );
    }
    if report {
        bar = bar.action(
            ui::button(look, triage::SPAM.get(lang))
                .small()
                .kind(ui::button::Kind::GhostWarning)
                .icon(Icon::Spam)
                .tip(triage::REPORT_SPAM.get(lang))
                .tip_key(crate::shortcut::SPAM)
                .on_press(act(Act::Spam)),
        );
    }
    bar.action(
        ui::button(look, triage::UNCHECK.get(lang))
            .small()
            .ghost()
            .on_press(uncheck),
    )
    .into()
}

/// How a list shows its rows.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Shown {
    /// Sent's: "À : <nom>", the recipient's face.
    pub sent: bool,
    /// A Gmail account's: "plus sur Gmail", else "plus sur le serveur".
    pub gmail: bool,
    /// "Pas pour les agents"'s: why, after its chip.
    pub reasons: bool,
}

/// What a list's row shows of `row`, at `time`: the kit's row, for the
/// list to say whether it is open, where the keys are and what a press
/// does (the lists' and the search's).
pub(crate) fn conversation_row<Message>(
    look: Look,
    lang: Lang,
    row: &RowRead,
    time: String,
    shown: Shown,
    clock: &Clock,
) -> ui::row::Row<Message> {
    let (who, face) = match (&row.to, shown.sent) {
        (Some(to), true) => (words::to(lang, to), to.as_str()),
        _ => (row.who.clone(), row.who.as_str()),
    };
    let mut r = ui::conversation_row(look, who, time)
        .avatar(face)
        .automated(row.automated && !shown.sent)
        .count(row.messages)
        .subject(row.subject.as_str())
        .snippet(row.snippet.clone())
        .unread(row.unread)
        .important(row.important)
        .suspect(row.suspect.then(|| words::SUSPECT.get(lang).to_owned()));
    if row.headers_only {
        r = r.not_copied(words::NOT_COPIED.get(lang));
    }
    // Back first, its line after it, as the mockup; "Pas pour les agents"
    // keeps its reasons' line where it shows them.
    let reasons = shown.reasons && !row.apart.is_empty();
    if let Some(back) = row.back {
        let (words, line) = back_words(lang, back, clock);
        r = r.chip(chip::Kind::Back, words);
        if !reasons {
            r = r.tagline(Some(line));
        }
    }
    if !row.apart.is_empty() {
        r = r.chip(chip::Kind::Apart, words::APART.get(lang));
        if shown.reasons {
            let why: Vec<&str> = row.apart.iter().map(|r| reason(lang, *r)).collect();
            r = r.tagline(Some(why.join(" · ")));
        }
    }
    if row.gone {
        let words = if shown.gmail {
            words::GONE_GMAIL
        } else {
            words::GONE_SERVER
        };
        r = r.chip(chip::Kind::Gone, words.get(lang));
    }
    if row.pending == Some(Pending::Refused) {
        r = r.chip(chip::Kind::Refused, refused_words(lang, shown.gmail));
    }
    if let Some(due) = row.later {
        let when = later::said(lang, clock.local(due), clock.today());
        r = r.chip(chip::Kind::Later, owl_words::later::comes_back(lang, when));
    }
    r.waiting(row.pending == Some(Pending::Waiting))
}

/// A conversation back in the inbox, its chip and the line after it:
/// "revenu" and "prévu 9:00", "revenu en retard" and when it was due, or
/// "de retour dans la boîte" and where it came from.
pub(crate) fn back_words(lang: Lang, back: owl_store::Back, clock: &Clock) -> (String, String) {
    use owl_words::later as w;
    let today = clock.today();
    if back.elsewhere {
        return (
            w::BACK_ELSEWHERE.get(lang).to_owned(),
            w::ELSEWHERE.get(lang).to_owned(),
        );
    }
    let planned = back.planned.unwrap_or(back.at);
    let at = clock.local(planned);
    if back.late {
        (
            w::BACK_LATE.get(lang).to_owned(),
            w::planned_off(lang, later::said(lang, at, today)),
        )
    } else {
        (
            w::BACK.get(lang).to_owned(),
            w::planned(lang, when::time(lang, at)),
        )
    }
}

/// A refused gesture's chip: "pas fait sur Gmail".
pub(crate) fn refused_words(lang: Lang, gmail: bool) -> &'static str {
    if gmail {
        triage::REFUSED_GMAIL.get(lang)
    } else {
        triage::REFUSED_SERVER.get(lang)
    }
}
