//! Agents' drafts (writing.md, section 7): `create_draft` and
//! `update_draft` from an `mcp` connection, each one journal record the
//! store checks (the "do" right, set apart, the pace) and Annuler undoes
//! for a creation. The draft is one like any other: built and uploaded by
//! the drafts' pass once its record ends. An agent's files come as bytes,
//! in pieces (`draft_attach_bytes`), kept in memory for its connection
//! until a draft names them; an attachment of the account's mail comes by
//! its id. The background process never opens a path an agent names.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use owl_compose::{Limits, Me};
use owl_link::{AgentAttachment, AgentDraftAnswer, Peer, Problem, Speaker, StagedAnswer};
use owl_store::{DraftFields, NewDraft, Refusal, Store};
use owl_types::{AccountId, AgentName, AgentsDo, ConversationId, DraftId, DraftMode};
use serde_json::Value;

use super::{Opening, account, kept, mime_type_of, on_store, problem, resolve, store_problem};
use crate::code;
use crate::daemon::{Daemon, answer, gesture_problem, who};
use crate::writer::{Allowed, Now};

/// A file an agent gives, at most (a tool call carries it whole; a bigger
/// one is the user's to attach).
pub(crate) const MOST_GIVEN: u64 = 10 * 1024 * 1024;
/// A piece of it on the link, decoded: under the link's 1 MiB lines once
/// in base64.
pub(crate) const PIECE: usize = 512 * 1024;
/// What one connection may hold staged at once.
const MOST_STAGED: u64 = 3 * MOST_GIVEN;
/// A staged file no draft named is forgotten after this.
const STAGED_FOR: Duration = Duration::from_secs(10 * 60);
/// A draft's text, in characters, at most.
const MOST_CHARS: usize = 100_000;
/// Recipients in `to`, or in `cc`, at most.
const MOST_RECIPIENTS: usize = 100;

/// The files agents are giving, in the background process's memory.
#[derive(Default)]
pub(crate) struct Staged {
    next: u64,
    files: HashMap<u64, StagedFile>,
}

struct StagedFile {
    peer: Peer,
    account: AccountId,
    name: String,
    mime_type: String,
    bytes: Vec<u8>,
    complete: bool,
    at: Instant,
}

/// Never the files themselves: only how many (logs hold no mail).
impl std::fmt::Debug for Staged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Staged")
            .field("files", &self.files.len())
            .finish()
    }
}

/// A piece given, as [`Staged::add`] takes it.
pub(crate) struct Given<'a> {
    pub name: String,
    pub mime_type: String,
    /// The file's number from its first piece's answer on.
    pub number: Option<u64>,
    pub last: bool,
    /// The file's bytes at most, and the words when it is over.
    pub most: u64,
    pub too_large: &'a str,
}

impl Staged {
    /// Those of a connection gone, or kept too long, forgotten.
    fn sweep(&mut self) {
        self.files
            .retain(|_, f| !f.peer.is_gone() && f.at.elapsed() < STAGED_FOR);
    }

    /// A piece of a file this connection gives: the file's number and its
    /// bytes so far. A file is given in pieces of at most [`PIECE`]
    /// bytes, its first piece starting it.
    pub(crate) fn add(
        &mut self,
        peer: &Peer,
        account: &AccountId,
        given: Given<'_>,
        bytes: &[u8],
    ) -> Result<(u64, u64), Problem> {
        self.sweep();
        let held: u64 = self
            .files
            .values()
            .filter(|f| f.peer.same(peer))
            .map(|f| f.bytes.len() as u64)
            .sum();
        if held + bytes.len() as u64 > MOST_STAGED {
            return Err(Problem::new(
                code::TOO_LARGE,
                "Too many files waiting: use those given first.",
            ));
        }
        let number = match given.number {
            Some(number) => {
                let ongoing = self.files.get(&number).is_some_and(|f| {
                    f.peer.same(peer)
                        && &f.account == account
                        && !f.complete
                        && f.name == given.name
                });
                if !ongoing {
                    return Err(bad(format!(
                        "No file {number} is being given on this connection: start it again."
                    )));
                }
                number
            }
            None => {
                self.next += 1;
                let number = self.next;
                self.files.insert(
                    number,
                    StagedFile {
                        peer: peer.clone(),
                        account: account.clone(),
                        name: given.name,
                        mime_type: given.mime_type,
                        bytes: Vec::new(),
                        complete: false,
                        at: Instant::now(),
                    },
                );
                number
            }
        };
        let Some(file) = self.files.get_mut(&number) else {
            return Err(bad("The file was forgotten meanwhile: give it again."));
        };
        if (file.bytes.len() + bytes.len()) as u64 > given.most {
            self.files.remove(&number);
            return Err(Problem::new(code::TOO_LARGE, given.too_large));
        }
        file.bytes.extend_from_slice(bytes);
        file.complete = given.last;
        file.at = Instant::now();
        Ok((number, file.bytes.len() as u64))
    }

