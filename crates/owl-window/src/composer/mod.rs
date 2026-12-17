//! The composer as the window runs it (writing.md, section 2): one at a
//! time, opened through the background process (`draft_open`), which
//! creates the draft or finds it; its recipients, subject and text kept
//! here and saved whole (`draft_save`) at most once a second while they
//! change, at once on Fermer, Échap and Envoyer; files attached through
//! the desktop's file chooser (`draft_attach`, `draft_detach`); the quote
//! read from the message answered, in the store. Envoyer sends only what
//! passes section 5's checks, and only on the user's own gesture: a
//! button, Ctrl+Enter.
//!
//! The requests on one draft go one after the other (a lock held by each),
//! so a save never overtakes the one before it. Drawn in [`view`], told to
//! screen readers in [`described`].

mod described;
mod elsewhere;
mod people;
pub mod rich;
mod sender;
mod view;

pub use view::editor;

pub use elsewhere::By;
pub use people::Suggested;
pub use view::Cx;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use iced::Task;
use iced::widget::{Id, text_editor};
use owl_link::{
    CallError, Client, DiscardAnswer, DraftAnswer, DraftFieldsLine, DraftFile, DraftSavedAnswer,
    Person, Problem, SendAnswer,
};
use owl_types::{AccountId, ConversationId, DraftId, DraftMode, Limits, LocalId, address};
use owl_words::Lang;
use tokio::time::Instant;

use crate::desktop::Desktop;
use crate::stores::Store;
use crate::ui::history::{History, plain};

/// Saves, at most this often while the draft changes.
pub const PACE: Duration = Duration::from_secs(1);

/// What the composer is opened on: a new message, a reply, a reply to
/// all, a forward (of `message`, else the conversation's newest not from
/// the user), or a draft again. Brouillons and the reader's buttons
/// (writing.md section 8) open it with [`Msg::Open`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    /// De set to this address once open: "Vérifier en t'envoyant un
    /// mail" (richer-writing.md section 3.1).
    pub from: Option<String>,
    pub account: AccountId,
    pub mode: DraftMode,
    pub conversation: Option<ConversationId>,
    pub message: Option<LocalId>,
    pub draft: Option<DraftId>,
    /// A new message from a `mailto:` link (daily-use.md, section 6).
    pub mailto: Option<String>,
    /// De is a choice until the first keystroke: a link from the desktop,
    /// which knows no account (section 6.3).
    pub pick: bool,
}

impl Open {
    pub fn new(account: AccountId) -> Open {
        Open {
            account,
            mode: DraftMode::New,
            conversation: None,
            message: None,
            draft: None,
            mailto: None,
            pick: false,
            from: None,
        }
    }

    /// A new message from a `mailto:` link: a mail's (from its account), or
    /// the desktop's, whose De is a choice (`pick`).
    pub fn mailto(account: AccountId, link: String, pick: bool) -> Open {
        Open {
            mailto: Some(link),
            pick,
            from: None,
            ..Open::new(account)
        }
    }

    pub fn reply(
        account: AccountId,
        conversation: ConversationId,
        message: Option<LocalId>,
    ) -> Open {
        Open {
            mode: DraftMode::Reply,
            conversation: Some(conversation),
            message,
            ..Open::new(account)
        }
    }

    pub fn reply_all(
        account: AccountId,
        conversation: ConversationId,
        message: Option<LocalId>,
    ) -> Open {
        Open {
            mode: DraftMode::ReplyAll,
            ..Open::reply(account, conversation, message)
        }
    }

    pub fn forward(
        account: AccountId,
        conversation: ConversationId,
        message: Option<LocalId>,
    ) -> Open {
        Open {
            mode: DraftMode::Forward,
            ..Open::reply(account, conversation, message)
        }
    }

    /// A draft kept, opened again (Brouillons, a row's chip).
    pub fn draft(account: AccountId, draft: DraftId) -> Open {
        Open {
            draft: Some(draft),
            ..Open::new(account)
        }
    }

    /// The draft answers `conversation`: the composer shows under it from
    /// the start, before the background process says so.
    pub fn within(mut self, conversation: Option<ConversationId>) -> Open {
        self.conversation = conversation;
        self
    }
}

/// A line of recipients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Line {
    To,
    Cc,
    Bcc,
}

impl Line {
    pub const ALL: [Line; 3] = [Line::To, Line::Cc, Line::Bcc];

    fn index(self) -> usize {
        self as usize
    }

    /// Its field's widget: what a test types into.
    pub fn id(self) -> Id {
        Id::new(match self {
            Line::To => "composer-to",
            Line::Cc => "composer-cc",
            Line::Bcc => "composer-bcc",
        })
    }
}

/// The subject's field.
pub fn subject_id() -> Id {
    Id::new("composer-subject")
}

/// The text's editor.
pub fn text_id() -> Id {
    Id::new("composer-text")
}

/// What Tab moves through, in its order (daily-use.md, section 10): De
/// when it is a choice, À, Cc and Cci when shown, Objet, the text, each
/// file's ✕, then the foot's buttons, Envoyer when it may go. The fields
/// take iced's focus; the buttons the composer's own, drawn as a ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    From,
    Line(Line),
    Subject,
    Text,
    File(i64),
    Retry,
    /// The attachment check's question: "Joindre…", "Envoyer".
    AskAttach,
    AskSend,
    Attach,
    Discard,
    Close,
    Send,
}

impl Spot {
    /// The field's widget, for a field.
    fn id(self) -> Option<Id> {
        match self {
            Spot::Line(line) => Some(line.id()),
            Spot::Subject => Some(subject_id()),
            Spot::Text => Some(text_id()),
            _ => None,
        }
    }

    /// The field whose widget is `id`.
    fn of(id: &Id) -> Option<Spot> {
        [
            Spot::Line(Line::To),
            Spot::Line(Line::Cc),
            Spot::Line(Line::Bcc),
            Spot::Subject,
            Spot::Text,
        ]
        .into_iter()
        .find(|spot| spot.id().as_ref() == Some(id))
    }

    /// What Enter or Space on the button does.
    fn press(self) -> Option<Msg> {
        Some(match self {
            Spot::From => Msg::FromMenu,
            Spot::File(id) => Msg::Detach(id),
            Spot::Retry => Msg::Retry,
            Spot::AskAttach | Spot::Attach => Msg::Attach,
            Spot::AskSend => Msg::Send,
            Spot::Discard => Msg::Discard,
            Spot::Close => Msg::Close,
            Spot::Send => Msg::Send,
            Spot::Line(_) | Spot::Subject | Spot::Text => return None,
        })
    }
}

