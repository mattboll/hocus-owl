//! The reader's pane (window-reading.md, section 6): the conversation the
//! list opened, its subject, its lines of fact, its messages oldest first
//! (the one chosen and the last open, the others folded), each body drawn
//! by the reader process and shown as its tiles. What the window says
//! about a mail (its sender, its authentication, its images, its links'
//! targets) is drawn by the window, outside the mail (CONT-12).
//!
//! Nothing is fetched before a gesture: remote images come after "Afficher
//! pour ce mail" (until the window closes) or for a sender the account
//! allows, and only when that mail's DMARC passes and it is not suspect
//! (CONT-07). Every read, every file and every fetch runs off the loop;
//! its result comes back as a [`Msg`].

mod described;
pub mod files;
mod flow;
mod found;
mod page;
pub mod process;
mod view;
pub mod web;

pub use described::Described;
pub use found::{Excerpt, Found};
pub use page::PageEvent;
pub use view::Cx;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Subscription, Task};
use owl_link::{AccountRights, CallError, Client, FetchNowAnswer, Request as LinkRequest};
use owl_reader::{LaidOut, Request};
use owl_store::{AgentsApart, ApartReason, Audience, ConversationId, MessageRead, RowRead, Trust};
use owl_types::{AccountId, LocalId};
use owl_words::Lang;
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
/// The body's width before the pane says it: a 1280 px window's.
const FIRST_WIDTH: f32 = 540.0;

/// A body's width in a pane this wide: the conversation's column (720 px
/// at most, 32 px margins), less the heads' indent.
fn body_width(pane: f32) -> f32 {
    (pane.min(view::COLUMN) - 64.0 - crate::ui::message_head::INDENT).max(120.0)
}

/// The conversation's scrollable.
pub fn scrollable_id() -> Id {
    Id::new("reader")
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
    /// Each message's text's start, for its folded head.
    pub snippets: Vec<Option<String>>,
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

/// A message of the conversation.
#[derive(Debug, Clone)]
pub struct Mail {
    pub read: MessageRead,
    pub trust: Option<Trust>,
    pub open: bool,
    pub body: Body,
    /// The `t` view.
    pub plain: bool,
    /// Remote images fetched, by URL as the mail wrote them.
    pub images: Option<Vec<(String, Vec<u8>)>>,
    pub fetching: bool,
    pub images_failed: usize,
    /// The remote images its layout left out, at most: the line's count.
    pub remote: usize,
    /// Its images show for its sender: the account allows them and the
    /// mail proves its sender.
    pub by_sender: bool,
    pub fetch_now: FetchNow,
    /// What became of an attachment's opening or saving.
    pub notice: Option<String>,
}

/// The conversation shown.
#[derive(Debug, Clone)]
pub struct Shown {
    pub account: AccountId,
    store: Store,
    pub conversation: ConversationId,
    pub chosen: LocalId,
    generation: u64,
    pub read: Option<Read>,
    pub mails: Vec<Mail>,
}

/// The deceptive link's sheet (CONT-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSheet {
    pub text: String,
    pub target: String,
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
        read: Result<Read, String>,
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
    /// "Réessayer" on a mail the reader could not draw.
    Retry(LocalId),
    OpenInGmail,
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
}

