//! The composer's requests and the outbox's (writing.md, sections 4, 6 and
//! 12); agents' drafts are [`agents`]'. A draft opened is resolved by
//! `owl-compose` from the message answered; Envoyer builds the exact bytes
//! and holds them in the outbox, the window's alone; the outbox's sender
//! (owl-sync) takes them from there. The store keeps the rules (a draft's
//! states, the outbox's graph); this checks who asks and words the answers.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use owl_compose::{Answer as Reply, Limits, Mailbox, Me, Original, Stamp};
use owl_config::Provider;
use owl_link::{
    DiscardAnswer, DraftAnswer, DraftFieldsLine, DraftFile, DraftSavedAnswer, OutboxAction,
    OutboxAnswer, Peer, Problem, SendAnswer, Speaker, UndoAnswer,
};
use owl_store::{
    Audience, Draft, DraftAttachmentId, DraftError, DraftFields, DraftRef, NewDraft, NewSend, Pace,
    ReadError, Rights, Store,
};
use owl_sync::{Gone, Storage};
use owl_types::{
    AccountId, Actor, AgentsDo, ConversationId, DraftId, DraftMode, DraftState, LocalId, OutboxId,
    OutboxState, SentCopy, SentCopyBy,
};
use owl_words::Lang;
use serde_json::Value;

use crate::code;
use crate::daemon::{Daemon, answer, read, stopping, who};

mod agents;
mod held;

use crate::reading::{person, utc};
use crate::writer::Writer;
pub(crate) use agents::{
    Creating, Given, PIECE, Piece, Staged, Updating, create_draft, draft_attach_bytes, update_draft,
};
pub(crate) use held::{Held, watch};

const AGENTS_NO: &str = "Agents prepare drafts with create_draft and update_draft only: the \
    composer, sending and discarding are the user's.";
/// A file attached at most: Gmail takes no message larger (CONT-27), and
/// the background process holds the file whole while it copies it.
const MOST_ATTACHED: u64 = Limits::GMAIL.size;

/// Envoyer's undo delay, as the outbox's sender holds an entry.
pub(crate) fn hold_ms() -> u64 {
    u64::try_from(crate::syncing::schedule().hold.as_millis()).unwrap_or(u64::MAX)
}

/// The user's programs only: an agent's drafts are [`agents`]'.
fn not_an_agent(peer: &Peer) -> Result<(), Problem> {
    crate::daemon::only_the_user(peer, AGENTS_NO)
}

/// The window's alone: the CLI and agents neither send nor discard.
fn the_window(peer: &Peer, words: &str) -> Result<(), Problem> {
    match peer.hello().speaker {
        Speaker::Window => Ok(()),
        Speaker::Cli | Speaker::Mcp { .. } => Err(Problem::new(code::NOT_ALLOWED, words)),
    }
}

/// What a draft's request needs of the account, from the configuration:
/// its writer, its name, its `From`, every account's address (the "me" a
/// reply-all leaves out, CONT-03), and where it sends from.
struct Account {
    writer: Arc<Writer>,
    name: String,
    /// Its default address (richer-writing.md section 3.2).
    from: owl_store::Person,
    /// The addresses De offers, its own first.
    offered: Vec<owl_config::SendingAs>,
    /// Put under a new draft's text, once.
    signature: Plain,
    provider: Provider,
    /// A plain account's submission server is set (`smtp`).
    submits: bool,
    me: Vec<String>,
    /// The account's own address, and whether it is Gmail's.
    own: String,
}

/// The configuration's plain-text signatures of an account: each
/// address's, an alias without its own taking the account's
/// (richer-writing.md, choice 1).
#[derive(Debug, Clone, Default)]
pub(crate) struct Plain(Option<Box<owl_config::Account>>);

impl Plain {
    pub(crate) fn of(&self, address: &str) -> &str {
        self.0.as_ref().map_or("", |a| a.signature_of(address))
    }
}

fn as_person(sending: owl_config::SendingAs) -> owl_store::Person {
    owl_store::Person {
        name: (!sending.name.is_empty()).then_some(sending.name),
        address: sending.address,
    }
}

/// Whether an address has a signature to put under a new draft: a text
/// in the configuration, or one kept with an image or HTML.
pub(crate) fn has_signature(account_dir: &Path, address: &str, plain: &str) -> bool {
    !plain.trim().is_empty()
        || crate::signatures::dir(account_dir, address)
            .join(owl_store::SIGNATURE_HTML)
            .is_file()
}

/// The configuration's plain-text signature of an account, empty when
/// it has none or is gone.
pub(crate) fn plain_signature(daemon: &Arc<Daemon>, id: &AccountId) -> Plain {
    Plain(
        read(&daemon.config)
            .accounts
            .iter()
            .find(|a| &a.id == id)
            .map(|a| Box::new(a.clone())),
    )
}

fn account(daemon: &Arc<Daemon>, id: &AccountId) -> Result<Account, Problem> {
    let (writer, allowed) = daemon.writer(id)?;
    let config = read(&daemon.config);
    let settings = config
        .accounts
        .iter()
        .find(|a| &a.id == id)
        .ok_or_else(|| crate::daemon::no_such_account(id.as_str()))?;
    // Every alias is his, offered or not (CONT-03).
    let me = config
        .accounts
        .iter()
        .flat_map(|a| {
            std::iter::once(a.address.clone()).chain(a.addresses.iter().map(|b| b.address.clone()))
        })
        .collect();
    Ok(Account {
        writer,
        name: allowed.name,
        from: as_person(settings.default_from()),
        offered: settings.offered(),
        signature: Plain(Some(Box::new(settings.clone()))),
        provider: settings.provider,
        submits: settings.provider == Provider::Gmail || settings.smtp_server().is_some(),
        me,
        own: settings.address.clone(),
    })
}