/// The message answered or forwarded, as the folded quote shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    /// Its sender as lists show them: the name, else the address.
    pub who: String,
    /// Seconds since the epoch.
    pub date: i64,
    /// What a reader sees of it.
    pub text: String,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// ✕ on the signature's block, or "Remettre la signature".
    Signed,
    /// The composer opens on `Open`; one already open closes first, its
    /// draft kept.
    Open(Open),
    Opened {
        opening: u64,
        answer: Result<Box<DraftAnswer>, Problem>,
    },
    /// What the store says: the quote, the server's size.
    Read {
        draft: i64,
        quote: Option<Quote>,
        size: Option<u64>,
    },
    Edit(text_editor::Action),
    /// A press on the formatting bar, or its key (richer-writing.md 4.3).
    Format(rich::Format),
    /// "Couleur du texte": its palette opened or closed.
    Palette,
    /// "Texte brut" (`true`) or "Mise en forme" for this mail.
    Plain(bool),
    /// The link's field: typed, kept (↵), closed (Échap).
    LinkTyped(String),
    LinkKeep,
    LinkCancel,
    /// Ctrl+V in the text: the clipboard's HTML asked for (iced's own
    /// reads text only); Ctrl+Maj+V stays iced's plain paste.
    Paste,
    /// What the clipboard offered as HTML, if it did.
    Pasted(Option<Arc<String>>),
    /// "Retirer le lien".
    Unlink,
    Undo,
    Redo,
    /// A recipients' field's text.
    Typed(Line, String),
    /// Enter in a recipients' field: what it holds becomes a chip; with
    /// Ctrl, Envoyer.
    Enter(Line),
    /// Enter in the subject's field: with Ctrl, Envoyer.
    SubjectEnter,
    /// Ctrl held, or not: Ctrl+Enter in a field sends.
    Ctrl(bool),
    Remove(Line, usize),
    /// "Cc Cci": the two lines shown.
    CcBcc,
    /// The people the account wrote to, read from its store.
    People {
        draft: i64,
        people: Arc<Vec<owl_store::Correspondent>>,
    },
    /// A suggestion pressed: the `n`th of `line`'s list made a chip.
    Suggestion(Line, usize),
    /// ↑ or ↓ with a list of suggestions shown.
    Step {
        down: bool,
    },
    /// ← or → with the palette open.
    Across {
        right: bool,
    },
    /// A press beside the list: it goes.
    Unsuggest,
    Subject(String),
    /// The quote folded or unfolded.
    Quote,
    /// Joindre: the file chooser.
    Attach,
    Chosen(Result<Vec<PathBuf>, String>),
    /// A file dropped on the window while the composer is open: attached
    /// as a chosen one is.
    FileDropped(PathBuf),
    Attached {
        draft: i64,
        name: String,
        answer: Result<DraftFile, Problem>,
    },
    Detach(i64),
    Detached {
        draft: i64,
        attachment: i64,
        answer: Result<DraftSavedAnswer, Problem>,
    },
    /// The pace's second is over: the draft saved if it changed.
    SaveDue(i64),
    Saved {
        draft: i64,
        answer: Result<DraftSavedAnswer, Problem>,
    },
    /// "Réessayer" after a save refused.
    Retry,
    /// The link is back: the background process closed the draft with the
    /// connection that went, or started since and knows no composer's. The
    /// draft is taken back (writing.md, section 4).
    Relinked,
    TakenBack {
        draft: i64,
        answer: Result<(), Problem>,
    },
    /// Fermer, Échap: the draft kept.
    Close,
    /// Supprimer: the draft discarded, which the toast's Annuler undoes.
    Discard,
    Discarded {
        account: AccountId,
        answer: Result<DiscardAnswer, Problem>,
    },
    /// Envoyer, Ctrl+Enter: the user's gesture.
    Send,
    Sent {
        draft: i64,
        answer: Result<SendAnswer, Problem>,
    },
    /// The background process told a draft changed.
    Changed(owl_link::DraftEvent),
    /// What the store says of the draft's server side, and who prepared
    /// it.
    Server {
        draft: i64,
        server: Box<owl_store::DraftServer>,
        by: Option<By>,
    },
    /// An answer to the conflict sheet, or to "supprimé ou envoyé
    /// ailleurs" (writing.md, section 4).
    Choose(owl_link::DraftChoice),
    Answered {
        draft: i64,
        choice: owl_link::DraftChoice,
        answer: Result<DraftSavedAnswer, Problem>,
    },
    /// De's choice, for a link from the desktop: its menu opened or closed.
    FromMenu,
    /// Another account chosen there: the untouched draft discarded, the
    /// same link opened from it.
    From(AccountId),
    /// The untouched draft discarded for another account's: nothing to say.
    Dropped(Result<DiscardAnswer, Problem>),
    /// Tab, or Shift+Tab (`back`), the widget focused then: the next place
    /// in the composer's order (daily-use.md, section 10).
    Tab {
        back: bool,
        focused: Option<Id>,
    },
    /// Enter or Space on the button Tab brought the focus to.
    PressFocused,
    /// The pointer pressed: the focus Tab gave a button goes.
    Pointer,
    /// An address chosen in De's menu (richer-writing.md section 3.2).
    FromAddress(String),
    FromChanged {
        draft: i64,
        answer: Result<Box<DraftAnswer>, Problem>,
    },
    /// What Gmail sent the account's mail from, read for a draft whose
    /// From is not offered.
    Found {
        draft: i64,
        found: Vec<String>,
    },
    /// "La proposer": the draft's From offered from now on.
    Propose,
    /// An answer that changes nothing here; a refusal logged.
    Done,
}

/// The window's keys a composer open takes first (daily-use.md, section
/// 10): Tab and Shift+Tab move through it; Enter and Space press the
/// button Tab brought the focus to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab {
        back: bool,
    },
    Press,
    /// ↑ or ↓: in the suggestions' list, when one shows.
    Step {
        down: bool,
    },
    /// ← or →: in the palette, when it is open.
    Across {
        right: bool,
    },
}

/// What the window does of the composer's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// Supprimer done: its toast, whose Annuler brings the draft back.
    Discarded { account: AccountId, journal: i64 },
    /// Supprimer refused: the toast says why.
    NotDiscarded(String),
    /// Envoyer: the outbox's entry, held, and what its bar says of it.
    Sent(crate::sending::Sent),
    /// The composer did not open: why, in words.
    NotOpened(String),
    /// De chosen: the draft now leaves from this account, which the window
    /// shows.
    From(AccountId),
    /// A key the composer did not take (its focus is elsewhere): the window
    /// does what it would without it.
    NotMine,
}

/// What the composer reads of the window.
pub struct Ctx<'a> {
    pub lang: Lang,
    /// The draft's account: De's addresses (richer-writing.md section 3).
    pub account: Option<&'a owl_link::AccountRights>,
    pub client: Option<Arc<Client>>,
    /// The draft's account's store, for the quote.
    pub store: Option<&'a Store>,
    pub desktop: &'a Desktop,
}

/// The draft's saves, paced.
#[derive(Debug, Default)]
struct Pace {
    /// When the last save went.
    last: Option<Instant>,
    /// A save is waiting for the pace.
    waiting: bool,
    /// Changed since the last save went.
    dirty: bool,
    /// Saves gone, not answered.
    going: u32,
}

