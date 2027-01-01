//! The reader's pane (window-reading.md, section 6): the conversation the
//! list opened, its subject, its lines of fact, its messages oldest first
//! (from the mail to read to the last open, the others folded; the page
//! opens on the mail to read, smoothness.md section 5), each body drawn
//! by the reader process and shown as its tiles. What the window says
//! about a mail (its sender, its authentication, its images, its links'
//! targets) is drawn by the window, outside the mail (CONT-12).
//!
//! Nothing is fetched before a gesture: remote images come after "Afficher
//! pour ce mail" (until the window closes) or for a sender the account
//! allows, and only when that mail's DMARC passes and it is not suspect
//! (CONT-07). Every read, every file and every fetch runs off the loop;
//! its result comes back as a [`Msg`].

pub mod anchor;
pub mod aside;
mod described;
pub mod files;
mod finding;
mod flow;
mod found;
mod images;
mod invitations;
mod page;
mod printing;
pub mod process;
mod view;
pub mod web;

pub use printing::failure as print_failure;

pub use described::Described;
pub use finding::{FindMsg, field_id as find_field_id};
pub use found::{Excerpt, Found};
pub use page::PageEvent;
pub use view::Cx;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Subscription, Task};
use owl_link::{AccountRights, Client, FetchNowAnswer, Request as LinkRequest};
use owl_reader::{LaidOut, Request};
use owl_store::{
    AgentsApart, ApartReason, Audience, ConversationId, Important, MessageRead, RowRead, Trust,
};
use owl_types::{AccountId, LocalId};
use owl_words::{Lang, reader as words};
use tokio::sync::mpsc;

use crate::list::Opened;
use crate::stores::{self, Raw, Store};
use crate::theme::Scheme;
use page::Tile;
use process::Hosted;

/// Tiles kept, all mails together (section 6).
pub const TILES_BYTES: usize = 64 << 20;
/// The tiles asked first, when a mail is laid out: what a pane shows.
const FIRST_PAINT: f32 = 2.0 * owl_reader::protocol::TILE_HEIGHT as f32;
/// A press and release this close is a click, not a drag.
const CLICK_SLOP: f32 = 4.0;
/// The double-click time until the desktop says its own: GNOME's default.
pub const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(400);
/// The body's width before the pane says it: a 1280 px window's.
const FIRST_WIDTH: f32 = 555.0;

/// A body's width in a pane this wide: the conversation's column (1100 px
/// at most, 24 px margins), less the heads' indent, up to text's measure
/// (840 px; an HTML mail's page stays at 800 in it): 584 in a pane of 700
/// (#173, opening.md section 6.4.1).
pub fn body_width(pane: f32) -> f32 {
    (pane.min(view::COLUMN) - 2.0 * view::MARGIN - crate::ui::message_head::INDENT)
        .clamp(120.0, owl_reader::protocol::MEASURE as f32)
}

/// The conversation's scrollable.
pub fn scrollable_id() -> Id {
    Id::new("reader")
}

/// The conversation's column, inside its scrollable.
pub fn column_id() -> Id {
    Id::new("reader:column")
}

/// What the reader is given from outside the window.
#[derive(Debug, Clone)]
pub struct Setup {
    /// The reader process, the web, the portals and Downloads.
    pub desktop: crate::desktop::Desktop,
    /// Where an attachment's private copy goes to be opened.
    pub open_dir: PathBuf,
}

/// The reader process, as the window holds it.
#[derive(Debug, Clone)]
enum Process {
    Starting,
    Ready {
        requests: mpsc::UnboundedSender<Request>,
        pid: u32,
    },
    /// It died; another is on its way.
    Down,
}

/// What the store says of the conversation open.
#[derive(Debug, Clone)]
pub struct Read {
    pub messages: Vec<MessageRead>,
    pub trust: Vec<Option<Trust>>,
    /// The row's facts: important, unread, gone, why agents do not read it.
    pub row: Option<RowRead>,
    /// Set apart by hand ("Pas pour les agents" pressed).
    pub by_hand: bool,
    /// Gmail's id of it: its page in Gmail's web.
    pub gm_thrid: Option<u64>,
    /// Why it is important, the first reason that holds (triage.md,
    /// section 9): its line, and "Pas important" on a mark.
    pub important: Option<Important>,
    /// Each message's text's start, for its folded head.
    pub snippets: Vec<Option<String>>,
    /// Opened on a mail in Spam: `messages` are the conversation's in
    /// Spam; else its others (spam.md, section 3).
    pub spam: bool,
    /// Its newest mail's way to unsubscribe and its source left
    /// (gmail-misses.md section 1.2): shown in that mail's head.
    pub unsubscribe: (LocalId, owl_store::UnsubscribeShown),
    /// The calendar invitations' cards, by mail (gmail-misses.md section
    /// 6.2).
    pub invitations: Vec<owl_store::InvitationShown>,
}