/// Runs `job` on the account's store, on its writer.
async fn on_store<T: Send + 'static>(
    account: &Account,
    job: impl FnOnce(&mut Store) -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    match account.writer.run(job).await {
        Ok(done) => done,
        Err(Gone) => Err(stopping(&account.name)),
    }
}

/// A draft's or an entry's refusal, in words.
fn problem(name: &str, error: DraftError) -> Problem {
    match error {
        DraftError::Refused(refusal) => Problem::new(refusal.code(), refusal.to_string()),
        DraftError::NoSuchDraft(d) => Problem::new(
            code::NO_SUCH_DRAFT,
            format!("There is no draft {} in {name}.", d.0),
        ),
        DraftError::NotNow { state, .. } => Problem::new(
            code::NOT_NOW,
            match state {
                DraftState::Sending => "This draft is in the outbox already.".to_owned(),
                DraftState::Sent => "This draft is sent.".to_owned(),
                DraftState::Discarded => "This draft is deleted.".to_owned(),
                DraftState::Conflict => {
                    "This draft also changed elsewhere: keep one version first.".to_owned()
                }
                DraftState::GoneElsewhere => {
                    "This draft was deleted or sent elsewhere: keep it as a draft first.".to_owned()
                }
                state => format!("This draft is {state}: not now."),
            },
        ),
        DraftError::TooLong { .. } => Problem::new(
            code::TOO_LARGE,
            "Too long for a mail: 512 KB of text at most.",
        ),
        DraftError::NoSuchAttachment(a) => Problem::new(
            code::NO_SUCH_ATTACHMENT,
            format!("The draft has no attachment {}.", a.0),
        ),
        DraftError::NoSuchEntry(e) => Problem::new(
            code::NO_SUCH_ENTRY,
            format!("There is no outbox entry {} in {name}.", e.0),
        ),
        DraftError::Transition { .. } | DraftError::CopyTransition { .. } => Problem::new(
            code::NOT_NOW,
            "The message has moved on in the outbox meanwhile.",
        ),
        DraftError::Paused(pause) => Problem::new(
            code::DISK_FULL,
            format!(
                "{name}: not written, {}",
                crate::daemon::paused_words(pause)
            ),
        ),
        e @ (DraftError::NoSuchVersion { .. } | DraftError::Store(_)) => {
            tracing::error!(error = %e, "a draft's write");
            Problem::new(
                code::STORE_ERROR,
                format!("{name}: the draft could not be written: {e}."),
            )
        }
    }
}

fn store_problem(name: &str, e: impl std::fmt::Display) -> Problem {
    tracing::error!(error = %e, "reading a draft");
    Problem::new(
        code::STORE_ERROR,
        format!("{name}: the draft could not be read: {e}."),
    )
}

fn no_draft(name: &str, draft: DraftId) -> Problem {
    problem(name, DraftError::NoSuchDraft(draft))
}

/// The draft as kept, read back after a write.
fn kept(store: &Store, name: &str, draft: DraftId) -> Result<Draft, Problem> {
    store
        .draft(draft)
        .map_err(|e| store_problem(name, e))?
        .ok_or_else(|| no_draft(name, draft))
}

fn saved(draft: &Draft) -> DraftSavedAnswer {
    DraftSavedAnswer {
        draft: draft.id.0,
        state: draft.state,
        saved_at: utc(draft.saved_at),
    }
}

fn draft_answer(draft: Draft, created: bool) -> DraftAnswer {
    let people = |list: Vec<owl_store::Person>| list.into_iter().map(person).collect();
    DraftAnswer {
        draft: draft.id.0,
        created,
        mode: draft.mode,
        state: draft.state,
        from: person(draft.from),
        fields: DraftFieldsLine {
            to: people(draft.fields.to),
            cc: people(draft.fields.cc),
            bcc: people(draft.fields.bcc),
            subject: draft.fields.subject,
            text: draft.fields.text,
            signed: draft.fields.signed,
            formats: draft.fields.formats,
        },
        attachments: draft.attachments.into_iter().map(file).collect(),
        conversation: draft.conversation,
        answered: draft.answered,
        saved_at: utc(draft.saved_at),
        left_out: Vec::new(),
        why: Vec::new(),
        signature: String::new(),
        received: None,
    }
}

fn file(a: owl_store::DraftAttachment) -> DraftFile {
    DraftFile {
        id: a.id.0,
        name: a.name,
        mime_type: a.mime_type,
        size: a.size,
    }
}

fn store_people(list: Vec<owl_link::Person>) -> Vec<owl_store::Person> {
    list.into_iter()
        .map(|p| owl_store::Person {
            name: p.name.filter(|n| !n.trim().is_empty()),
            address: p.address.trim().to_owned(),
        })
        .collect()
}

/// What `draft_open` asks.
pub(crate) struct Opening {
    pub mode: DraftMode,
    pub conversation: Option<ConversationId>,
    pub message: Option<LocalId>,
    pub draft: Option<DraftId>,
    /// A new message from a `mailto:` link.
    pub mailto: Option<String>,
}