pub struct Reader {
    lang: Lang,
    setup: Setup,
    process: Process,
    next_doc: u64,
    generation: u64,
    scheme: Scheme,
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
    tiles_bytes: usize,
    /// A search's result found in an attachment's text: its excerpt.
    found: Option<Excerpt>,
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
            scheme: Scheme::Dark,
            scale: 1.0,
            width: FIRST_WIDTH,
            images_once: HashSet::new(),
            shown: None,
            sheet: None,
            popover: false,
            hover: None,
            focus: None,
            pressed: None,
            selection: None,
            reveal: None,
            tiles_bytes: 0,
            found: None,
        }
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        Subscription::run_with(self.setup.desktop.reader.clone(), |program| {
            let program = program.clone();
            iced::stream::channel(64, async move |out| process::run(program, out).await)
        })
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

    /// A link has the keyboard's focus: Enter opens it.
    pub fn link_focused(&self) -> bool {
        self.focus.is_some()
    }

    /// What the drag selected last.
    pub fn selection(&self) -> Option<&str> {
        self.selection.as_deref()
    }

    /// The links of the mails laid out, in order: `(doc, index, link)`.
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

    pub fn set_scheme(&mut self, scheme: Scheme) -> Task<Msg> {
        if self.scheme == scheme {
            return Task::none();
        }
        self.scheme = scheme;
        self.reload_all();
        Task::none()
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
            // Another of its mails chosen: opened.
            if shown.chosen != opened.message {
                shown.chosen = opened.message;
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
        let generation = shown.generation;
        let apart = cx.account.and_then(crate::app::agents_apart);
        Task::perform(
            async move {
                let read = store
                    .read(move |r| -> Result<Read, String> {
                        let conversation = r
                            .conversation_for(id, &Audience::User)
                            .map_err(|e| e.to_string())?
                            .ok_or_else(|| "the conversation is gone".to_owned())?;
                        let newest = conversation
                            .messages
                            .last()
                            .map(|m| m.id)
                            .ok_or_else(|| "an empty conversation".to_owned())?;
                        let asked = [(id, newest)];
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
                            snippets,
                        })
                    })
                    .await;
                read.map_err(|e| e.to_string()).and_then(|r| r)
            },
            move |read| Msg::Read { generation, read },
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
                    Ok(read) => self.read_came(read, cx),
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
                    return Task::none();
                }
                if let Some(mail) = self.mail_mut(message) {
                    mail.body = body;
                }
                self.load(message);
                Task::none()
            }
            Msg::Page(doc, event) => self.page(doc, event, cx),
            Msg::Toggle(message) => {
                let open = self.mail(message).is_some_and(|m| m.open);
                if open {
                    if let Some(mail) = self.mail_mut(message) {
                        mail.open = false;
                    }
                    Task::none()
                } else {
                    self.open_mail(message, cx)
                }
            }
            Msg::Key(key) => self.key(key, cx),
            Msg::ImagesOnce(message) => {
                if let Some(shown) = &self.shown {
                    self.images_once.insert((shown.account.clone(), message));
                }
                self.images_changed(message, cx)
            }
            Msg::ImagesAlways(message) => {
                let Some((client, account)) = self.asking(cx) else {
                    return Task::none();
                };
                if !self.mail(message).is_some_and(always_offered) {
                    return Task::none();
                }
                ask(
                    client,
                    LinkRequest::AllowImages {
                        account,
                        message,
                        on: true,
                    },
                )
            }
            Msg::ImagesOff(message) => {
                let mut tasks = Vec::new();
                if let Some(shown) = &self.shown {
                    let account = shown.account.clone();
                    self.images_once.remove(&(account.clone(), message));
                    let by_sender = self
                        .mail(message)
                        .is_some_and(|m| allowed_by_sender(m, cx.account));
                    if by_sender && let Some(client) = cx.client.clone() {
                        tasks.push(ask(
                            client,
                            LinkRequest::AllowImages {
                                account,
                                message,
                                on: false,
                            },
                        ));
                    }
                }
                if let Some(mail) = self.mail_mut(message) {
                    mail.images = None;
                    mail.images_failed = 0;
                }
                self.reload(message);
                Task::batch(tasks)
            }
            Msg::Fetched {
                generation,
                message,
                images,
            } => {
                if !self.generation_is(generation) {
                    return Task::none();
                }
                if let Some(mail) = self.mail_mut(message) {
                    mail.fetching = false;
                    mail.images_failed = images.iter().filter(|(_, b)| b.is_none()).count();
                    mail.images = Some(
                        images
                            .into_iter()
                            .filter_map(|(url, bytes)| Some((url, bytes?)))
                            .collect(),
                    );
                }
                self.reload(message);
                Task::none()
            }
            Msg::OpenAnyway => match self.sheet.take() {
                Some(sheet) => self.open_uri(sheet.target),
                None => Task::none(),
            },
            Msg::CloseSheet => {
                self.sheet = None;
                Task::none()
            }
            Msg::FetchNow(message) => {
                let Some((client, account)) = self.asking(cx) else {
                    return Task::none();
                };
                let generation = self.generation;
                if let Some(mail) = self.mail_mut(message) {
                    mail.fetch_now = FetchNow::Asking;
                }
                let lang = cx.lang;
                Task::perform(
                    async move {
                        client
                            .typed::<FetchNowAnswer>(LinkRequest::FetchNow { account, message })
                            .await
                    },
                    move |answer| Msg::FetchedNow {
                        generation,
                        message,
                        answer: answer.map_err(|e| match e {
                            CallError::Answer(problem) => {
                                crate::words::refusal(lang, &problem).to_owned()
                            }
                            CallError::Link(_) => owl_words::refusal::OTHER.get(lang).to_owned(),
                        }),
                    },
                )
            }
            Msg::FetchedNow {
                generation,
                message,
                answer,
            } => {
                if !self.generation_is(generation) {
                    return Task::none();
                }
                let Some(mail) = self.mail_mut(message) else {
                    return Task::none();
                };
                mail.fetch_now = match answer {
                    // Whole: a `changed` redraws it; until then, asked.
                    Ok(answer) if answer.whole => FetchNow::Asking,
                    Ok(answer) => FetchNow::Said(answer.words),
                    Err(words) => FetchNow::Said(words),
                };
                Task::none()
            }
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
                Task::none()
            }
            Hosted::Event(event) => self.event(*event),
            Hosted::Gone => {
                self.process = Process::Down;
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
