//! The gesture requests (triage.md, section 12): a gesture on
//! conversations, an opening, Annuler in words, "Réessayer" and "Laisser"
//! on a refused record. The journal's logic is the store's; this names
//! what only the background process knows (the labels of Plus tard and of
//! the mark, chosen in the account's language at first use and kept in
//! the configuration) and words the answers.

use std::sync::Arc;

use owl_config::Provider;
use owl_link::{DoneAnswer, GestureAnswer, Peer, Problem, RecordState, UndoAnswer};
use owl_store::{Audience, RecordId, Recorded, Refusal, Who};
use owl_types::{
    AccountId, Actor, AgentsRead, ConversationId, Gesture, GestureKind, IMPORTANT_KEYWORD,
    IMPORTANT_LABELS, LATER_LABELS,
};
use owl_words::Lang;
use serde_json::Value;

use crate::daemon::{Daemon, answer, gesture_problem, only_the_user, read, stopping, who};
use crate::writer::{Stopped, Writer};

/// `gesture`: recorded, then shown; its labels named here.
pub(crate) async fn gesture(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    mut gesture: Gesture,
) -> Result<Value, Problem> {
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    let who = who(peer);
    // A gesture the account's settings refuse an agent (agents off, the
    // "do" right short, the account closed to them) names nothing: its
    // request writes nothing to the configuration. The store refuses it,
    // in words.
    let may = match who.actor {
        Actor::User => true,
        Actor::Agent(_) => {
            let closed = matches!(
                allowed.agents_read,
                Audience::Agent {
                    read: AgentsRead::Nothing,
                    ..
                }
            );
            allowed.agents_on
                && !closed
                && gesture.kind.needs().is_some_and(|n| allowed.agents_do >= n)
        }
    };
    if may {
        // Labels are Gmail's: a plain server's keywords are not offered
        // (triage.md, section 10).
        if matches!(
            gesture.kind,
            GestureKind::AddLabel | GestureKind::RemoveLabel
        ) && !on_gmail(daemon, id)
        {
            let refused = Refusal::LabelsOffGmail { account: name };
            return Err(gesture_problem(&allowed.name, refused.into()));
        }
        name_labels(daemon, id, &writer, &mut gesture).await?;
    }
    let settings = daemon.settings(id, allowed);
    match writer.gesture(who, gesture, settings).await {
        Err(Stopped) => Err(stopping(&name)),
        Ok(Ok(recorded)) => answer(recorded_answer(&recorded)),
        Ok(Err(e)) => Err(gesture_problem(&name, e)),
    }
}

/// The user's gesture made outside the window, as if made in it (a
/// notification's button, daily-use.md section 1.4): its labels named,
/// recorded by the writer, sent by the sender.
pub(crate) async fn users(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    mut gesture: Gesture,
) -> Result<Recorded, Problem> {
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    name_labels(daemon, id, &writer, &mut gesture).await?;
    let settings = daemon.settings(id, allowed);
    match writer.gesture(Who::user(), gesture, settings).await {
        Err(Stopped) => Err(stopping(&name)),
        Ok(Ok(recorded)) => Ok(recorded),
        Ok(Err(e)) => Err(gesture_problem(&name, e)),
    }
}

/// A notification's Annuler: the record it names undone, the user's.
pub(crate) async fn undo_record(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    record: RecordId,
) -> Result<(), Problem> {
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    let settings = daemon.settings(id, allowed);
    match writer.undo_record(Who::user(), record, settings).await {
        Err(Stopped) => Err(stopping(&name)),
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(gesture_problem(&name, e)),
    }
}

/// `opened`: the window opened a conversation.
pub(crate) async fn opened(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    conversation: ConversationId,
    spam: bool,
) -> Result<Value, Problem> {
    only_the_user(
        peer,
        "Agents do not open conversations: reading one through MCP leaves it unread.",
    )?;
    let (writer, allowed) = daemon.writer(id)?;
    match writer.opened(conversation, spam).await {
        Err(Stopped) => Err(stopping(&allowed.name)),
        Ok(Ok(recorded)) => answer(recorded_answer(&recorded)),
        Ok(Err(e)) => Err(gesture_problem(&allowed.name, e)),
    }
}