/// The draft, once the background process opened it.
pub struct Draft {
    pub id: DraftId,
    pub mode: DraftMode,
    pub from: Person,
    pub conversation: Option<ConversationId>,
    pub answered: Option<LocalId>,
    recipients: [Vec<Person>; 3],
    /// What each line's field holds, not a chip yet.
    typed: [String; 3],
    /// "Cc Cci" pressed: both lines shown.
    cc_bcc: bool,
    pub subject: String,
    content: crate::ui::grown::Content,
    /// The From address's signature goes under the text, as a block; ✕
    /// leaves it out of this mail (richer-writing.md section 2.6).
    pub signed: bool,
    /// That signature, as its plain part carries it; empty for none.
    pub signature: String,
    /// ✕ was the last gesture: Ctrl+Z brings the signature back.
    pub unsigned_last: bool,
    history: History<rich::Beside>,
    /// The formats beside the text, "Texte brut" (richer-writing.md 4).
    pub rich: rich::Rich,
    pub attachments: Vec<DraftFile>,
    pub quote: Option<Quote>,
    pub quote_open: bool,
    /// The server's SMTP `SIZE`, when the store knows it.
    size: Option<u64>,
    /// When it was last saved (RFC 3339, UTC).
    pub saved_at: String,
    pace: Pace,
    /// The last save refused: its words.
    refused: Option<String>,
    /// Envoyer refused, a file not attached: the line under the foot.
    said: Option<String>,
    /// Envoyer pressed, its answer awaited.
    sending: bool,
    /// The attachment check's question (section 5; CONT-05): asked once
    /// for the draft, shown until it is answered.
    attachment: Asked,
    /// A reply's lines, as it was made: why it goes where it goes.
    pub why: Vec<owl_types::ReplyWhy>,
    /// Held by each request on the draft, so that they go in order.
    lock: Arc<tokio::sync::Mutex<()>>,
    /// Opened on a `mailto:` link, untouched yet: what it left out, De's
    /// choice. Gone with the first keystroke.
    link: Option<FromLink>,
    /// Where Tab last brought the focus: a button's focus is ours, a
    /// field's iced's (this then says where it was sent).
    focused: Option<Spot>,
    /// Its life here: a conflict, or gone elsewhere, asks.
    pub state: owl_types::DraftState,
    /// Where it stands with the server, as the store says.
    server: owl_store::DraftServer,
    /// The version taken from elsewhere the composer shows.
    taken_shown: Option<u32>,
    /// An answer to the conflict or to the gone question is going.
    answering: bool,
    /// The people the account wrote to, best first (CONT-57).
    people: Arc<Vec<owl_store::Correspondent>>,
    /// The list of suggestions under a recipients' field.
    pub suggested: Option<people::Suggested>,
    /// An agent's draft: its first line says who prepared it.
    pub by: Option<By>,
    /// The addresses De offers, as the account's settings last said.
    offered: Vec<owl_link::Person>,
    /// De's menu among them, open: the row ↑ ↓ are on.
    pub from_menu: Option<usize>,
    /// The offered address the message answered was written to.
    pub received: Option<String>,
    /// A From the account does not offer, said in one line.
    pub offer: Option<sender::Offer>,
}

/// The attachment check's question, for a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Asked {
    #[default]
    Not,
    /// Shown, above the foot.
    Asking,
    /// Answered: Envoyer sends.
    Answered,
}

/// A draft from a `mailto:` link, while nothing is typed (daily-use.md,
/// sections 6.1 and 6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromLink {
    /// The link, opened again from another account.
    pub mailto: String,
    pub left_out: Vec<owl_types::LeftOut>,
    pub sender: Sender,
}

/// De, while a link's line shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    /// The account it was opened from: a link from the window.
    Fixed,
    /// A choice, its menu closed: a link from the desktop.
    Choice,
    /// The choice's menu open.
    Menu,
}

impl Sender {
    /// De is a choice.
    pub fn picks(self) -> bool {
        self != Sender::Fixed
    }

    /// The menu opened, or closed.
    fn toggled(self) -> Sender {
        match self {
            Sender::Fixed => Sender::Fixed,
            Sender::Choice => Sender::Menu,
            Sender::Menu => Sender::Choice,
        }
    }
}

/// The caret of a draft reopened: where it was left, kept within the
/// text it has now (another device may have shortened it); not known (the
/// window started since), at the text's end, where its writer stopped.
fn put_caret(content: &mut crate::ui::grown::Content, at: Option<text_editor::Position>) {
    let last = content.line_count().saturating_sub(1);
    let line = at.map_or(last, |at| at.line.min(last));
    let length = content.line(line).map_or(0, |l| l.text.len());
    let column = at
        .filter(|at| at.line <= last)
        .map_or(length, |at| at.column.min(length));
    content.move_to(text_editor::Cursor {
        position: text_editor::Position { line, column },
        selection: None,
    });
}

/// The composer open.
pub struct Composer {
    pub account: AccountId,
    pub open: Open,
    opening: u64,
    /// `None` while the background process opens it.
    pub draft: Option<Draft>,
}

/// The window's composer: none, or one.
#[derive(Default)]
pub struct Composing {
    composer: Option<Composer>,
    openings: u64,
    /// Ctrl is held: Enter in a field is Envoyer.
    ctrl: bool,
    /// The file chooser is open (Joindre), its answer awaited.
    choosing: bool,
    /// Where each draft closed in this window had its caret: reopened, it
    /// is put back there (writing.md section 3, S17).
    carets: std::collections::HashMap<DraftId, text_editor::Position>,
}

impl Composing {
    pub fn get(&self) -> Option<&Composer> {
        self.composer.as_ref()
    }

    pub fn is_open(&self) -> bool {
        self.composer.is_some()
    }

    /// Whether the desktop's file chooser is open for it.
    pub fn choosing(&self) -> bool {
        self.choosing
    }

    /// The conversation the composer answers, when it does.
    pub fn conversation(&self) -> Option<ConversationId> {
        let composer = self.composer.as_ref()?;
        match &composer.draft {
            Some(draft) => draft.conversation,
            None => composer.open.conversation,
        }
    }

    /// The draft open changed here and elsewhere: the conflict sheet asks.
    pub fn conflicted(&self) -> bool {
        self.draft().is_some_and(|d| {
            d.state == owl_types::DraftState::Conflict && d.server.elsewhere.is_some()
        })
    }

    /// The draft open, when there is one.
    pub fn draft(&self) -> Option<&Draft> {
        self.composer.as_ref()?.draft.as_ref()
    }