/// A mail's text as the reader is given it, and its attachments' kinds.
#[derive(Debug)]
pub struct Content {
    pub display: owl_mime::Display,
    /// By the message's attachments, in order.
    pub kinds: Vec<files::Kind>,
}

/// What a mail's body is, on screen.
#[derive(Debug, Clone)]
pub enum Body {
    /// Being read from the store.
    Waiting,
    HeadersOnly,
    /// Its file is missing or altered: reported.
    Damaged,
    /// Gone from the store, or the store refused.
    Missing,
    /// It does not parse.
    Unreadable,
    Read {
        content: Arc<Content>,
        doc: Option<Doc>,
        /// The reader could not draw it: its text alternative shows.
        fallback: bool,
    },
}

/// A mail laid out by the reader.
#[derive(Debug, Clone)]
pub struct Doc {
    pub id: u64,
    pub width: f32,
    pub laid: Option<Box<LaidOut>>,
    pub tiles: BTreeMap<u32, Tile>,
    pub asked: HashSet<u32>,
}

/// "Le copier maintenant" and what came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchNow {
    Idle,
    Asking,
    /// Asked, not whole yet: the daemon's or the catalogue's words.
    Said(String),
}

/// A mail's remote images, as the window's worker fetched them.
#[derive(Debug, Clone, Default)]
pub enum Images {
    /// None asked, or no longer shown.
    #[default]
    None,
    Fetching,
    /// By URL as the mail wrote them; how many did not come; every URL
    /// asked of the worker, so that a layout listing more (a history
    /// unfolded) fetches only those.
    Fetched {
        images: Vec<(String, Vec<u8>)>,
        failed: usize,
        asked: Vec<String>,
    },
}

/// A message of the conversation.
#[derive(Debug, Clone)]
pub struct Mail {
    pub read: MessageRead,
    pub trust: Option<Trust>,
    pub open: bool,
    pub body: Body,
    /// The `t` view.
    pub plain: bool,
    /// Its remote images, as the window's worker fetched them.
    pub images: Images,
    /// The remote images its layout left out, at most: the line's count.
    pub remote: usize,
    /// Its images show for its sender: the account allows them and the
    /// mail proves its sender.
    pub by_sender: bool,
    pub fetch_now: FetchNow,
    /// What became of an attachment's opening or saving.
    pub notice: Option<String>,
    /// Its quoted history unfolded by a press (smoothness.md, section
    /// 6.3): while the conversation is shown, never stored.
    pub history_open: bool,
}

/// The conversation shown.
#[derive(Debug, Clone)]
pub struct Shown {
    pub account: AccountId,
    store: Store,
    pub conversation: ConversationId,
    pub chosen: LocalId,
    /// `chosen` was named (a search hit, a notification, a mail of the
    /// list): the mail to read.
    named: bool,
    /// The mail to read (smoothness.md, section 5.2), from the first read
    /// on.
    pub to_read: Option<LocalId>,
    /// The page still opens on it: he has not scrolled, clicked or typed.
    pub opening: bool,
    generation: u64,
    pub read: Option<Read>,
    pub mails: Vec<Mail>,
}

/// The mail to read: the one named, when the conversation has it; else
/// the oldest unread; else the last.
pub fn to_read(messages: &[MessageRead], named: Option<LocalId>) -> Option<LocalId> {
    named
        .filter(|n| messages.iter().any(|m| m.id == *n))
        .or_else(|| messages.iter().find(|m| !m.view.seen).map(|m| m.id))
        .or_else(|| messages.last().map(|m| m.id))
}

/// The deceptive link's sheet (CONT-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSheet {
    pub text: String,
    pub target: String,
}

impl LinkSheet {
    /// Its button that goes all the same: to the browser, or, for a
    /// `mailto:` link, to a new message.
    pub fn anyway(&self, lang: Lang) -> &'static str {
        if owl_compose::mailto::is_mailto(&self.target) {
            words::WRITE_ANYWAY.get(lang)
        } else {
            words::OPEN_ANYWAY.get(lang)
        }
    }
}

/// What the status line says of a `mailto:` link (daily-use.md, section
/// 6.2): "Écrire à <adresse>" and the address's domain, or that it does not
/// decode, refused whole. `None` for another link.
pub fn mailto_said(lang: Lang, target: &str) -> Option<(String, String)> {
    if !owl_compose::mailto::is_mailto(target) {
        return None;
    }
    let Ok(link) = owl_compose::mailto(target) else {
        return Some((words::MAILTO_MALFORMED.get(lang).to_owned(), String::new()));
    };
    let to = if link.to.is_empty() {
        &link.cc
    } else {
        &link.to
    };
    let who: Vec<&str> = to.iter().map(|m| m.address.as_str()).collect();
    let domain = to.first().and_then(|m| m.domain()).unwrap_or_default();
    Some((words::write_to(lang, who.join(", ")), domain))
}