    /// A file given whole on this connection, for this account, taken.
    pub(crate) fn take(
        &mut self,
        peer: &Peer,
        account: &AccountId,
        number: u64,
    ) -> Option<(String, String, Vec<u8>)> {
        self.sweep();
        let ours = self
            .files
            .get(&number)
            .is_some_and(|f| f.peer.same(peer) && &f.account == account && f.complete);
        let file = ours.then(|| self.files.remove(&number)).flatten()?;
        Some((file.name, file.mime_type, file.bytes))
    }
}

/// A file for the draft, its bytes in hand.
struct File {
    name: String,
    mime_type: String,
    bytes: Vec<u8>,
}

fn bad(words: impl Into<String>) -> Problem {
    Problem::new(owl_link::code::BAD_REQUEST, words)
}

/// The agent asking: an `mcp` connection's.
fn the_agent(peer: &Peer) -> Result<AgentName, Problem> {
    match &peer.hello().speaker {
        Speaker::Mcp { agent } => Ok(agent.clone()),
        Speaker::Window | Speaker::Cli => Err(Problem::new(
            code::NOT_ALLOWED,
            "Only an agent prepares a draft this way: the user writes his in the composer.",
        )),
    }
}

/// Refused before anything is read or kept: agents off, or the account's
/// "do" right short of drafts (the store checks it again as it writes).
fn may_draft(allowed: &Allowed) -> Result<(), Problem> {
    let refused = if !allowed.agents_on {
        Refusal::AgentsOff
    } else if allowed.agents_do < AgentsDo::Drafts {
        Refusal::NotAllowed {
            account: allowed.name.clone(),
            may: allowed.agents_do,
            needs: AgentsDo::Drafts,
        }
    } else {
        return Ok(());
    };
    Err(gesture_problem(&allowed.name, refused.into()))
}

/// `draft_attach_bytes`: a piece of an agent's file, kept for its
/// connection.
pub(crate) async fn draft_attach_bytes(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    piece: Piece,
) -> Result<Value, Problem> {
    the_agent(peer)?;
    let (_, allowed) = daemon.writer(id)?;
    may_draft(&allowed)?;
    let name = file_name(&piece.name)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(piece.piece.as_bytes())
        .map_err(|_| bad("A file's piece is not base64."))?;
    if bytes.len() > PIECE {
        return Err(bad("A file's piece holds 512 KiB at most."));
    }
    let mime_type = piece
        .mime_type
        .filter(|t| is_mime_type(t))
        .unwrap_or_else(|| mime_type_of(&name).to_owned());
    let given = Given {
        name,
        mime_type,
        number: piece.staged,
        last: piece.last,
        most: MOST_GIVEN,
        too_large: "This file weighs more than 10 MB: a bigger file is the user's to attach.",
    };
    let (number, size) = daemon
        .staged
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .add(peer, id, given, &bytes)?;
    answer(StagedAnswer {
        staged: number,
        size,
    })
}

/// `draft_attach_bytes`' arguments.
pub(crate) struct Piece {
    pub name: String,
    pub mime_type: Option<String>,
    pub staged: Option<u64>,
    pub piece: String,
    pub last: bool,
}

/// A file's name as the user will see it: never a path.
fn file_name(name: &str) -> Result<String, Problem> {
    let name = name.trim();
    if name.is_empty()
        || name.len() > 255
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control())
    {
        return Err(bad(
            "An attachment's name is a file's name, such as \"devis.pdf\": never a path.",
        ));
    }
    Ok(name.to_owned())
}

fn is_mime_type(t: &str) -> bool {
    let mut parts = t.split('/');
    let token = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
    };
    matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if token(a) && token(b))
}