/// `draft_open`: the draft named, or the conversation's own, opened in the
/// composer; else a new one, resolved from the message answered.
pub(crate) async fn draft_open(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    opening: Opening,
) -> Result<Value, Problem> {
    not_an_agent(peer)?;
    if opening.draft.is_none() && opening.mode != DraftMode::New && opening.conversation.is_none() {
        return Err(Problem::new(
            owl_link::code::BAD_REQUEST,
            "A reply or a forward names its conversation.",
        ));
    }
    // A link fills a new message only, and only what owl-compose reads of
    // it (CONT-14): read before anything is written.
    let link =
        match &opening.mailto {
            Some(_) if opening.mode != DraftMode::New || opening.draft.is_some() => {
                return Err(Problem::new(
                    owl_link::code::BAD_REQUEST,
                    "A mailto: link opens a new message only.",
                ));
            }
            Some(link) => Some(owl_compose::mailto(link).map_err(|_| {
                Problem::new(code::BAD_MAILTO, "This mailto: link does not decode.")
            })?),
            None => None,
        };
    let account = account(daemon, id)?;
    let lang = crate::gestures::account_lang(&account.writer).await;
    let who = who(peer);
    let (name, from, mut me, signature) = (
        account.name.clone(),
        account.from.clone(),
        account.me.clone(),
        account.signature.clone(),
    );
    let (offered, own) = (account.offered.clone(), account.own.clone());
    let open = move |store: &mut Store| {
        if let Some(draft) = opening.draft {
            return open_again(store, &name, draft);
        }
        if let (DraftMode::Reply | DraftMode::ReplyAll | DraftMode::Forward, Some(c)) =
            (opening.mode, opening.conversation)
            && let Some(draft) = conversation_draft(store, &name, c)?
        {
            return open_again(store, &name, draft);
        }
        if opening.mode == DraftMode::ReplyAll {
            // And every address Gmail sent his mail from, even those at
            // other providers, never offered (richer-writing.md 3.2).
            let found = store.sent_from(&own).map_err(|e| store_problem(&name, e))?;
            me.extend(found.into_iter().map(|f| f.address));
        }
        let me = Me::new(&me);
        let mut new = resolve(store, &name, &opening, from, &offered, &me, lang)?;
        let why = std::mem::take(&mut new.why);
        let received = new.received.take();
        let left_out = match link {
            Some(link) => {
                new.draft.fields = from_link(&link);
                link.left_out
            }
            None => Vec::new(),
        };
        // Only here, on a draft made: one opened again is as it was left.
        // The signature is a block under the text (richer-writing.md
        // section 2.6), added when the message is built.
        let address = &new.draft.from.address;
        new.draft.fields.signed = has_signature(store.dir(), address, signature.of(address));
        let created = store
            .create_draft(
                &who,
                &new.draft,
                &user_rights(&name),
                &mut Pace::new(),
                Instant::now(),
            )
            .map_err(|e| problem(&name, e))?;
        for part in new.attachments {
            store
                .attach_opening(created.draft, &part.name, &part.mime_type, &part.bytes)
                .map_err(|e| problem(&name, e))?;
        }
        tracing::info!(
            draft = created.draft.0,
            mode = %opening.mode,
            mailto = opening.mailto.is_some(),
            "draft opened, new"
        );
        let mut answer = draft_answer(kept(store, &name, created.draft)?, true);
        answer.left_out = left_out;
        answer.why = why;
        answer.received = received;
        Ok(answer)
    };
    let (held, by, of) = (Arc::clone(&daemon.held), peer.clone(), id.clone());
    let opened = on_store(&account, move |store| {
        let opened = open(store)?;
        // On the writer, with the opening: what closes the drafts of a
        // connection that ended comes before it or sees it (held).
        held.hold(&by, &of, DraftId(opened.draft));
        Ok(opened)
    })
    .await?;
    let opened = DraftAnswer {
        signature: plain_signature(daemon, id)
            .of(&opened.from.address)
            .to_owned(),
        ..opened
    };
    answer(opened)
}

/// A new message's fields from a `mailto:` link: To, Cc, the subject, the
/// text; never a Bcc.
/// A formatted draft with no format yet.
const FORMATTED: &str = "[]";

fn from_link(link: &owl_compose::Mailto) -> DraftFields {
    let people = |list: &[Mailbox]| {
        list.iter()
            .map(|m| owl_store::Person {
                name: m.name.clone(),
                address: m.address.clone(),
            })
            .collect()
    };
    DraftFields {
        to: people(&link.to),
        cc: people(&link.cc),
        bcc: Vec::new(),
        subject: link.subject.clone(),
        text: link.body.clone(),
        signed: false,
        // A new mail starts formatted (richer-writing.md, choice 8).
        formats: Some(FORMATTED.to_owned()),
    }
}

/// What the user's own writes read of an agent's rights: nothing.
static USER: Audience = Audience::User;

/// The user's: no agent's right is read.
fn user_rights(name: &str) -> Rights<'_> {
    Rights {
        account: name,
        agents_on: false,
        agents_do: AgentsDo::Read,
        agents_read: &USER,
    }
}

/// A draft opened again in the composer: one the user may still change,
/// or one that ended empty under a composer still on it (the store
/// has it open again; section 4).
fn open_again(store: &mut Store, name: &str, draft: DraftId) -> Result<DraftAnswer, Problem> {
    store
        .set_draft_open(draft, true)
        .map_err(|e| problem(name, e))?;
    let found = kept(store, name, draft)?;
    if !found.state.live() {
        return Err(problem(
            name,
            DraftError::NotNow {
                draft,
                state: found.state,
            },
        ));
    }
    tracing::info!(draft = draft.0, "draft opened again");
    Ok(draft_answer(found, false))
}

/// The conversation's draft of ours the user may change, the newest.
fn conversation_draft(
    store: &Store,
    name: &str,
    conversation: ConversationId,
) -> Result<Option<DraftId>, Problem> {
    let rows = store
        .conversation_drafts(conversation)
        .map_err(|e| store_problem(name, e))?;
    Ok(rows.into_iter().find_map(|row| match row.draft {
        DraftRef::Ours(id) => Some(id),
        DraftRef::Elsewhere(_) => None,
    }))
}

/// A new draft, and the files a forward starts with.
struct Resolved {
    draft: NewDraft,
    attachments: Vec<owl_compose::Attachment>,
    /// A reply's lines: why it goes where it goes.
    why: Vec<owl_types::ReplyWhy>,
    /// The offered address the message answered was written to.
    received: Option<String>,
}