/// "Pas pour les agents"'s choices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Apart {
    Mail,
    Sender(String),
    Domain(String),
}

/// The keys the reader takes (section 12).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    /// `t`.
    Plain,
    /// Tab and Shift+Tab: the next or previous link.
    Next,
    Previous,
    /// Enter on a focused link.
    Open,
    /// Ctrl+C.
    Copy,
    /// Space, Page Down, Page Up, ↓, ↑.
    Scroll(f32),
    /// Escape: a sheet or a popover closed.
    Close,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Hosted(Hosted),
    /// A conversation to show, from elsewhere than the list: a search's
    /// result, a mail the list does not hold (spam).
    Show {
        account: AccountId,
        store: Store,
        opened: Opened,
    },
    Read {
        generation: u64,
        /// Boxed: the other messages stay small.
        read: Result<Box<Read>, String>,
    },
    Body {
        generation: u64,
        message: LocalId,
        body: Body,
    },
    Page(u64, PageEvent),
    /// A message's head pressed: folded or opened.
    Toggle(LocalId),
    Key(Key),
    ImagesOnce(LocalId),
    ImagesAlways(LocalId),
    ImagesOff(LocalId),
    Fetched {
        generation: u64,
        message: LocalId,
        images: Vec<(String, Option<Vec<u8>>)>,
    },
    /// The deceptive link opened anyway, or not.
    OpenAnyway,
    CloseSheet,
    FetchNow(LocalId),
    FetchedNow {
        generation: u64,
        message: LocalId,
        answer: Result<FetchNowAnswer, String>,
    },
    OpenAttachment(LocalId, usize),
    SaveAttachment(LocalId, usize),
    Notice {
        generation: u64,
        message: LocalId,
        words: Option<String>,
    },
    /// "Pas pour les agents": its popover, or undone when pressed.
    Apart,
    ApartChosen(Apart),
    ClosePopover,
    /// The page is his: he scrolled, clicked or typed, or it settled on
    /// the mail to read.
    Settled,
    /// He pressed or scrolled in a conversation the window opened by
    /// itself: the window marks it read (triage.md, section 2).
    Touched,
    /// "Réessayer" on a mail the reader could not draw.
    Retry(LocalId),
    OpenInGmail,
    /// An invitation's list of guests, opened or closed.
    Guests(LocalId),
    /// "Ouvrir dans Google Agenda": the event's day, on the account's
    /// Google Calendar (gmail-misses.md section 6.2).
    OpenCalendar {
        year: i32,
        month: u8,
        day: u8,
    },
    /// A link in an invitation's place: its target as written.
    OpenPlace(String),
    /// The mail that replaced an invitation: the app opens it.
    OpenReplaced(owl_types::ConversationId, LocalId),
    /// The window's scale factor.
    Scale(f32),
    /// The text of the attachment a search's result was found in, cut
    /// around its words; `None` when it did not come.
    FoundText {
        generation: u64,
        pieces: Option<Vec<crate::search::excerpt::Piece>>,
    },
    /// A request's answer that changes nothing here; a failure's words
    /// are logged.
    Done,
    /// A gesture of the toolbar on the conversation shown: the window
    /// sends it.
    Act(crate::triage::Act),
    /// The Plus tard picker, from the toolbar: the window keeps it.
    Later(crate::later::Msg),
    /// "Se désabonner" in a mail's head: the window asks, or opens the
    /// sender's page.
    Unsubscribe(LocalId, owl_facts::Unsubscribe),
    /// "Réessayer" (`retry`) or "Laisser" on the refused record the
    /// conversation shows: the window sends it.
    Refused {
        retry: bool,
        record: i64,
    },
    /// The composer under the conversation: the window's.
    Compose(Box<crate::composer::Msg>),
    /// Find in the open mail (gmail-misses.md, section 3).
    Find(FindMsg),
    /// "Imprimer" (gmail-misses.md section 4.2): one mail, or the
    /// conversation; the window asks the desktop's dialog first.
    Print(Option<LocalId>),
    /// The reader's PDF for a print, or why there is none: the window's.
    Printed {
        job: u64,
        pdf: Result<Vec<u8>, owl_reader::ErrorCode>,
    },
}