    pub fn update(&mut self, msg: Msg, cx: &Ctx<'_>) -> (Task<Msg>, Option<Told>) {
        let menu = match self.composer.as_mut().and_then(|c| c.draft.as_mut()) {
            Some(draft) => {
                draft.offered = sender::offered(cx.account);
                draft.from_menu.is_some()
            }
            None => false,
        };
        let palette = self.draft().and_then(|d| d.rich.palette);
        match msg {
            // The palette open: ← → (↑ ↓ too) move in it, ↵ chooses, Échap
            // closes it (richer-writing.md 4.3).
            Msg::Step { down: forward } | Msg::Across { right: forward } if palette.is_some() => {
                if let Some(draft) = self.composer.as_mut().and_then(|c| c.draft.as_mut()) {
                    draft.rich.palette = palette.map(|at| rich::palette_step(at, forward));
                }
                (Task::none(), None)
            }
            Msg::PressFocused if palette.is_some() => {
                let colour = rich::palette_colour(palette.unwrap_or(0));
                self.update(Msg::Format(rich::Format::Colour(colour)), cx)
            }
            Msg::Close if palette.is_some() => {
                if let Some(draft) = self.composer.as_mut().and_then(|c| c.draft.as_mut()) {
                    draft.rich.palette = None;
                }
                (iced::widget::operation::focus(text_id()), None)
            }
            Msg::Across { .. } => (Task::none(), Some(Told::NotMine)),
            // De's menu open: ↑ ↓ move in it, ↵ chooses, Échap closes it.
            Msg::Step { down } if menu => {
                if let Some(draft) = self.composer.as_mut().and_then(|c| c.draft.as_mut()) {
                    draft.step_from(down);
                }
                (Task::none(), None)
            }
            Msg::PressFocused if menu => match self.draft().and_then(Draft::highlighted_address) {
                Some(address) => self.update(Msg::FromAddress(address), cx),
                None => (Task::none(), None),
            },
            Msg::Close if menu => {
                if let Some(draft) = self.composer.as_mut().and_then(|c| c.draft.as_mut()) {
                    draft.from_menu = None;
                }
                (Task::none(), None)
            }
            Msg::Open(open) => (self.open(open, cx), None),
            Msg::Close => (self.close(cx), None),
            Msg::Discard => (self.discard(cx), None),
            Msg::Discarded { account, answer } => {
                let told = match answer {
                    Ok(answer) => Told::Discarded {
                        account,
                        journal: answer.journal,
                    },
                    Err(problem) => {
                        tracing::warn!(code = %problem.code, "a draft's deletion was refused");
                        Told::NotDiscarded(crate::words::refusal(cx.lang, &problem).to_owned())
                    }
                };
                (Task::none(), Some(told))
            }
            Msg::Sent { draft, answer } => self.sent(draft, answer, cx),
            // "Le laisser": the draft ends here, its versions kept.
            Msg::Answered {
                draft,
                choice: owl_link::DraftChoice::LeaveGone,
                answer: Ok(_),
            } if self.draft().is_some_and(|d| d.id.0 == draft) => {
                self.composer = None;
                (Task::none(), None)
            }
            Msg::From(account) => self.from(account, cx),
            Msg::Dropped(answer) => {
                if let Err(problem) = answer {
                    tracing::warn!(code = %problem.code, "an untouched draft was not discarded");
                }
                (Task::none(), None)
            }
            Msg::Opened { opening, answer } => self.opened(opening, answer, cx),
            Msg::Tab { back, focused } => {
                let tabbed = self
                    .composer
                    .as_mut()
                    .and_then(|c| c.draft.as_mut())
                    .and_then(|draft| draft.tab(back, focused, cx.lang));
                match tabbed {
                    Some(task) => (task, None),
                    None => (Task::none(), Some(Told::NotMine)),
                }
            }
            Msg::Step { down } => {
                let stepped = self
                    .composer
                    .as_mut()
                    .and_then(|c| c.draft.as_mut())
                    .is_some_and(|draft| draft.step(down));
                match stepped {
                    true => (Task::none(), None),
                    false => (Task::none(), Some(Told::NotMine)),
                }
            }
            Msg::PressFocused => match self.draft().and_then(|d| d.focused).and_then(Spot::press) {
                Some(msg) => self.update(msg, cx),
                None => (Task::none(), Some(Told::NotMine)),
            },
            Msg::Ctrl(held) => {
                self.ctrl = held;
                (Task::none(), None)
            }
            // Ctrl+Enter in a field: Envoyer, the fields made chips first.
            Msg::Enter(_) | Msg::SubjectEnter if self.ctrl => self.update(Msg::Send, cx),
            Msg::SubjectEnter => (Task::none(), None),
            Msg::Done => (Task::none(), None),
            // The chooser opens: an upgrade waits for it (daily-use.md,
            // section 3.6).
            Msg::Attach if !self.choosing && self.composer.is_some() => {
                self.choosing = true;
                self.update(Msg::Attach, cx)
            }
            // Attached as a file chosen is, the chooser open or not.
            Msg::FileDropped(path) => match &mut self.composer {
                Some(composer) if composer.draft.is_some() => {
                    tracing::info!("a file dropped on the composer");
                    (composer.update(Msg::Chosen(Ok(vec![path])), cx), None)
                }
                _ => (Task::none(), None),
            },
            // The chooser closed, whether the composer is still open or not.
            Msg::Chosen(chosen) if self.choosing => {
                self.choosing = false;
                self.update(Msg::Chosen(chosen), cx)
            }
            msg => {
                let Some(composer) = &mut self.composer else {
                    return (Task::none(), None);
                };
                (composer.update(msg, cx), None)
            }
        }
    }

    fn open(&mut self, open: Open, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(client) = cx.client.clone() else {
            tracing::info!("no background process: the composer does not open");
            return Task::none();
        };
        let closed = self.close(cx);
        // Ctrl is followed while a composer is open only: none held is
        // assumed, so that a plain Enter never sends.
        self.ctrl = false;
        self.openings += 1;
        let opening = self.openings;
        self.composer = Some(Composer {
            account: open.account.clone(),
            open: open.clone(),
            opening,
            draft: None,
        });
        let asked = Task::perform(
            async move {
                client
                    .draft_open(
                        open.account,
                        open.mode,
                        open.conversation,
                        open.message,
                        open.draft,
                        open.mailto,
                    )
                    .await
                    .map(Box::new)
                    .map_err(crate::words::problem)
            },
            move |answer| Msg::Opened { opening, answer },
        );
        // The one before closed first: the requests go in that order.
        closed.chain(asked)
    }

    fn opened(
        &mut self,
        opening: u64,
        answer: Result<Box<DraftAnswer>, Problem>,
        cx: &Ctx<'_>,
    ) -> (Task<Msg>, Option<Told>) {
        let Some(composer) = self.composer.as_mut().filter(|c| c.opening == opening) else {
            return (Task::none(), None);
        };
        let answer = match answer {
            Ok(answer) => *answer,
            Err(problem) => {
                tracing::warn!(code = %problem.code, "the composer did not open");
                self.composer = None;
                let words = crate::words::refusal(cx.lang, &problem);
                return (Task::none(), Some(Told::NotOpened(words.to_owned())));
            }
        };
        let link = composer.open.mailto.clone().map(|mailto| FromLink {
            mailto,
            left_out: answer.left_out.clone(),
            sender: if composer.open.pick {
                Sender::Choice
            } else {
                Sender::Fixed
            },
        });
        let fields = answer.fields;
        let draft = Draft {
            id: DraftId(answer.draft),
            mode: answer.mode,
            from: answer.from,
            conversation: answer.conversation,
            answered: answer.answered,
            cc_bcc: false,
            recipients: [fields.to, fields.cc, fields.bcc],
            typed: Default::default(),
            subject: fields.subject,
            content: crate::ui::grown::Content::with_text(&fields.text),
            rich: rich::Rich::of(&fields.text, fields.formats.as_deref()),
            signed: fields.signed,
            signature: answer.signature,
            unsigned_last: false,
            history: History::default(),
            attachments: answer.attachments,
            quote: None,
            quote_open: false,
            size: None,
            saved_at: answer.saved_at,
            pace: Pace::default(),
            refused: None,
            said: None,
            sending: false,
            attachment: Asked::Not,
            why: answer.why,
            lock: Arc::new(tokio::sync::Mutex::new(())),
            link,
            focused: None,
            state: answer.state,
            server: owl_store::DraftServer::default(),
            taken_shown: None,
            answering: false,
            people: Arc::default(),
            suggested: None,
            by: None,
            offered: sender::offered(cx.account),
            from_menu: None,
            received: answer.received,
            offer: None,
        };
        // A new message starts at its recipients, an answer at its text.
        let focus = if draft.mode == DraftMode::New && draft.recipients[0].is_empty() {
            Line::To.id()
        } else {
            text_id()
        };
        let at = self.carets.get(&draft.id).copied();
        let mut draft = draft;
        put_caret(&mut draft.content, at);
        let read = read(cx.store, &draft);
        let server = elsewhere::read_server(cx.store, draft.id);
        let people = people::read(cx.store, draft.id.0, draft.from.address.clone());
        let checked = match composer.open.from.clone() {
            // "Vérifier en t'envoyant un mail": from the alias checked.
            Some(from) => draft.send_from(&composer.account, from, cx),
            None => draft.check_from(cx),
        };
        composer.draft = Some(draft);
        (
            Task::batch([
                read,
                server,
                people,
                checked,
                iced::widget::operation::focus(focus),
            ]),
            None,
        )
    }