/// Its fields resolved by `owl-compose` from the message answered
/// (writing.md, section 3): the one named, else the conversation's newest
/// not from the user.
fn resolve(
    store: &mut Store,
    name: &str,
    opening: &Opening,
    from: owl_store::Person,
    offered: &[owl_config::SendingAs],
    me: &Me,
    lang: Lang,
) -> Result<Resolved, Problem> {
    let (Some(conversation), mode @ (DraftMode::Reply | DraftMode::ReplyAll | DraftMode::Forward)) =
        (opening.conversation, opening.mode)
    else {
        return Ok(Resolved {
            draft: NewDraft {
                mode: DraftMode::New,
                conversation: None,
                answered: None,
                from,
                fields: DraftFields {
                    formats: Some(FORMATTED.to_owned()),
                    ..DraftFields::default()
                },
                in_reply_to: None,
                references: Vec::new(),
            },
            attachments: Vec::new(),
            why: Vec::new(),
            received: None,
        });
    };
    let answered = match opening.message {
        Some(message) => Some(message),
        None => store
            .to_answer(conversation, |address| me.contains(address))
            .map_err(|e| store_problem(name, e))?,
    };
    let answered = answered.ok_or_else(|| {
        Problem::new(
            code::NO_SUCH_CONVERSATION,
            format!("There is no conversation {conversation} in {name}."),
        )
    })?;
    let (raw, internal_date) = store
        .original(answered)
        .map_err(|e| original_problem(name, e))?;
    let original = Original {
        raw: &raw,
        internal_date,
    };
    // The address it was written to, when offered (section 3.2).
    let addresses: Vec<String> = offered.iter().map(|o| o.address.clone()).collect();
    let received = owl_compose::received_at(&original, &addresses)
        .and_then(|at| offered.iter().find(|o| o.address == at))
        .cloned();
    let from = received.clone().map_or(from, as_person);
    let received = received.map(|r| r.address);
    let mailbox = mailbox(&from);
    let replied = |answer| {
        owl_compose::reply(&original, answer, me, mailbox.clone(), lang)
            .map(|replied| (replied.draft, replied.why))
    };
    let (composed, why) = match mode {
        DraftMode::Forward => {
            owl_compose::forward(&original, mailbox.clone(), lang).map(|draft| (draft, Vec::new()))
        }
        DraftMode::ReplyAll => replied(Reply::ReplyAll),
        _ => replied(Reply::Reply),
    }
    .ok_or_else(|| {
        Problem::new(
            code::BAD_FILE,
            "The message answered cannot be read: write a new message instead.",
        )
    })?;
    let people = |list: Vec<Mailbox>| {
        list.into_iter()
            .map(|m| owl_store::Person {
                name: m.name,
                address: m.address,
            })
            .collect()
    };
    Ok(Resolved {
        draft: NewDraft {
            mode,
            conversation: Some(conversation),
            answered: Some(answered),
            from,
            fields: DraftFields {
                to: people(composed.to),
                cc: people(composed.cc),
                bcc: people(composed.bcc),
                subject: composed.subject,
                text: composed.text,
                signed: false,
                // A reply to a mail with no HTML part starts in plain
                // text (richer-writing.md, choice 8).
                formats: (mode == DraftMode::Forward
                    || composed.quote.as_ref().is_some_and(|q| q.html.is_some()))
                .then(|| FORMATTED.to_owned()),
            },
            in_reply_to: composed.in_reply_to,
            references: composed.references,
        },
        attachments: composed.attachments,
        why,
        received,
    })
}

fn original_problem(name: &str, error: ReadError) -> Problem {
    match error {
        ReadError::HeadersOnly(_) => Problem::new(
            code::NOT_COPIED,
            "The message answered is not copied whole yet: open it first, then answer.",
        ),
        ReadError::NoSuchMessage(m) => {
            let refusal = owl_store::Refusal::NoSuchMessage(m);
            Problem::new(refusal.code(), refusal.to_string())
        }
        ReadError::Damaged(_) => Problem::new(
            code::BAD_FILE,
            "The message answered is damaged on this computer: write a new message instead.",
        ),
        ReadError::Store(e) => store_problem(name, e),
    }
}

fn mailbox(person: &owl_store::Person) -> Mailbox {
    Mailbox::new(person.name.as_deref(), &person.address)
}

/// `draft_save`: the whole draft, committed before the answer.
pub(crate) async fn draft_save(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
    fields: DraftFieldsLine,
) -> Result<Value, Problem> {
    not_an_agent(peer)?;
    let account = account(daemon, id)?;
    let name = account.name.clone();
    let fields = DraftFields {
        to: store_people(fields.to),
        cc: store_people(fields.cc),
        bcc: store_people(fields.bcc),
        subject: fields.subject,
        text: fields.text,
        signed: fields.signed,
        formats: fields.formats,
    };
    let (held, by, of) = (Arc::clone(&daemon.held), peer.clone(), id.clone());
    let saved = on_store(&account, move |store| {
        store
            .save_draft(draft, &fields)
            .map_err(|e| problem(&name, e))?;
        let now = saved(&kept(store, &name, draft)?);
        // Who saves an open draft has its composer on it: a window whose
        // link came back saves before it says so, or instead (held).
        if now.state == DraftState::Open {
            held.hold(&by, &of, draft);
        }
        Ok(now)
    })
    .await?;
    answer(saved)
}

/// `draft_from`: De changed (richer-writing.md section 3.2): the draft
/// goes from an address the account sends from, with its name, and its
/// signature block is that address's.
pub(crate) async fn draft_from(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
    from: String,
) -> Result<Value, Problem> {
    not_an_agent(peer)?;
    let account = account(daemon, id)?;
    let sending = {
        let config = read(&daemon.config);
        config
            .accounts
            .iter()
            .find(|a| &a.id == id)
            .and_then(|a| a.sends_from(&from))
    }
    .ok_or_else(|| {
        Problem::new(
            code::BAD_REQUEST,
            format!("{} does not send from this address.", account.name),
        )
    })?;
    let plain = account.signature.of(&sending.address).to_owned();
    let name = account.name.clone();
    let from = as_person(sending);
    let signature = plain.clone();
    let changed = on_store(&account, move |store| {
        let signed = has_signature(store.dir(), &from.address, &signature);
        store
            .set_draft_from(draft, &from, signed)
            .map_err(|e| problem(&name, e))?;
        Ok(draft_answer(kept(store, &name, draft)?, false))
    })
    .await?;
    tracing::info!(draft = draft.0, "draft's From changed");
    answer(DraftAnswer {
        signature: plain,
        ..changed
    })
}