pub struct Reader {
    lang: Lang,
    setup: Setup,
    process: Process,
    next_doc: u64,
    generation: u64,
    scheme: Scheme,
    /// The shown account's colour: the history line's chevron.
    accent: Option<owl_config::Colour>,
    /// The mail whose history line had the keyboard when it was pressed:
    /// focused again once laid out anew.
    refocus: Option<LocalId>,
    /// The search's hit shown and its words, until it is laid out: its
    /// quoted history unfolds when they are in it (smoothness.md, section
    /// 6.3).
    hit: Option<(LocalId, owl_reader::Find)>,
    scale: f32,
    width: f32,
    /// "Afficher pour ce mail", until the window closes.
    images_once: HashSet<(AccountId, LocalId)>,
    shown: Option<Shown>,
    sheet: Option<LinkSheet>,
    popover: bool,
    /// The link under the pointer, or focused: `(doc, index)`.
    hover: Option<(u64, usize)>,
    focus: Option<(u64, usize)>,
    /// Where the pointer went down, and the link under it then.
    pressed: Option<(u64, f32, f32, Option<usize>)>,
    selection: Option<String>,
    reveal: Option<(u64, owl_reader::Rect)>,
    /// The box to reveal is the find's current place: centred when it is
    /// off screen.
    reveal_centre: bool,
    /// Find in the open mail, while its field is open.
    finding: Option<finding::Finding>,
    find_generation: u64,
    tiles_bytes: usize,
    /// A search's result found in an attachment's text: its excerpt.
    found: Option<Excerpt>,
    /// The signatures it draws beside the mails.
    asides: aside::Asides,
    /// The desktop's double-click time.
    double_click: std::time::Duration,
    /// The last message whose head was pressed, and when: a double click
    /// on a folded one opens it, the second press does not fold it again.
    toggled: Option<(LocalId, std::time::Instant)>,
    /// The print asked of the reader process, until it answers.
    printing: Option<u64>,
    /// That print, while folded mails of it are read from the store.
    print_pending: Option<printing::Pending>,
    /// The invitations whose guests are listed.
    guests: HashSet<LocalId>,
}

/// What the reader needs of the window when it changes.
pub struct Ctx<'a> {
    pub lang: Lang,
    pub client: Option<Arc<Client>>,
    pub account: Option<&'a AccountRights>,
}

impl Reader {
    pub fn new(lang: Lang, setup: Setup) -> Reader {
        Reader {
            lang,
            setup,
            process: Process::Starting,
            next_doc: 1,
            generation: 0,
            scheme: Scheme::default(),
            accent: None,
            refocus: None,
            hit: None,
            scale: 1.0,
            width: FIRST_WIDTH,
            images_once: HashSet::new(),
            shown: None,
            sheet: None,
            popover: false,
            printing: None,
            print_pending: None,
            hover: None,
            focus: None,
            pressed: None,
            selection: None,
            reveal: None,
            reveal_centre: false,
            finding: None,
            find_generation: 0,
            tiles_bytes: 0,
            found: None,
            asides: aside::Asides::default(),
            double_click: DOUBLE_CLICK,
            toggled: None,
            guests: HashSet::new(),
        }
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        let desktop = &self.setup.desktop;
        Subscription::run_with(
            (desktop.reader.clone(), desktop.reader_env.clone()),
            |(program, env)| {
                let (program, env) = (program.clone(), env.clone());
                iced::stream::channel(64, async move |out| process::run(program, env, out).await)
            },
        )
        .map(Msg::Hosted)
    }

    /// The conversation shown.
    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    /// The reader process's id, while it runs.
    pub fn pid(&self) -> Option<u32> {
        match self.process {
            Process::Ready { pid, .. } => Some(pid),
            _ => None,
        }
    }

    pub fn sheet(&self) -> Option<&LinkSheet> {
        self.sheet.as_ref()
    }

    pub fn popover(&self) -> bool {
        self.popover
    }

    /// A sheet or the popover is open: it takes the keyboard.
    pub fn modal(&self) -> bool {
        self.sheet.is_some() || self.popover
    }

    /// A link's sheet asks before it opens.
    pub fn has_sheet(&self) -> bool {
        self.sheet.is_some()
    }

    /// A link has the keyboard's focus: Enter opens it.
    pub fn link_focused(&self) -> bool {
        self.focus.is_some()
    }

    /// The mail and the stop under the pointer.
    pub fn hovered(&self) -> Option<(u64, usize)> {
        self.hover
    }

    /// What the drag selected last.
    pub fn selection(&self) -> Option<&str> {
        self.selection.as_deref()
    }

    /// The links of the mails laid out, in order: `(doc, index, link)`.
    /// The keyboard's stops in the page's order: each mail's links, its
    /// history's line among them.
    pub(super) fn stops(&self) -> Vec<(u64, usize)> {
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        shown
            .mails
            .iter()
            .filter_map(|m| match &m.body {
                Body::Read { doc: Some(doc), .. } => doc.laid.as_ref().map(|l| (doc.id, l)),
                _ => None,
            })
            .flat_map(|(id, laid)| {
                let mut stops: Vec<(u64, usize)> = (0..laid.links.len()).map(|i| (id, i)).collect();
                if let Some(fold) = laid.fold {
                    stops.insert(fold.after.min(stops.len()), (id, fold.stop));
                }
                stops
            })
            .collect()
    }