/// The files named, in hand: staged ones taken from memory, the mail's
/// read from the store (refused when its mail is set apart).
async fn gather(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    agent: &AgentName,
    id: &AccountId,
    named: &[AgentAttachment],
) -> Result<Vec<File>, Problem> {
    let mut files = Vec::with_capacity(named.len());
    for attachment in named {
        match *attachment {
            AgentAttachment::Staged { staged } => {
                let file = daemon
                    .staged
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take(peer, id, staged);
                let Some(file) = file else {
                    return Err(bad(format!(
                        "No file {staged} was given whole on this connection: give it again."
                    )));
                };
                let (name, mime_type, bytes) = file;
                files.push(File {
                    name,
                    mime_type,
                    bytes,
                });
            }
            AgentAttachment::Mail { attachment } => {
                let (name, mime_type, bytes) =
                    crate::reading::attachment_for_draft(daemon, agent, id, attachment).await?;
                files.push(File {
                    name,
                    mime_type,
                    bytes,
                });
            }
        }
    }
    Ok(files)
}

/// Addresses as an agent gives them: `a@b` or `Name <a@b>`.
fn people(list: &[String], field: &str) -> Result<Vec<owl_store::Person>, Problem> {
    if list.len() > MOST_RECIPIENTS {
        return Err(bad(format!(
            "{} addresses in {field}: {MOST_RECIPIENTS} at most.",
            list.len()
        )));
    }
    list.iter().map(|given| person(given)).collect()
}

fn person(given: &str) -> Result<owl_store::Person, Problem> {
    let given = given.trim();
    let (name, address) = match given.rsplit_once('<') {
        Some((name, rest)) if rest.ends_with('>') => {
            let name = name.trim().trim_matches('"').trim();
            (
                (!name.is_empty()).then(|| name.to_owned()),
                rest.trim_end_matches('>').trim(),
            )
        }
        _ => (None, given),
    };
    let complete = address.len() <= 254
        && address.split('@').count() == 2
        && address.split('@').all(|part| !part.is_empty())
        && !address
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>,;:\"()[]\\".contains(c));
    let clean_name = name
        .as_deref()
        .is_none_or(|n| n.len() <= 200 && !n.chars().any(|c| c.is_control()));
    if !complete || !clean_name {
        return Err(bad(format!("\"{given}\" is not a complete address.")));
    }
    Ok(owl_store::Person {
        name,
        address: address.to_owned(),
    })
}

fn checked_text(text: &str) -> Result<(), Problem> {
    let chars = text.chars().count();
    if chars > MOST_CHARS {
        return Err(Problem::new(
            code::TOO_LARGE,
            format!("The text holds {chars} characters: a draft's holds 100,000 at most."),
        ));
    }
    Ok(())
}

/// What the draft would weigh as sent: its text, and its files in base64,
/// lines of 76 characters.
fn weight(text: &str, files: impl Iterator<Item = u64>) -> u64 {
    const HEADERS: u64 = 8 * 1024;
    let encoded = |n: u64| n.div_ceil(3) * 4 * 78 / 76 + 512;
    HEADERS + text.len() as u64 + files.map(encoded).sum::<u64>()
}

/// The draft against the server's size limit, refused in words over it.
fn fits(store: &Store, name: &str, service: &str, weight: u64) -> Result<(), Problem> {
    let known = store.server_limits().map_err(|e| store_problem(name, e))?;
    let limit = known.smtp_size.unwrap_or(Limits::GMAIL.size);
    if weight > limit {
        const MB: u64 = 1024 * 1024;
        return Err(Problem::new(
            code::TOO_LARGE,
            format!(
                "This draft would weigh {} MB; {service} takes at most {}.",
                weight.div_ceil(MB),
                limit / MB
            ),
        ));
    }
    Ok(())
}

fn service(provider: owl_config::Provider) -> &'static str {
    match provider {
        owl_config::Provider::Gmail => "Gmail",
        owl_config::Provider::Imap => "the server",
    }
}

/// The record's answer, read back from the store.
fn answered(
    store: &Store,
    name: &str,
    draft: DraftId,
    record: owl_store::RecordId,
) -> Result<AgentDraftAnswer, Problem> {
    let state = store
        .record_of(record)
        .map_err(|e| store_problem(name, e))?
        .map(|r| r.state)
        .ok_or_else(|| store_problem(name, "its record is missing"))?;
    let attachments = kept(store, name, draft)?.attachments.len() as u64;
    Ok(AgentDraftAnswer {
        draft: format!("d{}", draft.0),
        journal: record.0,
        state,
        attachments,
    })
}