    /// De's choice (daily-use.md, section 6.3): the untouched draft
    /// discarded (never on a server: drafts are here), the same link opened
    /// from `account`.
    fn from(&mut self, account: AccountId, cx: &Ctx<'_>) -> (Task<Msg>, Option<Told>) {
        let Some(composer) = &self.composer else {
            return (Task::none(), None);
        };
        let Some(link) = composer
            .draft
            .as_ref()
            .and_then(|d| d.link.clone())
            .filter(|l| l.sender.picks())
        else {
            return (Task::none(), None);
        };
        if composer.account == account {
            if let Some(draft) = self.composer.as_mut().and_then(|c| c.draft.as_mut())
                && let Some(link) = &mut draft.link
                && link.sender == Sender::Menu
            {
                link.sender = Sender::Choice;
            }
            return (Task::none(), None);
        }
        let dropped = match (self.composer.take(), cx.client.clone()) {
            (
                Some(Composer {
                    account: before,
                    draft: Some(draft),
                    ..
                }),
                Some(client),
            ) => {
                let (id, lock) = (draft.id, draft.lock.clone());
                Task::perform(
                    async move {
                        let _held = lock.lock().await;
                        client
                            .draft_discard(before, id)
                            .await
                            .map_err(crate::words::problem)
                    },
                    Msg::Dropped,
                )
            }
            _ => Task::none(),
        };
        tracing::info!("a link's draft moved to another account");
        let opened = self.open(Open::mailto(account.clone(), link.mailto, true), cx);
        (dropped.chain(opened), Some(Told::From(account)))
    }

    /// The composer closed, its draft kept: saved now if it changed, then
    /// closed at the background process, which keeps none the user never
    /// changed (writing.md section 4).
    fn close(&mut self, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(closing) = self.closing(cx) else {
            return Task::none();
        };
        Task::perform(closing, |done: Result<(), CallError>| {
            if let Err(e) = done {
                tracing::warn!(error = %e, "a draft did not close");
            }
            Msg::Done
        })
    }

    /// The composer closed at once, its draft kept: what saves it if it
    /// changed, then closes it at the background process, after the
    /// requests on it before. The window's own close waits for it.
    pub fn closing(
        &mut self,
        cx: &Ctx<'_>,
    ) -> Option<impl Future<Output = Result<(), CallError>> + Send + 'static> {
        let composer = self.composer.take()?;
        let (Some(mut draft), Some(client)) = (composer.draft, cx.client.clone()) else {
            return None;
        };
        draft.end_typing();
        self.carets
            .insert(draft.id, draft.content.cursor().position);
        let fields = draft.pace.dirty.then(|| draft.fields());
        let (account, id, lock) = (composer.account, draft.id, draft.lock.clone());
        Some(async move {
            let _held = lock.lock().await;
            if let Some(fields) = fields {
                client.draft_save(account.clone(), id, fields).await?;
            }
            client.draft_close(account, id).await.map(drop)
        })
    }

    /// Supprimer: the composer closes, the draft is discarded.
    fn discard(&mut self, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(client) = cx.client.clone() else {
            return Task::none();
        };
        let Some(composer) = self.composer.take() else {
            return Task::none();
        };
        let Some(draft) = composer.draft else {
            return Task::none();
        };
        let (account, id, lock) = (composer.account, draft.id, draft.lock.clone());
        let told = account.clone();
        Task::perform(
            async move {
                let _held = lock.lock().await;
                client
                    .draft_discard(account, id)
                    .await
                    .map_err(crate::words::problem)
            },
            move |answer| Msg::Discarded {
                account: told.clone(),
                answer,
            },
        )
    }

    fn sent(
        &mut self,
        draft: i64,
        answer: Result<SendAnswer, Problem>,
        cx: &Ctx<'_>,
    ) -> (Task<Msg>, Option<Told>) {
        let Some(composer) = self.composer.as_mut() else {
            return (Task::none(), None);
        };
        let Some(open) = composer.draft.as_mut().filter(|d| d.id.0 == draft) else {
            return (Task::none(), None);
        };
        open.sending = false;
        match answer {
            Ok(answer) => {
                tracing::info!(entry = answer.entry, "the message is held in the outbox");
                let to = crate::sending::named(
                    Line::ALL
                        .iter()
                        .flat_map(|line| open.recipients(*line))
                        .map(|p| (p.name.as_deref(), p.address.as_str())),
                )
                .join(", ");
                let sent = crate::sending::Sent {
                    account: composer.account.clone(),
                    entry: answer.entry,
                    draft: open.id.0,
                    hold_ms: answer.hold_ms,
                    to,
                    subject: open.subject.clone(),
                    conversation: open.conversation,
                };
                self.composer = None;
                (Task::none(), Some(Told::Sent(sent)))
            }
            Err(problem) => {
                tracing::warn!(code = %problem.code, "a send was refused");
                let why = crate::words::refusal(cx.lang, &problem);
                open.said = Some(owl_words::composer::not_sent(cx.lang, why));
                (Task::none(), None)
            }
        }
    }
}