    /// Whether stop `index` of mail `doc` is its history's line.
    pub(super) fn is_fold(&self, doc: u64, index: usize) -> bool {
        self.mail_of_doc(doc)
            .and_then(|m| self.mail(m))
            .and_then(|m| match &m.body {
                Body::Read { doc: Some(d), .. } => d.laid.as_ref()?.fold,
                _ => None,
            })
            .is_some_and(|f| f.stop == index)
    }

    pub fn links(&self) -> Vec<(u64, usize, owl_reader::Link)> {
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        shown
            .mails
            .iter()
            .filter_map(|m| match &m.body {
                Body::Read { doc: Some(doc), .. } => doc.laid.as_ref().map(|l| (doc.id, l)),
                _ => None,
            })
            .flat_map(|(id, laid)| {
                laid.links
                    .iter()
                    .enumerate()
                    .map(move |(i, l)| (id, i, l.clone()))
            })
            .collect()
    }

    /// The reading pane is `width` wide: the body's width follows (the
    /// page says it exactly once drawn).
    pub fn pane(&mut self, width: f32) {
        let body = body_width(width);
        if (body - self.width).abs() > 1.0 {
            self.width = body;
            self.reload_all();
        }
    }

    /// The desktop's double-click time, as its settings say.
    pub fn set_double_click(&mut self, time: std::time::Duration) {
        self.double_click = time;
    }

    /// The window's scheme: each mail laid out is drawn again in it.
    pub fn set_scheme(&mut self, scheme: Scheme) {
        if self.scheme != scheme {
            self.scheme = scheme;
            self.reload_all();
        }
    }

    /// What the list opened: `None` closes the conversation.
    pub fn show(&mut self, opened: Option<(AccountId, Store, Opened)>, cx: &Ctx<'_>) -> Task<Msg> {
        let Some((account, store, opened)) = opened else {
            self.close();
            return Task::none();
        };
        if let Some(shown) = &mut self.shown
            && shown.account == account
            && shown.conversation == opened.conversation
        {
            // Another of its mails chosen: opened, and the page on it when
            // it was named.
            if shown.chosen != opened.message {
                shown.chosen = opened.message;
                if opened.named {
                    shown.to_read = Some(opened.message);
                    shown.opening = true;
                }
                return self.open_mail(opened.message, cx);
            }
            return Task::none();
        }
        self.close();
        self.generation += 1;
        self.shown = Some(Shown {
            account,
            store,
            conversation: opened.conversation,
            chosen: opened.message,
            named: opened.named,
            to_read: None,
            opening: false,
            generation: self.generation,
            read: None,
            mails: Vec::new(),
        });
        Task::batch([self.read(cx), self.scroll_to_top()])
    }

    /// The account's store changed: what is shown read again; a mail
    /// copied whole since is drawn whole.
    pub fn changed(&mut self, cx: &Ctx<'_>) -> Task<Msg> {
        if self.shown.is_none() {
            return Task::none();
        }
        self.read(cx)
    }

    fn close(&mut self) {
        if let Some(shown) = self.shown.take() {
            for mail in shown.mails {
                if let Body::Read { doc: Some(doc), .. } = mail.body {
                    self.send(Request::Drop { doc: doc.id });
                }
            }
        }
        self.tiles_bytes = 0;
        self.sheet = None;
        self.popover = false;
        self.hover = None;
        self.focus = None;
        self.pressed = None;
        self.selection = None;
        self.reveal = None;
        self.found = None;
        self.hit = None;
        self.finding = None;
    }

    fn scroll_to_top(&self) -> Task<Msg> {
        iced::widget::operation::scroll_to(
            scrollable_id(),
            AbsoluteOffset {
                x: None,
                y: Some(0.0),
            },
        )
    }

    fn send(&self, request: Request) {
        if let Process::Ready { requests, .. } = &self.process {
            // A reader gone meanwhile says so on its own.
            let _ = requests.send(request);
        }
    }