/// `create_draft`'s arguments.
pub(crate) struct Creating {
    pub conversation: Option<ConversationId>,
    pub reply_all: bool,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: Option<String>,
    pub text: String,
    pub attachments: Vec<AgentAttachment>,
}

/// `create_draft`: an agent's draft, a reply resolved as the user's would
/// be, or a new message; one record, which Annuler removes.
pub(crate) async fn create_draft(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    asked: Creating,
) -> Result<Value, Problem> {
    let agent = the_agent(peer)?;
    let (_, allowed) = daemon.writer(id)?;
    may_draft(&allowed)?;
    checked_text(&asked.text)?;
    let cc = people(&asked.cc, "cc")?;
    let to = people(&asked.to, "to")?;
    match asked.conversation {
        Some(_) if !to.is_empty() => {
            return Err(bad(
                "A reply goes to its conversation's people: give cc to add some, not to.",
            ));
        }
        Some(_) if asked.subject.is_some() => {
            return Err(bad(
                "A reply keeps its conversation's subject: leave subject out.",
            ));
        }
        None if to.is_empty() => {
            return Err(bad(
                "A new message needs to: 1 to 100 addresses; a reply names its conversation.",
            ));
        }
        _ => {}
    }
    let files = gather(daemon, peer, &agent, id, &asked.attachments).await?;
    let account = account(daemon, id)?;
    let lang = crate::gestures::account_lang(&account.writer).await;
    let settings = daemon.settings(id, allowed);
    let pace = daemon.pace();
    let who = who(peer);
    let name = account.name.clone();
    let service = service(account.provider);
    let offered = account.offered.clone();
    let (from, me, signature) = (
        account.from.clone(),
        account.me.clone(),
        account.signature.clone(),
    );
    let made = on_store(&account, move |store| {
        let mut new = match asked.conversation {
            Some(conversation) => {
                let opening = Opening {
                    mode: match asked.reply_all {
                        true => DraftMode::ReplyAll,
                        false => DraftMode::Reply,
                    },
                    conversation: Some(conversation),
                    message: None,
                    draft: None,
                    mailto: None,
                };
                let mut resolved =
                    resolve(store, &name, &opening, from, &offered, &Me::new(&me), lang)?;
                resolved.draft.fields.cc.extend(cc);
                resolved.draft
            }
            None => NewDraft {
                mode: DraftMode::New,
                conversation: None,
                answered: None,
                from,
                fields: DraftFields {
                    to,
                    cc,
                    bcc: Vec::new(),
                    subject: asked.subject.unwrap_or_default(),
                    text: String::new(),
                    signed: false,
                    // An agent writes plain text.
                    formats: None,
                },
                in_reply_to: None,
                references: Vec::new(),
            },
        };
        // The signature goes as a block under the text, once: an agent's
        // text that ends with it has it taken out.
        let plain = signature.of(&new.from.address);
        new.fields.text = owl_compose::unsigned(&asked.text, plain).to_owned();
        new.fields.signed = super::has_signature(store.dir(), &new.from.address, plain);
        let sizes = files.iter().map(|f| f.bytes.len() as u64);
        fits(store, &name, service, weight(&new.fields.text, sizes))?;
        let created = {
            let mut pace = pace.lock().unwrap_or_else(|e| e.into_inner());
            store.create_draft(&who, &new, &Now(&settings), &mut pace, Instant::now())
        }
        .map_err(|e| problem(&name, e))?;
        for file in &files {
            store
                .attach(
                    &who.actor,
                    created.draft,
                    &file.name,
                    &file.mime_type,
                    &file.bytes,
                )
                .map_err(|e| problem(&name, e))?;
        }
        let record = created
            .record
            .ok_or_else(|| store_problem(&name, "an agent's draft without its record"))?;
        tracing::info!(
            draft = created.draft.0,
            record = record.0,
            attachments = files.len(),
            "an agent's draft created"
        );
        answered(store, &name, created.draft, record)
    })
    .await?;
    account.writer.outbox().ring();
    answer(made)
}

/// `update_draft`'s arguments: what is given replaces what was.
pub(crate) struct Updating {
    pub draft: DraftId,
    pub to: Option<Vec<String>>,
    pub cc: Option<Vec<String>>,
    pub subject: Option<String>,
    pub text: Option<String>,
    pub attachments: Option<Vec<AgentAttachment>>,
}