/// `undo`: the account's last gesture, whoever made it, said in words.
pub(crate) async fn undo(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
) -> Result<Value, Problem> {
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    // A send still held is the most recent thing to undo (writing.md,
    // section 10); an agent's Annuler never touches one.
    if who(peer).actor == Actor::User
        && let Some(cancelled) = crate::drafts::undo_held(&writer, &name).await?
    {
        return answer(cancelled);
    }
    let settings = daemon.settings(id, allowed);
    match writer.undo(who(peer), settings).await {
        Err(Stopped) => Err(stopping(&name)),
        Ok(Ok(undone)) => answer(UndoAnswer {
            undone: undone.record.0,
            entry: None,
            words: undone.to_string(),
            kind: Some(undone.kind),
            by: Some(undone.by),
            conversations: undone.conversations as u64,
        }),
        Ok(Err(e)) => Err(gesture_problem(&name, e)),
    }
}

/// `retry`: "Réessayer" on a refused record.
pub(crate) async fn retry(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    record: i64,
) -> Result<Value, Problem> {
    only_the_user(
        peer,
        "Agents do not send a refused gesture again: the user does, in Hocus Owl's window.",
    )?;
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    let settings = daemon.settings(id, allowed);
    match writer.retry(RecordId(record), settings).await {
        Err(Stopped) => Err(stopping(&name)),
        Ok(Ok(())) => answer(DoneAnswer {
            words: format!("The gesture waits to be sent again to {name}."),
        }),
        Ok(Err(e)) => Err(gesture_problem(&name, e)),
    }
}

/// `drop` on the link: "Laisser" on a refused record.
pub(crate) async fn drop_refused(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    record: i64,
) -> Result<Value, Problem> {
    only_the_user(
        peer,
        "Agents do not leave a refused gesture: the user does, in Hocus Owl's window.",
    )?;
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    let settings = daemon.settings(id, allowed);
    match writer.drop_refused(RecordId(record), settings).await {
        Err(Stopped) => Err(stopping(&name)),
        Ok(Ok(())) => answer(DoneAnswer {
            words: format!("Left as {name} refused it: its mail shows as the server has it."),
        }),
        Ok(Err(e)) => Err(gesture_problem(&name, e)),
    }
}

fn recorded_answer(recorded: &Recorded) -> GestureAnswer {
    GestureAnswer {
        journal: recorded.id.0,
        // One that changes nothing is done at once.
        state: Some(if recorded.messages == 0 {
            RecordState::Done
        } else {
            RecordState::Waiting
        }),
        conversations: recorded.conversations as u64,
        messages: recorded.messages as u64,
    }
}

/// The labels only this process names: Plus tard's day (the root, then
/// the day `until` falls on here) and the mark's (a label on Gmail, the
/// keyword elsewhere). Whatever the client sent for them is replaced.
async fn name_labels(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    writer: &Writer,
    gesture: &mut Gesture,
) -> Result<(), Problem> {
    match gesture.kind {
        GestureKind::Later => {
            gesture.label = match gesture.until {
                // The store says what `later` lacks.
                None => None,
                Some(until) => {
                    let day = owl_sync::local_day(until).ok_or_else(|| {
                        Problem::new(
                            owl_link::code::BAD_REQUEST,
                            "until is not a time Hocus Owl can bring mail back at.",
                        )
                    })?;
                    let root = own_name(daemon, id, writer, Own::Later).await?;
                    Some(format!("{root}/{day}"))
                }
            };
        }
        GestureKind::MarkImportant | GestureKind::UnmarkImportant => {
            gesture.label = Some(if on_gmail(daemon, id) {
                own_name(daemon, id, writer, Own::Mark).await?
            } else {
                IMPORTANT_KEYWORD.to_owned()
            });
        }
        _ => {}
    }
    Ok(())
}

/// Whether the account is on Gmail, as its configuration says.
fn on_gmail(daemon: &Daemon, id: &AccountId) -> bool {
    read(&daemon.config)
        .accounts
        .iter()
        .any(|a| &a.id == id && a.provider == Provider::Gmail)
}