/// `draft_attach`: the file the user chose, its bytes copied into the
/// store at once (rule 1), so the draft keeps it if the file moves.
pub(crate) async fn draft_attach(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
    path: PathBuf,
) -> Result<Value, Problem> {
    crate::daemon::only_the_user(
        peer,
        "Agents do not attach files from this computer: Hocus Owl opens no path an agent names.",
    )?;
    let account = account(daemon, id)?;
    let name = account.name.clone();
    let read = tokio::task::spawn_blocking(move || read_file(&path)).await;
    let (file_name, bytes) = match read {
        Ok(read) => read?,
        Err(e) => {
            tracing::error!(error = %e, "reading a file to attach: its thread ended badly");
            return Err(Problem::new(code::BAD_FILE, "The file could not be read."));
        }
    };
    let mime_type = mime_type_of(&file_name).to_owned();
    let attached = on_store(&account, move |store| {
        let attachment = store
            .attach(&Actor::User, draft, &file_name, &mime_type, &bytes)
            .map_err(|e| problem(&name, e))?;
        kept(store, &name, draft)?
            .attachments
            .into_iter()
            .find(|a| a.id == attachment)
            .map(file)
            .ok_or_else(|| store_problem(&name, "the attachment is not there"))
    })
    .await?;
    tracing::info!(draft = draft.0, size = attached.size, "file attached");
    answer(attached)
}

/// The file's name as shown and its bytes; refused when it is no regular
/// file (a FIFO would block), or larger than any mail. Off the event loop.
fn read_file(path: &Path) -> Result<(String, Vec<u8>), Problem> {
    let bad = |words: &str| Problem::new(code::BAD_FILE, words);
    if !path.is_absolute() {
        return Err(bad("A file to attach is named by its whole path."));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| bad("A file to attach is named by its whole path."))?;
    let unreadable = |e: std::io::Error| {
        // Never the path in the logs: it may hold a name.
        tracing::info!(error = %e, "a file to attach does not read");
        bad("The file could not be read: it may have moved, or be unreadable.")
    };
    let meta = std::fs::metadata(path).map_err(unreadable)?;
    if !meta.is_file() {
        return Err(bad("Only a file can be attached, not a folder."));
    }
    if meta.len() > MOST_ATTACHED {
        return Err(Problem::new(
            code::TOO_LARGE,
            format!(
                "The file is too large for a mail: {} MB at most.",
                MOST_ATTACHED / (1024 * 1024)
            ),
        ));
    }
    let bytes = std::fs::read(path).map_err(unreadable)?;
    if bytes.len() as u64 > MOST_ATTACHED {
        return Err(Problem::new(
            code::TOO_LARGE,
            "The file grew too large for a mail while it was read.",
        ));
    }
    Ok((name, bytes))
}