impl Composer {
    fn update(&mut self, msg: Msg, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(draft) = &mut self.draft else {
            return Task::none();
        };
        let account = self.account.clone();
        match msg {
            Msg::Read {
                draft: id,
                quote,
                size,
            } if id == draft.id.0 => {
                draft.quote = quote;
                draft.size = size;
                Task::none()
            }
            Msg::Edit(action) => {
                draft.end_typing();
                draft.focused = None;
                let edits = action.is_edit();
                draft.unsigned_last &= !edits;
                draft.ed().edit(action);
                if edits { draft.changed() } else { Task::none() }
            }
            Msg::Format(format) => {
                draft.focused = None;
                let steps = draft.history.steps();
                draft.ed().format(format);
                let focus = iced::widget::operation::focus(text_id());
                if draft.history.steps() != steps {
                    Task::batch([focus, draft.changed()])
                } else {
                    focus
                }
            }
            Msg::Palette => {
                draft.rich.palette = match draft.rich.palette {
                    Some(_) => None,
                    None if draft.rich.plain => None,
                    None => Some(rich::palette_at(draft.content(), &draft.rich)),
                };
                Task::none()
            }
            Msg::Plain(plain) => {
                if draft.ed().set_plain(plain) {
                    draft.changed()
                } else {
                    Task::none()
                }
            }
            Msg::LinkTyped(value) => {
                if let Some(field) = &mut draft.rich.link {
                    field.value = value;
                }
                Task::none()
            }
            Msg::LinkKeep => {
                let focus = iced::widget::operation::focus(text_id());
                if draft.ed().link_kept() {
                    Task::batch([focus, draft.changed()])
                } else {
                    focus
                }
            }
            Msg::LinkCancel => {
                draft.rich.link = None;
                draft.rich.palette = None;
                iced::widget::operation::focus(text_id())
            }
            Msg::Paste => Task::perform(clipboard_html(), Msg::Pasted),
            Msg::Pasted(html) => {
                let pasted = html
                    .filter(|_| !draft.rich.plain)
                    .is_some_and(|html| draft.ed().paste_html(&html));
                if pasted {
                    draft.changed()
                } else {
                    // No HTML, HTML without words, or plain text: the
                    // text, as iced pastes it.
                    iced::clipboard::read().map(|text| match text {
                        Some(text) => Msg::Edit(iced::widget::text_editor::Action::Edit(
                            iced::widget::text_editor::Edit::Paste(Arc::new(text)),
                        )),
                        None => Msg::Done,
                    })
                }
            }
            Msg::Unlink => {
                if draft.ed().unlink() {
                    draft.changed()
                } else {
                    Task::none()
                }
            }
            Msg::Undo if draft.unsigned_last => {
                draft.unsigned_last = false;
                draft.signed = true;
                draft.changed()
            }
            Msg::Undo => {
                if draft.ed().undo() {
                    draft.changed()
                } else {
                    Task::none()
                }
            }
            Msg::Redo => {
                if draft.ed().redo() {
                    draft.changed()
                } else {
                    Task::none()
                }
            }
            Msg::Pointer => {
                draft.focused = None;
                Task::none()
            }
            Msg::Typed(line, value) => {
                // A keystroke, chip or not.
                draft.link = None;
                draft.focused = None;
                draft.end_typing_but(Some(line));
                let came = draft.typed(line, value);
                draft.suggest(line);
                if came { draft.changed() } else { Task::none() }
            }
            Msg::Enter(line) => {
                if draft.take_chosen(line) || draft.commit(line) {
                    draft.changed()
                } else {
                    Task::none()
                }
            }
            Msg::People { draft: id, people } if id == draft.id.0 => {
                draft.people = people;
                Task::none()
            }
            Msg::Suggestion(line, n) => {
                if draft.take_suggestion(line, n) {
                    Task::batch([draft.changed(), iced::widget::operation::focus(line.id())])
                } else {
                    Task::none()
                }
            }
            Msg::Unsuggest => {
                draft.suggested = None;
                Task::none()
            }
            Msg::Remove(line, n) => {
                draft.suggested = None;
                let list = &mut draft.recipients[line.index()];
                if n < list.len() {
                    list.remove(n);
                    draft.changed()
                } else {
                    Task::none()
                }
            }
            Msg::FromMenu => {
                if let Some(link) = draft.link.as_mut().filter(|l| l.sender.picks()) {
                    link.sender = link.sender.toggled();
                    Task::none()
                } else if draft.picks_address() || draft.from_menu.is_some() {
                    draft.toggle_from_menu()
                } else {
                    Task::none()
                }
            }
            Msg::FromAddress(address) => {
                draft.focused = Some(Spot::From);
                draft.send_from(&account, address, cx)
            }
            Msg::FromChanged { draft: id, answer } if id == draft.id.0 => {
                match answer {
                    Ok(answer) => draft.took_from(*answer),
                    Err(problem) => {
                        tracing::warn!(code = %problem.code, "De was not changed");
                        draft.said = Some(crate::words::refusal(cx.lang, &problem).to_owned());
                    }
                }
                Task::none()
            }
            Msg::Found { draft: id, found } if id == draft.id.0 => {
                draft.found(&account, &found, cx)
            }
            Msg::Propose => draft.propose(&account, cx),
            Msg::CcBcc => {
                draft.cc_bcc = true;
                iced::widget::operation::focus(Line::Cc.id())
            }
            Msg::Subject(subject) => {
                draft.end_typing();
                draft.focused = None;
                draft.subject = subject;
                draft.changed()
            }
            Msg::Signed => {
                draft.signed = !draft.signed;
                draft.unsigned_last = !draft.signed;
                draft.changed()
            }
            Msg::Quote => {
                draft.quote_open = !draft.quote_open;
                Task::none()
            }
            Msg::Attach => {
                let title = owl_words::composer::ATTACH_TITLE.get(cx.lang).to_owned();
                Task::perform(cx.desktop.clone().choose_files(title), Msg::Chosen)
            }
            Msg::Chosen(Err(e)) => {
                tracing::info!(error = %e, "no file chooser");
                Task::none()
            }
            Msg::Chosen(Ok(paths)) => {
                let Some(client) = cx.client.clone() else {
                    return Task::none();
                };
                let tasks = paths.into_iter().map(|path| {
                    let client = client.clone();
                    let (account, id, lock) = (account.clone(), draft.id, draft.lock.clone());
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    Task::perform(
                        async move {
                            let _held = lock.lock().await;
                            client
                                .draft_attach(account, id, &path)
                                .await
                                .map_err(crate::words::problem)
                        },
                        move |answer| Msg::Attached {
                            draft: id.0,
                            name: name.clone(),
                            answer,
                        },
                    )
                });
                Task::batch(tasks)
            }
            Msg::Attached {
                draft: id,
                name,
                answer,
            } if id == draft.id.0 => {
                match answer {
                    Ok(file) => {
                        draft.attachments.push(file);
                        draft.said = None;
                        draft.link = None;
                        if draft.attachment == Asked::Asking {
                            draft.attachment = Asked::Answered;
                        }
                    }
                    Err(problem) => {
                        tracing::warn!(code = %problem.code, "a file was not attached");
                        let why = crate::words::refusal(cx.lang, &problem);
                        draft.said = Some(owl_words::composer::not_attached(
                            cx.lang,
                            owl_words::composer::NotAttached { name: &name, why },
                        ));
                    }
                }
                Task::none()
            }
            Msg::Detach(attachment) => {
                let Some(client) = cx.client.clone() else {
                    return Task::none();
                };
                let (id, lock) = (draft.id, draft.lock.clone());
                Task::perform(
                    async move {
                        let _held = lock.lock().await;
                        client
                            .draft_detach(account, id, attachment)
                            .await
                            .map_err(crate::words::problem)
                    },
                    move |answer| Msg::Detached {
                        draft: id.0,
                        attachment,
                        answer,
                    },
                )
            }
            Msg::Detached {
                draft: id,
                attachment,
                answer,
            } if id == draft.id.0 => {
                match answer {
                    Ok(saved) => {
                        draft.attachments.retain(|a| a.id != attachment);
                        draft.saved_at = saved.saved_at;
                    }
                    Err(problem) => {
                        tracing::warn!(code = %problem.code, "a file was not taken off");
                    }
                }
                Task::none()
            }
            Msg::SaveDue(id) if id == draft.id.0 => {
                draft.pace.waiting = false;
                draft.save(&account, cx)
            }
            Msg::Saved { draft: id, answer } if id == draft.id.0 => {
                draft.pace.going = draft.pace.going.saturating_sub(1);
                match answer {
                    Ok(saved) => {
                        draft.saved_at = saved.saved_at;
                        draft.refused = None;
                        Task::none()
                    }
                    Err(problem) => {
                        tracing::warn!(code = %problem.code, "a draft's save was refused");
                        draft.refused = Some(crate::words::refusal(cx.lang, &problem).to_owned());
                        // Saved again at the next change, or "Réessayer".
                        draft.pace.dirty = true;
                        Task::none()
                    }
                }
            }
            Msg::Retry => {
                draft.pace.dirty = true;
                draft.save(&account, cx)
            }
            Msg::Relinked => draft.take_back(&account, cx),
            Msg::TakenBack { draft: id, answer } if id == draft.id.0 => match answer {
                // What was typed while the link was down, or refused as it
                // went: saved now, not at the next change.
                Ok(()) => draft.save(&account, cx),
                Err(problem) => {
                    tracing::warn!(code = %problem.code, "a draft was not taken back");
                    Task::none()
                }
            },
            Msg::Send => draft.send(&account, cx),
            Msg::Changed(event) if event.draft == draft.id.0 && event.account == account => {
                draft.saved_at = event.saved_at;
                draft.state = event.state;
                elsewhere::read_server(cx.store, draft.id)
            }
            Msg::Server {
                draft: id,
                server,
                by,
            } if id == draft.id.0 => {
                draft.server_read(*server);
                draft.by_read(by);
                Task::none()
            }
            Msg::Choose(choice) => draft.choose(&account, choice, cx),
            Msg::Answered {
                draft: id,
                choice,
                answer,
            } if id == draft.id.0 => draft.answered(choice, answer, cx),
            _ => Task::none(),
        }
    }
}