/// `update_draft`: the agent's own draft changed, while the user has not
/// taken it over; one record.
pub(crate) async fn update_draft(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    asked: Updating,
) -> Result<Value, Problem> {
    let agent = the_agent(peer)?;
    let (_, allowed) = daemon.writer(id)?;
    may_draft(&allowed)?;
    if let Some(text) = &asked.text {
        checked_text(text)?;
    }
    let to = asked.to.as_deref().map(|l| people(l, "to")).transpose()?;
    let cc = asked.cc.as_deref().map(|l| people(l, "cc")).transpose()?;
    if to.as_ref().is_some_and(Vec::is_empty) {
        return Err(bad("to needs 1 to 100 addresses."));
    }
    let files = match &asked.attachments {
        Some(named) => Some(gather(daemon, peer, &agent, id, named).await?),
        None => None,
    };
    let account = account(daemon, id)?;
    let settings = daemon.settings(id, allowed);
    let pace = daemon.pace();
    let who = who(peer);
    let name = account.name.clone();
    let service = service(account.provider);
    let signature = account.signature.clone();
    let draft = asked.draft;
    let changed = on_store(&account, move |store| {
        let before = kept(store, &name, draft)?;
        if asked.subject.is_some() && before.mode != DraftMode::New {
            return Err(bad(
                "A reply keeps its conversation's subject: leave subject out.",
            ));
        }
        let mut fields = before.fields.clone();
        if let Some(to) = to {
            fields.to = to;
        }
        if let Some(cc) = cc {
            fields.cc = cc;
        }
        if let Some(subject) = asked.subject {
            fields.subject = subject;
        }
        if let Some(text) = &asked.text {
            // The signature is a block under the text: once.
            fields.text =
                owl_compose::unsigned(text, signature.of(&before.from.address)).to_owned();
        }
        let sizes: Vec<u64> = match &files {
            Some(files) => files.iter().map(|f| f.bytes.len() as u64).collect(),
            None => before.attachments.iter().map(|a| a.size).collect(),
        };
        fits(
            store,
            &name,
            service,
            weight(&fields.text, sizes.into_iter()),
        )?;
        let recorded = {
            let mut pace = pace.lock().unwrap_or_else(|e| e.into_inner());
            store.update_draft(
                &who,
                draft,
                &fields,
                &Now(&settings),
                &mut pace,
                Instant::now(),
            )
        }
        .map_err(|e| problem(&name, e))?;
        if let Some(files) = &files {
            for old in &before.attachments {
                store
                    .detach(&who.actor, draft, old.id)
                    .map_err(|e| problem(&name, e))?;
            }
            for file in files {
                store
                    .attach(&who.actor, draft, &file.name, &file.mime_type, &file.bytes)
                    .map_err(|e| problem(&name, e))?;
            }
        }
        tracing::info!(
            draft = draft.0,
            record = recorded.record.0,
            "an agent's draft updated"
        );
        answered(store, &name, draft, recorded.record)
    })
    .await?;
    account.writer.outbox().ring();
    answer(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_s_addresses_are_read_whole_or_refused() {
        let p = person("Hélène Vauquois <helene@example.com>").unwrap();
        assert_eq!(p.name.as_deref(), Some("Hélène Vauquois"));
        assert_eq!(p.address, "helene@example.com");
        assert_eq!(
            person(" ines@example.com ").unwrap().address,
            "ines@example.com"
        );
        for bad in ["ines", "a@b@c", "a b@example.com", "@example.com", "x@"] {
            assert!(person(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_file_s_name_is_never_a_path() {
        assert_eq!(file_name(" devis-v3.pdf ").unwrap(), "devis-v3.pdf");
        for bad in ["", "..", "/etc/passwd", "a/b.pdf", "..\\x", "a\nb"] {
            assert!(file_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_draft_s_weight_counts_its_files_in_base64() {
        let mb = 1024 * 1024;
        assert!(weight("", [9 * mb].into_iter()) > 12 * mb);
        assert!(weight("", [9 * mb].into_iter()) < 13 * mb);
        assert!(is_mime_type("application/pdf"));
        assert!(!is_mime_type("application/pdf; x"));
        assert!(!is_mime_type("text"));
    }
}