/// The type from the name's extension, else `application/octet-stream`
/// (writing.md, section 4).
fn mime_type_of(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "ics" => "text/calendar",
        "eml" => "message/rfc822",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "zip" => "application/zip",
        "json" => "application/json",
        "xml" => "application/xml",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// `draft_detach`: a file taken off the draft.
pub(crate) async fn draft_detach(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
    attachment: i64,
) -> Result<Value, Problem> {
    not_an_agent(peer)?;
    let account = account(daemon, id)?;
    let name = account.name.clone();
    let detached = on_store(&account, move |store| {
        store
            .detach(&Actor::User, draft, DraftAttachmentId(attachment))
            .map_err(|e| problem(&name, e))?;
        Ok(saved(&kept(store, &name, draft)?))
    })
    .await?;
    answer(detached)
}

/// `draft_close`: the composer closed, the draft kept, or ended when it
/// is empty, a version of it on the server then going to the Trash
/// (writing.md section 4). Its upload is the uploads' pass's.
pub(crate) async fn draft_close(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
) -> Result<Value, Problem> {
    not_an_agent(peer)?;
    let account = account(daemon, id)?;
    let name = account.name.clone();
    daemon.held.release(peer, id, draft);
    let closed = on_store(&account, move |store| close(store, &name, draft)).await?;
    answer(closed)
}

/// The composer closed on the draft, by `draft_close` or with its
/// connection ([`held`]): kept, or ended when it is empty. The draft as
/// it is then.
fn close(store: &mut Store, name: &str, draft: DraftId) -> Result<DraftSavedAnswer, Problem> {
    store
        .set_draft_open(draft, false)
        .map_err(|e| problem(name, e))?;
    Ok(saved(&kept(store, name, draft)?))
}

/// `draft_choose`: the user's answer to a draft changed elsewhere (section
/// 4); the window's alone. What it leaves to upload goes at once.
pub(crate) async fn draft_choose(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
    choice: owl_link::DraftChoice,
) -> Result<Value, Problem> {
    use owl_link::DraftChoice;
    use owl_store::{Gone, Keep};
    the_window(
        peer,
        "Only the user chooses between a draft's versions, in Hocus Owl's window.",
    )?;
    let account = account(daemon, id)?;
    let name = account.name.clone();
    let signature = account.signature.clone();
    let lang = crate::gestures::account_lang(&account.writer).await;
    let chosen = on_store(&account, move |store| {
        let done = match choice {
            DraftChoice::KeepMine => store.resolve_conflict(draft, Keep::Mine),
            DraftChoice::KeepTheirs => store.resolve_conflict(draft, Keep::Theirs),
            DraftChoice::KeepBoth => store.resolve_conflict(draft, Keep::Both),
            DraftChoice::KeepGone => store.resolve_gone(draft, Gone::Keep),
            DraftChoice::LeaveGone => store.resolve_gone(draft, Gone::Leave),
        };
        done.map_err(|e| problem(&name, e))?;
        if !matches!(choice, DraftChoice::KeepTheirs | DraftChoice::LeaveGone) {
            record_upload(store, &name, draft, lang, &signature)?;
        }
        Ok(saved(&kept(store, &name, draft)?))
    })
    .await?;
    account.writer.outbox().ring();
    answer(chosen)
}

/// `draft_discard`: Supprimer, which Annuler undoes; the window's alone.
pub(crate) async fn draft_discard(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
) -> Result<Value, Problem> {
    the_window(
        peer,
        "Only the user deletes a draft, with Supprimer in Hocus Owl's window.",
    )?;
    let account = account(daemon, id)?;
    let name = account.name.clone();
    let who = who(peer);
    let discarded = on_store(&account, move |store| {
        store
            .discard_draft(&who, draft, &user_rights(&name))
            .map_err(|e| problem(&name, e))
    })
    .await?;
    daemon.held.release(peer, id, draft);
    account.writer.outbox().ring();
    answer(DiscardAnswer {
        journal: discarded.record.0,
    })
}

/// `send`: Envoyer. In one job on the store's writer (SYNC-21): the draft
/// as saved built into its exact bytes (a plain server's copy with its
/// `Bcc:` beside them), the entry written `held`, the draft `sending`; a
/// second `send` finds nothing to send. The window's alone; refused for a
/// plain account whose submission server is not set.
pub(crate) async fn send(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    draft: DraftId,
) -> Result<Value, Problem> {
    the_window(
        peer,
        "Only the user sends mail, with Envoyer in Hocus Owl's window.",
    )?;
    let account = account(daemon, id)?;
    if !account.submits {
        return Err(Problem::new(
            code::NO_SMTP,
            format!(
                "{} has no server to send mail through: set it in its settings.",
                account.name
            ),
        ));
    }
    let lang = crate::gestures::account_lang(&account.writer).await;
    let name = account.name.clone();
    let provider = account.provider;
    let signature = account.signature.clone();
    let entry = on_store(&account, move |store| {
        enqueue(store, &name, provider, draft, lang, &signature)
    })
    .await?;
    daemon.held.release(peer, id, draft);
    tracing::info!(draft = draft.0, entry = entry.0, "send held");
    answer(SendAnswer {
        entry: entry.0,
        state: OutboxState::Held,
        hold_ms: hold_ms(),
    })
}

fn enqueue(
    store: &mut Store,
    name: &str,
    provider: Provider,
    id: DraftId,
    lang: Lang,
    signature: &Plain,
) -> Result<OutboxId, Problem> {
    let draft = kept(store, name, id)?;
    if !matches!(draft.state, DraftState::Open | DraftState::Closed) {
        return Err(problem(
            name,
            DraftError::NotNow {
                draft: id,
                state: draft.state,
            },
        ));
    }
    let composed = composed(store, name, &draft, lang, signature)?;
    let from = composed.from.clone();
    let service = match provider {
        Provider::Gmail => "Gmail",
        Provider::Imap => "The server",
    };
    let refused = |e: owl_compose::Refusal| cannot_send(name, service, &e);
    let stamp = Stamp {
        message_id: owl_compose::new_message_id(&from).map_err(refused)?,
        date: owl_compose::local_date(chrono::Utc::now().timestamp())
            .unwrap_or_else(|| chrono::Utc::now().fixed_offset()),
    };
    let known = store.server_limits().map_err(|e| store_problem(name, e))?;
    let limits = Limits {
        size: known.smtp_size.unwrap_or(Limits::GMAIL.size),
        ..Limits::GMAIL
    };
    let built = owl_compose::build(&composed, &stamp, &limits).map_err(refused)?;
    // Who files the copy in Envoyés (writing.md section 6): Gmail, or a
    // plain server seen doing it; else the account appends it, with the
    // Bcc the message never says (CONT-02).
    let server_files = provider == Provider::Gmail || known.sent_copy == Some(SentCopyBy::Server);
    let with_bcc = (provider == Provider::Imap)
        .then(|| owl_compose::with_bcc_field(&built.bytes, &composed.bcc));
    let (entry, _) = store
        .enqueue(
            id,
            &NewSend {
                fields: &draft.fields,
                message_id: &stamp.message_id,
                bytes: &built.bytes,
                with_bcc: with_bcc.as_deref(),
                from: &built.envelope.from,
                recipients: &built.envelope.recipients,
                sent_copy: if server_files {
                    SentCopy::ServerSaves
                } else {
                    SentCopy::Pending
                },
            },
        )
        .map_err(|e| problem(name, e))?;
    Ok(entry)
}

/// The draft as `owl-compose` builds it: its files read from the store,
/// a reply's or a forward's quote from the message answered as it is now,
/// and, when the draft is signed, its From address's signature as a block
/// (`plain` the configuration's text, its HTML and images from the
/// account's folder).
fn composed(
    store: &mut Store,
    name: &str,
    draft: &Draft,
    lang: Lang,
    plain: &Plain,
) -> Result<owl_compose::Draft, Problem> {
    let mut attachments = Vec::with_capacity(draft.attachments.len());
    for a in &draft.attachments {
        let bytes = store
            .draft_blob(&a.blob)
            .map_err(|e| store_problem(name, e))?
            .ok_or_else(|| {
                Problem::new(
                    code::BAD_FILE,
                    format!(
                        "\"{}\" is missing or damaged on this computer: attach it again.",
                        a.name
                    ),
                )
            })?;
        attachments.push(owl_compose::Attachment {
            name: a.name.clone(),
            mime_type: a.mime_type.clone(),
            bytes,
        });
    }
    let from = mailbox(&draft.from);
    let (quote, inline) = quoted(store, draft, &from, lang);
    let mailboxes = |list: &[owl_store::Person]| list.iter().map(mailbox).collect();
    Ok(owl_compose::Draft {
        from: from.clone(),
        to: mailboxes(&draft.fields.to),
        cc: mailboxes(&draft.fields.cc),
        bcc: mailboxes(&draft.fields.bcc),
        subject: draft.fields.subject.clone(),
        text: draft.fields.text.clone(),
        formats: draft
            .fields
            .formats
            .as_deref()
            .map(|json| owl_compose::rich::Formats::from_json(json, &draft.fields.text)),
        signature: draft.fields.signed.then(|| {
            let dir = crate::signatures::dir(store.dir(), &draft.from.address);
            crate::signatures::load(&dir, plain.of(&draft.from.address))
        }),
        quote,
        in_reply_to: draft.in_reply_to.clone(),
        references: draft.references.clone(),
        attachments,
        inline,
        lang,
    })
}

/// A version of the draft for the server's Drafts, recorded to be
/// uploaded (writing.md section 4): its own Message-ID, `<128 random
/// bits@the From domain>` (CONT-39); a reply's the thread's references, a
/// new message's `References` the previous version's, so every version
/// stays in one Gmail conversation; `Date` the save's. `None` when the
/// draft is no longer one to upload.
pub(crate) fn record_upload(
    store: &mut Store,
    name: &str,
    id: DraftId,
    lang: Lang,
    signature: &Plain,
) -> Result<Option<owl_store::RecordId>, Problem> {
    let draft = kept(store, name, id)?;
    if !matches!(draft.state, DraftState::Open | DraftState::Closed) {
        return Ok(None);
    }
    let mut composed = composed(store, name, &draft, lang, signature)?;
    if draft.mode == DraftMode::New {
        let versions = store.versions(id).map_err(|e| store_problem(name, e))?;
        composed.references = versions
            .last()
            .map(|v| v.message_id.clone())
            .into_iter()
            .collect();
    }
    let refused = |e: owl_compose::Refusal| cannot_send(name, "The server", &e);
    let stamp = Stamp {
        message_id: owl_compose::new_message_id(&composed.from).map_err(refused)?,
        date: owl_compose::local_date(chrono::Utc::now().timestamp())
            .unwrap_or_else(|| chrono::Utc::now().fixed_offset()),
    };
    let bytes = owl_compose::build_draft(&composed, &stamp).map_err(refused)?;
    let words = draft.fields.text.split_whitespace().count() as u32;
    let (recorded, _) = store
        .record_version(
            &owl_store::Who::user(),
            id,
            &stamp.message_id,
            &bytes,
            words,
        )
        .map_err(|e| problem(name, e))?;
    Ok(Some(recorded.record))
}

/// A reply's or a forward's quote, and a forward's parts its HTML names,
/// from the message answered as it is now (writing.md, section 2: built
/// at sending, not kept in the draft). The remote images it shows stay
/// out (their `alt` text). Gone, or not whole here: the message goes
/// without.
fn quoted(
    store: &mut Store,
    draft: &Draft,
    from: &Mailbox,
    lang: Lang,
) -> (Option<owl_compose::Quote>, Vec<owl_compose::Inline>) {
    let Some(answered) = draft.answered.filter(|_| draft.mode != DraftMode::New) else {
        return (None, Vec::new());
    };
    let (raw, internal_date) = match store.original(answered) {
        Ok(original) => original,
        Err(e) => {
            tracing::warn!(draft = draft.id.0, error = %e, "the message answered does not read: sent without its quote");
            return (None, Vec::new());
        }
    };
    let original = Original {
        raw: &raw,
        internal_date,
    };
    let composed = match draft.mode {
        DraftMode::Forward => owl_compose::forward(&original, from.clone(), lang),
        _ => owl_compose::reply(&original, Reply::Reply, &Me::default(), from.clone(), lang)
            .map(|replied| replied.draft),
    };
    match composed {
        Some(composed) => (composed.quote, composed.inline),
        None => {
            tracing::warn!(
                draft = draft.id.0,
                "the message answered does not parse: sent without its quote"
            );
            (None, Vec::new())
        }
    }
}

/// Why the draft cannot go as it is; `service`, who takes it ("Gmail").
fn cannot_send(name: &str, service: &str, refusal: &owl_compose::Refusal) -> Problem {
    use owl_compose::Refusal;
    let words = match refusal {
        Refusal::NoRecipient => "The message has no recipient.".to_owned(),
        Refusal::TooManyRecipients { count, limit } => {
            format!("{count} recipients: {service} takes {limit} at most.")
        }
        Refusal::BadAddress { address } => format!("\"{address}\" is not a complete address."),
        Refusal::TooLarge { size, limit } => format!(
            "The message is too large: {} MB, {} MB at most.",
            size.div_ceil(1024 * 1024),
            limit / (1024 * 1024)
        ),
        Refusal::NoRandom => {
            tracing::error!("no random bytes for a message");
            format!("{name}: the message could not be built: the system gave no random bytes.")
        }
    };
    Problem::new(code::CANNOT_SEND, words)
}

/// `outbox`: the bar's actions, each from the states it is offered in.
/// Renvoyer submits again: the window's alone.
pub(crate) async fn outbox(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    entry: OutboxId,
    action: OutboxAction,
) -> Result<Value, Problem> {
    match action {
        OutboxAction::Resend => the_window(
            peer,
            "Only the user sends mail again, with Renvoyer in Hocus Owl's window.",
        )?,
        _ => crate::daemon::only_the_user(
            peer,
            "Agents do not act on the outbox: the user does, in Hocus Owl's window.",
        )?,
    }
    let account = account(daemon, id)?;
    let name = account.name.clone();
    let moved = on_store(&account, move |store| {
        let found = store
            .outbox_entry(entry)
            .map_err(|e| store_problem(&name, e))?
            .ok_or_else(|| problem(&name, DraftError::NoSuchEntry(entry)))?;
        use OutboxState::*;
        let (offered, to): (&[OutboxState], OutboxState) = match action {
            OutboxAction::Cancel => (&[Held], Cancelled),
            OutboxAction::Resend => (&[NotFound, Unknown], Queued),
            OutboxAction::KeepAsDraft => (&[Queued, Deferred, NotFound, Unknown], Cancelled),
            OutboxAction::Reopen => (&[Rejected], Cancelled),
        };
        if !offered.contains(&found.state) {
            return Err(Problem::new(
                code::NOT_NOW,
                match found.state {
                    Queued | Submitting | Accepted | Checking | Sent => {
                        "Too late: the message is on its way.".to_owned()
                    }
                    state => format!("Not now: the message is {state}."),
                },
            ));
        }
        store
            .outbox_move(entry, to, None)
            .map_err(|e| problem(&name, e))?;
        Ok(to)
    })
    .await?;
    tracing::info!(entry = entry.0, action = ?action, "outbox entry moved by the user");
    answer(OutboxAnswer {
        entry: entry.0,
        state: moved,
    })
}

/// Annuler during a hold: the account's newest send still held is
/// cancelled, the draft back in Brouillons (writing.md, section 10). The
/// user's programs only: an agent's Annuler never touches a send. `None`
/// when nothing is held.
pub(crate) async fn undo_held(writer: &Writer, name: &str) -> Result<Option<UndoAnswer>, Problem> {
    let owned = name.to_owned();
    let cancelled = writer
        .run(move |store| -> Result<Option<OutboxId>, Problem> {
            let held = store
                .outbox()
                .map_err(|e| store_problem(&owned, e))?
                .into_iter()
                .filter(|e| e.state == OutboxState::Held)
                .map(|e| e.id)
                .max();
            let Some(entry) = held else {
                return Ok(None);
            };
            store
                .outbox_move(entry, OutboxState::Cancelled, None)
                .map_err(|e| problem(&owned, e))?;
            Ok(Some(entry))
        })
        .await
        .map_err(|Gone| stopping(name))??;
    Ok(cancelled.map(|entry| {
        tracing::info!(entry = entry.0, "send cancelled during its hold");
        UndoAnswer {
            undone: 0,
            entry: Some(entry.0),
            words: "Not sent: the message is back among the drafts.".to_owned(),
            kind: None,
            by: Some(Actor::User),
            conversations: 0,
        }
    }))
}
/// Unsubscribing by mail (gmail-misses.md section 1.2): a new message to
/// the list's address with its `mailto:` subject and body only, no
/// signature, held in the outbox as any send (the user's gesture, needs
/// §6.4), from the offered address `message` was written to, as a reply
/// would be (richer-writing.md section 3.2), else the account's default.
/// `record` is the unsubscribing's, which names the entry.
pub(crate) async fn unsubscribe_by_mail(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    message: LocalId,
    record: i64,
    to: String,
    subject: Option<String>,
    body: Option<String>,
) -> Result<OutboxId, Problem> {
    let account = account(daemon, id)?;
    if !account.submits {
        return Err(Problem::new(
            code::NO_SMTP,
            format!(
                "{} has no server to send mail through: set it in its settings.",
                account.name
            ),
        ));
    }
    let lang = crate::gestures::account_lang(&account.writer).await;
    let (name, from, provider) = (account.name.clone(), account.from.clone(), account.provider);
    let offered = account.offered.clone();
    on_store(&account, move |store| {
        let from = received_from(store, message, &offered).map_or(from, as_person);
        let draft = NewDraft {
            mode: DraftMode::New,
            conversation: None,
            answered: None,
            from,
            fields: DraftFields {
                to: vec![owl_store::Person {
                    name: None,
                    address: to,
                }],
                subject: subject.unwrap_or_default(),
                text: body.unwrap_or_default(),
                signed: false,
                formats: None,
                ..DraftFields::default()
            },
            in_reply_to: None,
            references: Vec::new(),
        };
        let created = store
            .create_draft(
                &owl_store::Who::user(),
                &draft,
                &user_rights(&name),
                &mut Pace::new(),
                Instant::now(),
            )
            .map_err(|e| problem(&name, e))?;
        let entry = enqueue(store, &name, provider, created.draft, lang, &Plain(None))?;
        store
            .unsubscribe_by_entry(record, entry.0)
            .map_err(|e| store_problem(&name, e))?;
        Ok(entry)
    })
    .await
}

/// The offered address `message` was written to, as a reply picks it;
/// `None` when it names none or cannot be read.
fn received_from(
    store: &mut Store,
    message: LocalId,
    offered: &[owl_config::SendingAs],
) -> Option<owl_config::SendingAs> {
    let (raw, internal_date) = store.original(message).ok()?;
    let original = Original {
        raw: &raw,
        internal_date,
    };
    let addresses: Vec<String> = offered.iter().map(|o| o.address.clone()).collect();
    let at = owl_compose::received_at(&original, &addresses)?;
    offered.iter().find(|o| o.address == at).cloned()
}

#[cfg(test)]
mod tests {
    use super::mime_type_of;

    #[test]
    fn a_file_s_type_comes_from_its_name() {
        assert_eq!(mime_type_of("Compte rendu.PDF"), "application/pdf");
        assert_eq!(mime_type_of("photo.jpeg"), "image/jpeg");
        assert_eq!(mime_type_of("notes"), "application/octet-stream");
        assert_eq!(mime_type_of("archive.tar.xz"), "application/octet-stream");
    }
}