impl Draft {
    /// A line's chips.
    pub fn recipients(&self, line: Line) -> &[Person] {
        &self.recipients[line.index()]
    }

    /// What a line's field holds, not a chip yet.
    pub fn typing(&self, line: Line) -> &str {
        &self.typed[line.index()]
    }

    /// Whether `line` shows: À always; Cc and Cci once "Cc Cci" is
    /// pressed, or when they hold some.
    pub fn shows(&self, line: Line) -> bool {
        line == Line::To
            || self.cc_bcc
            || !self.recipients[line.index()].is_empty()
            || !self.typed[line.index()].is_empty()
    }

    /// The text, its history and its formats, to edit together.
    fn ed(&mut self) -> rich::Ed<'_> {
        rich::Ed {
            content: &mut self.content,
            history: &mut self.history,
            rich: &mut self.rich,
        }
    }

    pub fn content(&self) -> &crate::ui::grown::Content {
        &self.content
    }

    /// The text, as it is saved.
    pub fn text(&self) -> String {
        plain(&self.content)
    }

    /// Steps Ctrl+Z would undo.
    pub fn steps(&self) -> usize {
        self.history.steps()
    }

    /// Where the draft is: being saved, its last save refused.
    pub fn saving(&self) -> bool {
        self.pace.dirty || self.pace.waiting || self.pace.going > 0
    }

    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// Envoyer refused, a file not attached.
    pub fn said(&self) -> Option<&str> {
        self.said.as_deref()
    }

    /// The attachment check's question is shown: "Tu parles d'une pièce
    /// jointe, il n'y en a pas. Envoyer quand même ?"
    pub fn asks_attachment(&self) -> bool {
        self.attachment == Asked::Asking && !self.sending
    }

    pub fn sending(&self) -> bool {
        self.sending
    }

    /// Opened on a `mailto:` link, untouched yet.
    pub fn link(&self) -> Option<&FromLink> {
        self.link.as_ref()
    }

    /// Where Tab last brought the focus, until a key is typed or the
    /// pointer is pressed.
    pub fn focused(&self) -> Option<Spot> {
        self.focused
    }

    /// The places Tab goes through now, in order.
    pub fn spots(&self, lang: Lang) -> Vec<Spot> {
        let mut spots = Vec::new();
        if self.link.as_ref().is_some_and(|l| l.sender.picks()) || self.picks_address() {
            spots.push(Spot::From);
        }
        spots.extend(
            Line::ALL
                .into_iter()
                .filter(|line| self.shows(*line))
                .map(Spot::Line),
        );
        spots.extend([Spot::Subject, Spot::Text]);
        spots.extend(self.attachments.iter().map(|a| Spot::File(a.id)));
        if self.refused.is_some() {
            spots.push(Spot::Retry);
        }
        if self.asks_attachment() {
            spots.extend([Spot::AskAttach, Spot::AskSend]);
        }
        if !self.sending {
            spots.extend([Spot::Attach, Spot::Discard, Spot::Close]);
            // Gmail's checks, as Envoyer applies them.
            if self.why_not(lang, true).is_none() {
                spots.push(Spot::Send);
            }
        }
        spots
    }

    /// Tab from where the focus is (`focused`, a field's widget, else the
    /// button Tab gave it to): a recipient being typed made a chip, then
    /// the next place, or the one before (`back`), round. `None` when the
    /// focus is not in the composer.
    fn tab(&mut self, back: bool, focused: Option<Id>, lang: Lang) -> Option<Task<Msg>> {
        let at = match focused {
            Some(id) => Spot::of(&id)?,
            // No widget has the focus: a button of ours, or none.
            None => self.focused.filter(|spot| spot.id().is_none())?,
        };
        let mut tasks = Vec::new();
        if let Spot::Line(line) = at
            && self.commit(line)
        {
            tasks.push(self.changed());
        }
        let spots = self.spots(lang);
        let n = spots.len();
        let i = spots.iter().position(|s| *s == at).unwrap_or(0);
        let next = spots[if back { (i + n - 1) % n } else { (i + 1) % n }];
        self.focused = Some(next);
        match next.id() {
            Some(id) => tasks.push(iced::widget::operation::focus(id)),
            None => {
                tasks.push(iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                ));
            }
        }
        Some(Task::batch(tasks))
    }

    /// The draft as it is saved: its chips, its subject, its text.
    pub fn fields(&self) -> DraftFieldsLine {
        let formats = (!self.rich.plain).then(|| self.rich.formats.to_json());
        DraftFieldsLine {
            to: self.recipients[0].clone(),
            cc: self.recipients[1].clone(),
            bcc: self.recipients[2].clone(),
            subject: self.subject.clone(),
            text: self.text(),
            signed: self.signed,
            formats,
        }
    }

    /// Why Envoyer waits (section 5, the attachment's words aside): no
    /// recipient, an address that does not parse, too many, too large.
    /// What the fields hold counts, as Envoyer makes chips of it.
    pub fn why_not(&self, lang: Lang, gmail: bool) -> Option<String> {
        use owl_words::composer as words;
        let mut all: Vec<Person> = Vec::new();
        for line in Line::ALL {
            all.extend(self.recipients[line.index()].iter().cloned());
            all.extend(people(&self.typed[line.index()]));
        }
        if all.is_empty() {
            return Some(words::WHY_NO_RECIPIENT.get(lang).to_owned());
        }
        if let Some(bad) = all.iter().find(|p| !address::valid(&p.address)) {
            return Some(words::why_incomplete(lang, &bad.address));
        }
        let server = if gmail {
            words::SERVER_GMAIL.get(lang)
        } else {
            words::SERVER_OTHER.get(lang)
        };
        let mut distinct: Vec<String> = all.iter().map(|p| p.address.to_lowercase()).collect();
        distinct.sort();
        distinct.dedup();
        if distinct.len() > Limits::GMAIL.recipients {
            return Some(words::why_too_many(
                lang,
                words::WhyTooMany {
                    count: distinct.len(),
                    server,
                    limit: Limits::GMAIL.recipients,
                },
            ));
        }
        let limit = self.size.unwrap_or(Limits::GMAIL.size);
        let size = self.size_sent();
        if size > limit {
            const MB: u64 = 1024 * 1024;
            return Some(words::why_too_large(
                lang,
                words::WhyTooLarge {
                    server,
                    size: size.div_ceil(MB),
                    limit: limit / MB,
                },
            ));
        }
        None
    }

    /// The message's size as sent, near enough: the files in base64 with
    /// its line breaks, the text twice (plain and HTML), the headers.
    fn size_sent(&self) -> u64 {
        let files: u64 = self
            .attachments
            .iter()
            .map(|a| a.size.div_ceil(3) * 4 * 78 / 76)
            .sum();
        let quote = self.quote.as_ref().map_or(0, |q| q.text.len() as u64);
        files + 2 * (self.text().len() as u64 + quote) + 4096
    }

    /// The draft changed: saved when the pace allows.
    fn changed(&mut self) -> Task<Msg> {
        self.pace.dirty = true;
        // The user's change: an agent's draft is his from now on.
        if let Some(by) = &mut self.by {
            by.edited = true;
        }
        self.said = None;
        // What the phone's copy lost is said until his first change.
        self.rich.dropped = Default::default();
        // The first keystroke: the link's line goes, De is fixed (CONT-01).
        self.link = None;
        if self.pace.waiting {
            return Task::none();
        }
        self.pace.waiting = true;
        let wait = self.pace.last.map_or(Duration::ZERO, |last| {
            (last + PACE).saturating_duration_since(Instant::now())
        });
        let id = self.id.0;
        Task::perform(tokio::time::sleep(wait), move |()| Msg::SaveDue(id))
    }

    /// The draft opened again for this composer, named: open, and this
    /// connection's, in a background process that closed it or never knew
    /// it open. What the composer holds stays: the answer's fields are not
    /// read. Under the draft's lock, as its saves are.
    fn take_back(&mut self, account: &AccountId, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(client) = cx.client.clone() else {
            return Task::none();
        };
        let (account, id, mode, lock) = (account.clone(), self.id, self.mode, self.lock.clone());
        Task::perform(
            async move {
                let _held = lock.lock().await;
                client
                    .draft_open(account, mode, None, None, Some(id), None)
                    .await
                    .map(drop)
                    .map_err(crate::words::problem)
            },
            move |answer| Msg::TakenBack {
                draft: id.0,
                answer,
            },
        )
    }

    /// The draft saved now, when it changed since the last save.
    fn save(&mut self, account: &AccountId, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(client) = cx.client.clone() else {
            return Task::none();
        };
        if !self.pace.dirty {
            return Task::none();
        }
        self.pace.dirty = false;
        self.pace.last = Some(Instant::now());
        self.pace.going += 1;
        let fields = self.fields();
        let (account, id, lock) = (account.clone(), self.id, self.lock.clone());
        Task::perform(
            async move {
                let _held = lock.lock().await;
                client
                    .draft_save(account, id, fields)
                    .await
                    .map_err(crate::words::problem)
            },
            move |answer| Msg::Saved {
                draft: id.0,
                answer,
            },
        )
    }

    /// Envoyer: what the fields hold made chips, the checks, then the
    /// draft saved and sent, in that order.
    fn send(&mut self, account: &AccountId, cx: &Ctx<'_>) -> Task<Msg> {
        if self.sending {
            return Task::none();
        }
        let Some(client) = cx.client.clone() else {
            return Task::none();
        };
        self.end_typing();
        // The account is a Gmail one: only those send (section 6).
        if let Some(why) = self.why_not(cx.lang, true) {
            self.said = Some(why);
            return Task::none();
        }
        // The text speaks of a file and none is attached: asked once.
        if self.attachment == Asked::Not
            && self.attachments.is_empty()
            && owl_compose::speaks_of_attachment(&self.text())
        {
            tracing::info!("the attachment check asks");
            self.attachment = Asked::Asking;
            return Task::none();
        }
        self.attachment = Asked::Answered;
        self.sending = true;
        self.said = None;
        let fields = self.fields();
        self.pace.dirty = false;
        let (account, id, lock) = (account.clone(), self.id, self.lock.clone());
        Task::perform(
            async move {
                let _held = lock.lock().await;
                client
                    .draft_save(account.clone(), id, fields)
                    .await
                    .map_err(crate::words::problem)?;
                client
                    .send(account, id)
                    .await
                    .map_err(crate::words::problem)
            },
            move |answer| Msg::Sent {
                draft: id.0,
                answer,
            },
        )
    }

    /// `value` typed in `line`'s field: what is before a `,` or a `;`
    /// becomes chips; a paste of several addresses, chips all. Whether a
    /// chip came.
    fn typed(&mut self, line: Line, value: String) -> bool {
        let before = self.typed[line.index()].chars().count();
        let pasted = value.chars().count() > before + 1;
        let (done, rest) = address::typed(&value);
        let mut chips: Vec<Person> = done.into_iter().map(person).collect();
        let rest = if pasted {
            chips.extend(people(rest));
            String::new()
        } else {
            rest.trim_start().to_owned()
        };
        let came = !chips.is_empty();
        self.recipients[line.index()].extend(chips);
        self.typed[line.index()] = rest;
        came
    }

    /// What `line`'s field holds made chips. Whether one came.
    fn commit(&mut self, line: Line) -> bool {
        if self.suggested.as_ref().is_some_and(|s| s.line == line) {
            self.suggested = None;
        }
        let typed = std::mem::take(&mut self.typed[line.index()]);
        let chips = people(&typed);
        let came = !chips.is_empty();
        self.recipients[line.index()].extend(chips);
        came
    }

    /// The fields left: what they hold made chips, as leaving a field
    /// does. Whether one came.
    fn end_typing(&mut self) -> bool {
        self.end_typing_but(None)
    }

    fn end_typing_but(&mut self, but: Option<Line>) -> bool {
        let mut came = false;
        for line in Line::ALL {
            if Some(line) != but {
                came |= self.commit(line);
            }
        }
        if came {
            self.pace.dirty = true;
        }
        came
    }
}