    /// The conversation read again from the store, on a blocking thread.
    fn read(&mut self, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(shown) = &self.shown else {
            return Task::none();
        };
        let store = shown.store.clone();
        let id = shown.conversation;
        let chosen = shown.chosen;
        let generation = shown.generation;
        let apart = cx.account.and_then(crate::app::agents_apart);
        let me: Vec<String> = cx
            .account
            .and_then(|a| a.settings.as_ref())
            .map(|s| vec![s.address.to_ascii_lowercase()])
            .unwrap_or_default();
        Task::perform(
            async move {
                store
                    .try_read(move |r| -> Result<Read, String> {
                        let mut conversation = r
                            .conversation_for(id, &Audience::User)
                            .map_err(|e| e.to_string())?
                            .ok_or_else(|| "the conversation is gone".to_owned())?;
                        // Opened from Spam, its mail in Spam; elsewhere,
                        // its other mail (spam.md, section 3).
                        let spam = side(&conversation.messages, chosen, |m| m.view.spam);
                        conversation.messages.retain(|m| m.view.spam == spam);
                        let newest = conversation
                            .messages
                            .last()
                            .map(|m| m.id)
                            .ok_or_else(|| "an empty conversation".to_owned())?;
                        // Its row is the one the list opened it from: of
                        // a conversation half in the Trash, the Trash's
                        // when opened on a mail in it, else its other
                        // mail's (triage.md, section 11, item 6).
                        let trashed = side(&conversation.messages, chosen, |m| m.view.trashed);
                        let shows = conversation
                            .messages
                            .iter()
                            .rev()
                            .find(|m| m.view.trashed == trashed)
                            .map_or(newest, |m| m.id);
                        let asked = [(id, shows)];
                        let row = r
                            .rows(&asked, apart.as_ref())
                            .map_err(|e| e.to_string())?
                            .pop();
                        let by_hand = r
                            .rows(&asked, Some(&AgentsApart::default()))
                            .map_err(|e| e.to_string())?
                            .pop()
                            .is_some_and(|row| row.apart.contains(&ApartReason::ByHand));
                        let gm_thrid = r.gm_thrid(newest).map_err(|e| e.to_string())?;
                        let unsubscribe = (
                            newest,
                            r.unsubscribe_shown(newest).map_err(|e| e.to_string())?,
                        );
                        let important = r.important(id).map_err(|e| e.to_string())?;
                        let ids: Vec<LocalId> =
                            conversation.messages.iter().map(|m| m.id).collect();
                        let invitations =
                            r.invitations_shown(&ids, &me).map_err(|e| e.to_string())?;
                        let each: Vec<_> =
                            conversation.messages.iter().map(|m| (id, m.id)).collect();
                        let snippets = r
                            .rows(&each, None)
                            .map_err(|e| e.to_string())?
                            .into_iter()
                            .map(|row| row.snippet)
                            .collect();
                        let trust = conversation
                            .messages
                            .iter()
                            .map(|m| r.trust(m.id).map_err(|e| e.to_string()))
                            .collect::<Result<Vec<_>, _>>()?;
                        Ok(Read {
                            messages: conversation.messages,
                            trust,
                            row,
                            by_hand,
                            gm_thrid,
                            important,
                            snippets,
                            spam,
                            unsubscribe,
                            invitations,
                        })
                    })
                    .await
            },
            move |read| Msg::Read {
                generation,
                read: read.map(Box::new),
            },
        )
    }

    /// `message`'s bytes read and parsed, on blocking threads.
    fn read_body(&self, message: LocalId, client: Option<Arc<Client>>) -> Task<Msg> {
        let Some(shown) = &self.shown else {
            return Task::none();
        };
        let store = shown.store.clone();
        let generation = shown.generation;
        let attachments: Vec<(Option<String>, String)> = shown
            .mails
            .iter()
            .find(|m| m.read.id == message)
            .map(|m| {
                m.read
                    .attachments
                    .iter()
                    .map(|a| (a.name.clone(), a.part.clone()))
                    .collect()
            })
            .unwrap_or_default();
        Task::perform(
            async move {
                match stores::raw(&store, client.as_deref(), message).await {
                    Raw::Whole(raw) => tokio::task::spawn_blocking(move || {
                        let Some(display) = owl_mime::display(&raw) else {
                            return Body::Unreadable;
                        };
                        let kinds = attachments
                            .iter()
                            .map(|(name, part)| {
                                let bytes =
                                    owl_mime::attachment_bytes(&raw, part).unwrap_or_default();
                                let head = &bytes[..bytes.len().min(64)];
                                files::kind(name.as_deref().unwrap_or_default(), head)
                            })
                            .collect();
                        Body::Read {
                            content: Arc::new(Content { display, kinds }),
                            doc: None,
                            fallback: false,
                        }
                    })
                    .await
                    .unwrap_or(Body::Unreadable),
                    Raw::HeadersOnly => Body::HeadersOnly,
                    Raw::Damaged => Body::Damaged,
                    Raw::Missing | Raw::Failed(_) => Body::Missing,
                }
            },
            move |body| Msg::Body {
                generation,
                message,
                body,
            },
        )
    }

