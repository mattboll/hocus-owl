//! The composer's messages, by what they change in the draft: its text
//! and subject, its recipients, its De, its files, and its saves and the
//! server's side of it (writing.md, sections 2 and 4). `Composer::update`
//! picks the one; a message for another draft changes nothing.

use std::sync::Arc;

use iced::Task;
use owl_types::AccountId;

use super::{
    Asked, Composer, Ctx, Draft, Line, Msg, Spot, clipboard_html, elsewhere, rich, text_id,
};

impl Composer {
    pub(super) fn update(&mut self, msg: Msg, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(draft) = &mut self.draft else {
            return Task::none();
        };
        let account = self.account.clone();
        match msg {
            Msg::Read { .. }
            | Msg::Edit(_)
            | Msg::Format(_)
            | Msg::Palette
            | Msg::Plain(_)
            | Msg::LinkTyped(_)
            | Msg::LinkKeep
            | Msg::LinkCancel
            | Msg::Paste
            | Msg::Pasted(_)
            | Msg::Unlink
            | Msg::Undo
            | Msg::Redo
            | Msg::Subject(_)
            | Msg::Signed
            | Msg::Quote => {
                // What changes the text: the spell-check waits for the
                // idle time after it.
                let text = match &msg {
                    Msg::Edit(action) => action.is_edit(),
                    Msg::Format(_)
                    | Msg::Plain(_)
                    | Msg::LinkKeep
                    | Msg::Pasted(_)
                    | Msg::Unlink
                    | Msg::Undo
                    | Msg::Redo => true,
                    _ => false,
                };
                let task = draft.on_body(msg);
                if text {
                    Task::batch([task, draft.spell_edited()])
                } else {
                    task
                }
            }
            Msg::SpellReady
            | Msg::SpellAgain
            | Msg::SpellDue { .. }
            | Msg::Spelt { .. }
            | Msg::SpellSwitch
            | Msg::SpellAt(_)
            | Msg::SpellKey
            | Msg::Suggested { .. }
            | Msg::SpellStep { .. }
            | Msg::SpellPick(_)
            | Msg::SpellClose => draft.on_spell(msg, cx.client.clone()),
            Msg::Typed(..)
            | Msg::Enter(_)
            | Msg::People { .. }
            | Msg::Suggestion(..)
            | Msg::Unsuggest
            | Msg::Remove(..)
            | Msg::CcBcc => draft.on_recipients(msg),
            Msg::FromMenu
            | Msg::FromAddress(_)
            | Msg::FromChanged { .. }
            | Msg::Found { .. }
            | Msg::Propose => draft.on_from(msg, &account, cx),
            Msg::Attach
            | Msg::Chosen(_)
            | Msg::Attached { .. }
            | Msg::Detach(_)
            | Msg::Detached { .. } => draft.on_files(msg, &account, cx),
            Msg::SaveDue(_)
            | Msg::Saved { .. }
            | Msg::Retry
            | Msg::Relinked
            | Msg::TakenBack { .. }
            | Msg::Changed(_)
            | Msg::Server { .. }
            | Msg::Choose(_)
            | Msg::Answered { .. } => draft.on_saves(msg, &account, cx),
            Msg::Pointer => {
                draft.focused = None;
                Task::none()
            }
            // The user's gesture: Envoyer, Ctrl+Enter.
            Msg::Send => draft.send(&account, cx),
            _ => Task::none(),
        }
    }
}

impl Draft {
    /// The text and the subject: typing, formatting, the link's field,
    /// pasting, undoing, the signature, the quote; the store's quote.
    pub(super) fn on_body(&mut self, msg: Msg) -> Task<Msg> {
        let draft = self;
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
            _ => Task::none(),
        }
    }

    /// À, Cc, Cci: typing, chips, the suggestions.
    pub(super) fn on_recipients(&mut self, msg: Msg) -> Task<Msg> {
        let draft = self;
        match msg {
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
            Msg::CcBcc => {
                draft.cc_bcc = true;
                iced::widget::operation::focus(Line::Cc.id())
            }
            _ => Task::none(),
        }
    }

    /// De: its menu, an address chosen, the one Gmail sent from.
    pub(super) fn on_from(&mut self, msg: Msg, account: &AccountId, cx: &Ctx<'_>) -> Task<Msg> {
        let draft = self;
        match msg {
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
                draft.send_from(account, address, cx)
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
            Msg::Found { draft: id, found } if id == draft.id.0 => draft.found(account, &found, cx),
            Msg::Propose => draft.propose(account, cx),
            _ => Task::none(),
        }
    }

    /// The files: the chooser, attached and taken off, one by one under
    /// the draft's lock.
    pub(super) fn on_files(&mut self, msg: Msg, account: &AccountId, cx: &Ctx<'_>) -> Task<Msg> {
        let draft = self;
        match msg {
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
                let (account, id, lock) = (account.clone(), draft.id, draft.lock.clone());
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
            _ => Task::none(),
        }
    }

    /// The saves, the draft taken back when the link returns, and the
    /// server's side: changed elsewhere, the conflict, its answers.
    pub(super) fn on_saves(&mut self, msg: Msg, account: &AccountId, cx: &Ctx<'_>) -> Task<Msg> {
        let draft = self;
        match msg {
            Msg::SaveDue(id) if id == draft.id.0 => {
                draft.pace.waiting = false;
                draft.save(account, cx)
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
                draft.save(account, cx)
            }
            Msg::Relinked => draft.take_back(account, cx),
            Msg::TakenBack { draft: id, answer } if id == draft.id.0 => match answer {
                // What was typed while the link was down, or refused as it
                // went: saved now, not at the next change.
                Ok(()) => draft.save(account, cx),
                Err(problem) => {
                    tracing::warn!(code = %problem.code, "a draft was not taken back");
                    Task::none()
                }
            },
            Msg::Changed(event) if event.draft == draft.id.0 && event.account == *account => {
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
            Msg::Choose(choice) => draft.choose(account, choice, cx),
            Msg::Answered {
                draft: id,
                choice,
                answer,
            } if id == draft.id.0 => draft.answered(choice, answer, cx),
            _ => Task::none(),
        }
    }
}