/// Whether `account` sends (writing.md section 6, the MVP cut): a Gmail
/// account, never a kept copy. A link from the desktop opens from one.
pub fn sends(account: &owl_link::AccountRights) -> bool {
    account
        .settings
        .as_ref()
        .is_some_and(|s| s.provider == owl_config::Provider::Gmail && !s.kept)
}

fn person(written: address::Written) -> Person {
    Person {
        name: written.name,
        address: written.address,
    }
}

fn people(text: &str) -> Vec<Person> {
    address::split_list(text).into_iter().map(person).collect()
}

/// The quote of the message answered, and the server's size, from the
/// store, on its blocking thread.
fn read(store: Option<&Store>, draft: &Draft) -> Task<Msg> {
    let Some(store) = store.cloned() else {
        return Task::none();
    };
    let answered = draft.answered.filter(|_| draft.mode != DraftMode::New);
    let id = draft.id.0;
    Task::perform(
        async move {
            store
                .read(move |reader| {
                    let size = reader
                        .server_limits()
                        .ok()
                        .and_then(|limits| limits.smtp_size);
                    let quote = answered.and_then(|message| {
                        let raw = reader.read_raw(message).ok()?;
                        let owl_mime::Parsed::Read(read) = owl_mime::parse(&raw, 0) else {
                            return None;
                        };
                        Some(Quote {
                            who: read.sender,
                            date: read.date,
                            text: read.visible_text.trim_end().to_owned(),
                        })
                    });
                    (quote, size)
                })
                .await
        },
        move |read| match read {
            Ok((quote, size)) => Msg::Read {
                draft: id,
                quote,
                size,
            },
            Err(e) => {
                tracing::warn!(error = %e, "the quote did not read");
                Msg::Done
            }
        },
    )
}

/// The clipboard's HTML, when it offers some (richer-writing.md 4.4):
/// arboard, on a blocking thread, since X11 waits for the clipboard's
/// owner to answer.
async fn clipboard_html() -> Option<Arc<String>> {
    tokio::task::spawn_blocking(|| {
        let mut clipboard = arboard::Clipboard::new()
            .inspect_err(|e| tracing::debug!(error = %e, "no clipboard to read HTML from"))
            .ok()?;
        clipboard.get().html().ok().map(Arc::new)
    })
    .await
    .ok()
    .flatten()
}