/// A name hocus-owl gives on the server.
#[derive(Debug, Clone, Copy)]
enum Own {
    /// Plus tard's labels' root.
    Later,
    /// The agents' mark.
    Mark,
}

impl Own {
    fn of(self, account: &owl_config::Account) -> &str {
        match self {
            Own::Later => &account.later_label,
            Own::Mark => &account.important_label,
        }
    }

    fn slot(self, account: &mut owl_config::Account) -> &mut String {
        match self {
            Own::Later => &mut account.later_label,
            Own::Mark => &mut account.important_label,
        }
    }

    /// In the account's language: [`LATER_LABELS`] and
    /// [`IMPORTANT_LABELS`] say French, then English.
    fn named(self, lang: Lang) -> &'static str {
        let names = match self {
            Own::Later => LATER_LABELS,
            Own::Mark => IMPORTANT_LABELS,
        };
        match lang {
            Lang::French => names[0],
            Lang::English => names[1],
        }
    }
}

/// The account's name for `own`, from its configuration; at first use
/// chosen in the account's language and written there, so the phone and
/// a reinstall find it again under the same name.
async fn own_name(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    writer: &Writer,
    own: Own,
) -> Result<String, Problem> {
    let kept = read(&daemon.config)
        .accounts
        .iter()
        .find(|a| &a.id == id)
        .map(|a| own.of(a).trim().to_owned())
        .filter(|name| !name.is_empty());
    if let Some(name) = kept {
        return Ok(name);
    }
    let lang = account_lang(writer).await;
    let chosen = own.named(lang);
    let account = daemon
        .configure_account(id, |entry| {
            let slot = own.slot(entry);
            // Another gesture may have named it meanwhile: that name stays.
            if slot.trim().is_empty() {
                *slot = chosen.to_owned();
            }
            Ok(())
        })
        .await?;
    tracing::info!(account = %id, own = ?own, lang = lang.code(), "a label named at first use");
    Ok(own.of(&account).trim().to_owned())
}

/// The account's language: its special mailboxes' names say it on Gmail
/// (`[Gmail]/Tous les messages`), and on many servers; else the user's.
pub(crate) async fn account_lang(writer: &Writer) -> Lang {
    let names = match writer.special_mailboxes().await {
        Ok(Ok(names)) => names,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "the mailboxes' names do not read: the user's language");
            Vec::new()
        }
        Err(Stopped) => Vec::new(),
    };
    lang_of(&names).unwrap_or_else(Lang::from_env)
}

/// The language special mailboxes' names are in, when one of them says.
fn lang_of(names: &[String]) -> Option<Lang> {
    const FRENCH: [&str; 9] = [
        "Tous les messages",
        "Messages envoyés",
        "Brouillons",
        "Corbeille",
        "Suivis",
        "Envoyés",
        "Éléments envoyés",
        "Éléments supprimés",
        "Courrier indésirable",
    ];
    const ENGLISH: [&str; 9] = [
        "All Mail",
        "Sent Mail",
        "Sent",
        "Drafts",
        "Trash",
        "Bin",
        "Starred",
        "Sent Items",
        "Deleted Items",
    ];
    let leaf = |name: &str| name.rsplit(['/', '.']).next().unwrap_or(name).to_owned();
    let leaves: Vec<String> = names.iter().map(|n| leaf(n)).collect();
    if leaves.iter().any(|l| FRENCH.contains(&l.as_str())) {
        Some(Lang::French)
    } else if leaves.iter().any(|l| ENGLISH.contains(&l.as_str())) {
        Some(Lang::English)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_s_language_is_its_mailboxes() {
        let names = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            lang_of(&names(&["[Gmail]/Tous les messages", "[Gmail]/Corbeille"])),
            Some(Lang::French)
        );
        assert_eq!(
            lang_of(&names(&["[Gmail]/All Mail", "[Gmail]/Trash"])),
            Some(Lang::English)
        );
        assert_eq!(lang_of(&names(&["INBOX.Envoyés"])), Some(Lang::French));
        assert_eq!(lang_of(&names(&["Archiv", "Papierkorb"])), None);
        assert_eq!(Own::Later.named(Lang::French), "Plus tard");
        assert_eq!(Own::Mark.named(Lang::English), "Marked important");
    }
}