    fn generation_is(&self, generation: u64) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|s| s.generation == generation)
    }

    fn mail_mut(&mut self, message: LocalId) -> Option<&mut Mail> {
        self.shown
            .as_mut()?
            .mails
            .iter_mut()
            .find(|m| m.read.id == message)
    }

    fn mail(&self, message: LocalId) -> Option<&Mail> {
        self.shown
            .as_ref()?
            .mails
            .iter()
            .find(|m| m.read.id == message)
    }

    /// `message` opened, its body read when it is not yet.
    fn open_mail(&mut self, message: LocalId, cx: &Ctx<'_>) -> Task<Msg> {
        let client = cx.client.clone();
        let Some(mail) = self.mail_mut(message) else {
            return Task::none();
        };
        mail.open = true;
        if matches!(mail.body, Body::Waiting) {
            self.read_body(message, client)
        } else {
            Task::none()
        }
    }

    pub fn update(&mut self, msg: Msg, cx: &Ctx<'_>) -> Task<Msg> {
        match msg {
            Msg::Hosted(hosted) => self.hosted(hosted),
            Msg::Show {
                account,
                store,
                opened,
            } => self.show(Some((account, store, opened)), cx),
            Msg::Read { generation, read } => {
                if !self.generation_is(generation) {
                    return Task::none();
                }
                match read {
                    Ok(read) => self.read_came(*read, cx),
                    Err(e) => {
                        tracing::warn!(error = %e, "a conversation does not read");
                        Task::none()
                    }
                }
            }
            Msg::Body {
                generation,
                message,
                body,
            } => {
                if !self.generation_is(generation) {
                    return self.print_body_came(generation);
                }
                if let Some(mail) = self.mail_mut(message) {
                    mail.body = body;
                }
                self.load(message);
                Task::batch([
                    self.find_body_came(message),
                    self.print_body_came(generation),
                ])
            }
            Msg::Page(doc, event) => self.page(doc, event),
            Msg::Toggle(message) => {
                let now = std::time::Instant::now();
                let again = self.toggled.is_some_and(|(m, at)| {
                    m == message && now.saturating_duration_since(at) <= self.double_click
                });
                self.toggled = Some((message, now));
                if again {
                    return Task::none();
                }
                self.find_keeps(message);
                let open = self.mail(message).is_some_and(|m| m.open);
                if open {
                    if let Some(mail) = self.mail_mut(message) {
                        mail.open = false;
                    }
                    Task::none()
                } else {
                    let task = self.open_mail(message, cx);
                    self.find_opened(message);
                    task
                }
            }
            Msg::Key(key) => self.key(key, cx),
            Msg::Find(find) => self.find_msg(find, cx),
            // The window's: it asks the desktop, then hands the PDF over.
            Msg::Print(_) | Msg::Printed { .. } => Task::none(),
            Msg::ImagesOnce(message) => self.allow_once(message),
            Msg::ImagesAlways(message) => self.allow_always(message, cx),
            Msg::ImagesOff(message) => self.images_off(message, cx),
            Msg::Fetched {
                generation,
                message,
                images,
            } => self.fetched(generation, message, images),
            Msg::OpenAnyway => match self.sheet.take() {
                Some(sheet) => self.follow(sheet.target),
                None => Task::none(),
            },
            Msg::CloseSheet => {
                self.sheet = None;
                Task::none()
            }
            Msg::FetchNow(message) => self.fetch_now(message, cx),
            Msg::FetchedNow {
                generation,
                message,
                answer,
            } => self.fetched_now(generation, message, answer),
            Msg::OpenAttachment(message, n) => self.attachment(message, n, false, cx),
            Msg::SaveAttachment(message, n) => self.attachment(message, n, true, cx),
            Msg::Notice {
                generation,
                message,
                words,
            } => {
                if self.generation_is(generation)
                    && let Some(mail) = self.mail_mut(message)
                {
                    mail.notice = words;
                }
                Task::none()
            }
            Msg::Apart => {
                let by_hand = self
                    .shown
                    .as_ref()
                    .and_then(|s| s.read.as_ref())
                    .is_some_and(|r| r.by_hand);
                if by_hand {
                    self.set_apart(Apart::Mail, false, cx)
                } else {
                    self.popover = !self.popover;
                    Task::none()
                }
            }
            Msg::ApartChosen(choice) => {
                self.popover = false;
                self.set_apart(choice, true, cx)
            }
            Msg::ClosePopover => {
                self.popover = false;
                Task::none()
            }
            Msg::Settled => {
                if let Some(shown) = &mut self.shown {
                    shown.opening = false;
                }
                Task::none()
            }
            Msg::Retry(message) => {
                if let Some(mail) = self.mail_mut(message)
                    && let Body::Read { fallback, doc, .. } = &mut mail.body
                {
                    *fallback = false;
                    *doc = None;
                }
                self.load(message);
                Task::none()
            }
            Msg::OpenInGmail => match self.gmail_page(cx) {
                Some(page) => self.open_uri(page),
                None => Task::none(),
            },
            Msg::Guests(message) => {
                if !self.guests.remove(&message) {
                    self.guests.insert(message);
                }
                Task::none()
            }
            Msg::OpenCalendar { year, month, day } => {
                match cx.account.and_then(|a| a.settings.as_ref()) {
                    Some(settings) if settings.provider == owl_config::Provider::Gmail => self
                        .open_uri(crate::desktop::google::calendar_day(
                            &settings.address,
                            year,
                            month,
                            day,
                        )),
                    _ => Task::none(),
                }
            }
            Msg::OpenPlace(target) => match invitations::web_link(&target) {
                Some(target) => self.open_uri(target),
                None => Task::none(),
            },
            // The app's.
            Msg::OpenReplaced(..) => Task::none(),
            Msg::Scale(scale) => {
                if (scale - self.scale).abs() > f32::EPSILON && scale > 0.0 {
                    self.scale = scale;
                    self.reload_all();
                }
                Task::none()
            }
            Msg::FoundText { generation, pieces } => {
                self.found_text(generation, pieces);
                Task::none()
            }
            Msg::Done => Task::none(),
            // The window's.
            Msg::Act(_)
            | Msg::Later(_)
            | Msg::Unsubscribe(..)
            | Msg::Refused { .. }
            | Msg::Compose(_)
            | Msg::Touched => Task::none(),
        }
    }

    fn asking(&self, cx: &Ctx<'_>) -> Option<(Arc<Client>, AccountId)> {
        Some((cx.client.clone()?, self.shown.as_ref()?.account.clone()))
    }

    fn hosted(&mut self, hosted: Hosted) -> Task<Msg> {
        match hosted {
            Hosted::Ready { requests, pid, .. } => {
                self.process = Process::Ready { requests, pid };
                // What waited for a reader is laid out now; a mail it fell
                // over keeps its text.
                let waiting: Vec<LocalId> = self
                    .shown
                    .iter()
                    .flat_map(|s| s.mails.iter())
                    .filter(|m| {
                        matches!(
                            m.body,
                            Body::Read {
                                doc: None,
                                fallback: false,
                                ..
                            }
                        )
                    })
                    .map(|m| m.read.id)
                    .collect();
                for message in waiting {
                    self.load(message);
                }
                self.asides_ready();
                Task::none()
            }
            Hosted::Event(event) => match self.aside_event(*event) {
                Some(event) => self.event(event),
                None => Task::none(),
            },
            Hosted::Gone => {
                self.process = Process::Down;
                self.asides_gone();
                self.hover = None;
                self.focus = None;
                self.pressed = None;
                self.tiles_bytes = 0;
                if let Some(shown) = &mut self.shown {
                    for mail in &mut shown.mails {
                        if let Body::Read { doc, fallback, .. } = &mut mail.body
                            && doc.take().is_some()
                        {
                            *fallback = true;
                        }
                    }
                }
                Task::none()
            }
        }
    }
}

/// Whether a conversation is read from the side `there` names (Spam, the
/// Trash): its chosen mail's side, and every mail's when it is not among
/// them.
fn side(messages: &[MessageRead], chosen: LocalId, there: fn(&MessageRead) -> bool) -> bool {
    messages
        .iter()
        .find(|m| m.id == chosen)
        .map_or_else(|| messages.iter().all(there), there)
}

/// `request` sent; its answer only logged when it is a refusal.
fn ask(client: Arc<Client>, request: LinkRequest) -> Task<Msg> {
    Task::perform(
        async move { client.call(request).await.map(drop) },
        |answer| {
            if let Err(e) = answer {
                tracing::warn!(error = %e, "a request of the reader's was refused");
            }
            Msg::Done
        },
    )
}

/// The images of `mail` show for its sender: the account allows them,
/// and this mail proves its sender (CONT-07).
fn allowed_by_sender(mail: &Mail, account: Option<&AccountRights>) -> bool {
    let Some(trust) = &mail.trust else {
        return false;
    };
    let Some(from) = trust.from.as_deref() else {
        return false;
    };
    let listed = account
        .and_then(|a| a.settings.as_ref())
        .is_some_and(|s| s.images_from.iter().any(|a| a.eq_ignore_ascii_case(from)));
    listed && proves_sender(trust)
}

/// DMARC passes for its From, and it is not suspect.
fn proves_sender(trust: &Trust) -> bool {
    trust
        .auth
        .as_ref()
        .is_some_and(owl_facts::Auth::dmarc_passes)
        && !trust.suspect()
}

/// "toujours pour <adresse>" is offered.
pub fn always_offered(mail: &Mail) -> bool {
    mail.trust
        .as_ref()
        .is_some_and(|t| t.from.is_some() && proves_sender(t))
}
