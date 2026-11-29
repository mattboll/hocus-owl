//! The draft and the server's Drafts in the composer (writing.md section
//! 4): why it waits here, a version taken as changed elsewhere, the
//! question when it was deleted or sent elsewhere, and the conflict sheet
//! when it changed here and elsewhere. What the store says is read from
//! it; the answers go to the background process (`draft_choose`).

use iced::widget::{column, container, row, text};
use iced::{Border, Element, Length, Task};
use owl_link::{DraftChoice, DraftSavedAnswer, Person, Problem};
use owl_store::{DraftFields, DraftServer};
use owl_types::{AccountId, DraftId, DraftState};
use owl_words::{composer as words, number, when};

use super::view::Cx;
use super::{Composing, Ctx, Draft, Msg};
use crate::fonts;
use crate::stores::Store;
use crate::theme::Look;
use crate::ui::composer::{self as kit, Kept};
use crate::ui::{self, Icon};

/// The draft's server side, and who prepared it, as the store says.
pub(super) fn read_server(store: Option<&Store>, draft: DraftId) -> Task<Msg> {
    let Some(store) = store.cloned() else {
        return Task::none();
    };
    Task::perform(
        async move {
            store
                .read(move |reader| {
                    let server = reader.draft_server(draft)?;
                    let by = reader.draft(draft)?.and_then(|d| By::of(&d));
                    Ok::<_, owl_store::StoreError>(server.map(|s| (s, by)))
                })
                .await
        },
        move |read| match read {
            Ok(Ok(Some((server, by)))) => Msg::Server {
                draft: draft.0,
                server: Box::new(server),
                by,
            },
            Ok(Ok(None)) => Msg::Done,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "a draft's server side did not read");
                Msg::Done
            }
            Err(e) => {
                tracing::warn!(error = %e, "a draft's server side did not read");
                Msg::Done
            }
        },
    )
}

fn people(list: &[owl_store::Person]) -> Vec<Person> {
    list.iter()
        .map(|p| Person {
            name: p.name.clone(),
            address: p.address.clone(),
        })
        .collect()
}

impl Draft {
    /// The store read: a version taken from elsewhere becomes what the
    /// composer shows, unless typing waits to be saved (that typing is
    /// then the draft's, changed here since).
    pub(super) fn server_read(&mut self, server: DraftServer) {
        if let Some(other) = server.elsewhere.as_ref().filter(|o| o.taken)
            && self.taken_shown != Some(other.number)
            && !self.pace.dirty
        {
            self.take(&other.fields);
            self.taken_shown = Some(other.number);
        }
        self.server = server;
    }

    /// The fields of a version written elsewhere, made the composer's.
    fn take(&mut self, fields: &DraftFields) {
        self.recipients = [people(&fields.to), people(&fields.cc), people(&fields.bcc)];
        self.subject = fields.subject.clone();
        self.content = iced::widget::text_editor::Content::with_text(&fields.text);
        self.history = Default::default();
        self.rich = super::rich::Rich::of(&fields.text, fields.formats.as_deref());
    }

    /// An answer to the conflict sheet, or to "supprimé ou envoyé
    /// ailleurs": the user's gesture, sent as is.
    pub(super) fn choose(
        &mut self,
        account: &AccountId,
        choice: DraftChoice,
        cx: &Ctx<'_>,
    ) -> Task<Msg> {
        let Some(client) = cx.client.clone() else {
            return Task::none();
        };
        if self.answering {
            return Task::none();
        }
        self.answering = true;
        let (account, id, lock) = (account.clone(), self.id, self.lock.clone());
        Task::perform(
            async move {
                let _held = lock.lock().await;
                client
                    .draft_choose(account, id, choice)
                    .await
                    .map_err(crate::words::problem)
            },
            move |answer| Msg::Answered {
                draft: id.0,
                choice,
                answer,
            },
        )
    }

    /// The answer committed: "Garder l'autre version" shows it.
    pub(super) fn answered(
        &mut self,
        choice: DraftChoice,
        answer: Result<DraftSavedAnswer, Problem>,
        cx: &Ctx<'_>,
    ) -> Task<Msg> {
        self.answering = false;
        match answer {
            Ok(saved) => {
                if choice == DraftChoice::KeepTheirs
                    && let Some(other) = self.server.elsewhere.take()
                {
                    self.take(&other.fields);
                    self.taken_shown = Some(other.number);
                }
                self.state = saved.state;
                self.saved_at = saved.saved_at;
                read_server(cx.store, self.id)
            }
            Err(problem) => {
                tracing::warn!(code = %problem.code, "a draft's answer was refused");
                self.refused = Some(crate::words::refusal(cx.lang, &problem).to_owned());
                Task::none()
            }
        }
    }

    /// The foot's start while the draft waits here, or was taken from
    /// elsewhere: "Gardé ici : Gmail est plein", "Repris tel que modifié
    /// ailleurs, 8:49".
    pub(super) fn kept_here(&self, cx: Cx<'_>) -> Option<(Kept, String)> {
        let lang = cx.lang;
        let server = if cx.gmail() {
            words::SERVER_GMAIL.get(lang)
        } else {
            words::SERVER_OTHER.get(lang)
        };
        if let Some(why) = self.server.kept_here {
            let said = match why {
                owl_store::KeptHere::Quota => words::kept_quota(lang, server),
                owl_store::KeptHere::Day => words::kept_day(lang, server),
            };
            return Some((Kept::Here, said));
        }
        let other = self.server.elsewhere.as_ref().filter(|o| o.taken)?;
        let time = when::time(lang, cx.clock.local(other.saved_at));
        Some((Kept::Saved, words::taken(lang, time)))
    }

    /// "Ce brouillon a été supprimé ou envoyé ailleurs", with its two
    /// answers.
    pub(super) fn gone_question<'a>(&self, look: Look, lang: owl_words::Lang) -> Element<'a, Msg> {
        let answer = |label: &'static str, choice: DraftChoice| -> Element<'a, Msg> {
            let mut b = ui::button(look, label).small();
            if !self.answering {
                b = b.on_press(Msg::Choose(choice));
            }
            b.into()
        };
        kit::question(
            look,
            Icon::Warn,
            words::GONE.get(lang),
            vec![
                answer(words::LEAVE_GONE.get(lang), DraftChoice::LeaveGone),
                answer(words::KEEP_GONE.get(lang), DraftChoice::KeepGone),
            ],
        )
    }
}

impl Composing {
    /// The conflict sheet (the mockup's): the two texts side by side, the
    /// lines only one has marked; nothing goes before a choice.
    pub fn conflict_sheet<'a, M: Clone + 'a>(
        &'a self,
        look: Look,
        lang: owl_words::Lang,
        clock: crate::clock::Clock,
        wrap: fn(Msg) -> M,
    ) -> Option<ui::sheet::Sheet<'a, M>> {
        let draft = self.draft().filter(|d| d.state == DraftState::Conflict)?;
        let other = draft.server.elsewhere.as_ref().filter(|o| !o.taken)?;
        let ours = draft.text();
        let mine_at = clock
            .parse(&draft.saved_at)
            .map(|at| when::time(lang, at))
            .unwrap_or_default();
        let mine_words = ours.split_whitespace().count() as u64;
        let theirs_at = when::time(lang, clock.local(other.saved_at));
        let side =
            |title: &'static str,
             at: String,
             count: u64,
             text: &str,
             against: &str|
             -> Element<'a, M> { version(look, lang, title, at, count, text, against) };
        let columns = row![
            side(
                words::ON_THIS_COMPUTER.get(lang),
                mine_at,
                mine_words,
                &ours,
                &other.fields.text
            ),
            side(
                words::ELSEWHERE.get(lang),
                theirs_at,
                u64::from(other.words),
                &other.fields.text,
                &ours
            ),
        ]
        .spacing(12);
        let answer = |label: &'static str, choice: DraftChoice, primary: bool| {
            let mut b = ui::button(look, label);
            if primary {
                b = b.primary();
            }
            if !draft.answering {
                b = b.on_press(wrap(Msg::Choose(choice)));
            }
            b
        };
        Some(
            ui::sheet(look, words::CONFLICT_TITLE.get(lang))
                .wide()
                .push(ui::paragraph(look, words::CONFLICT_SAID.get(lang)))
                .push(columns)
                .action(answer(
                    words::KEEP_BOTH.get(lang),
                    DraftChoice::KeepBoth,
                    false,
                ))
                .action(answer(
                    words::KEEP_THEIRS.get(lang),
                    DraftChoice::KeepTheirs,
                    false,
                ))
                .action(answer(
                    words::KEEP_MINE.get(lang),
                    DraftChoice::KeepMine,
                    true,
                )),
        )
    }
}

/// One side of the conflict sheet (`.tri .col`): its name, its time and
/// word count, its text; a line the other side has not, marked.
fn version<'a, M: 'a>(
    look: Look,
    lang: owl_words::Lang,
    title: &'static str,
    at: String,
    count: u64,
    body: &str,
    against: &str,
) -> Element<'a, M> {
    let t = look.t;
    let said = words::version_at(
        lang,
        words::VersionAt {
            n: count,
            time: &at,
            count: &number::grouped(lang, count),
        },
    );
    let head = row![
        text(title)
            .size(13.0)
            .font(fonts::MANROPE_BOLD)
            .color(t.text)
            .width(Length::Fill),
        text(said).size(12.0).font(fonts::MANROPE).color(t.faint),
    ];
    let theirs: std::collections::HashSet<&str> = against.lines().map(str::trim).collect();
    let marked = t.you_bg;
    let lines = body.lines().map(|line| -> Element<'a, M> {
        let shown = text(line.to_owned())
            .size(13.0)
            .line_height(1.45)
            .font(fonts::MANROPE)
            .color(t.text);
        if line.trim().is_empty() || theirs.contains(line.trim()) {
            return shown.into();
        }
        container(shown)
            .padding([0, 2])
            .style(move |_| container::Style {
                background: Some(marked.into()),
                border: Border::default().rounded(3.0),
                ..container::Style::default()
            })
            .into()
    });
    let (soft, rim) = (t.soft, t.rim);
    container(column![head, column(lines).spacing(0)].spacing(8))
        .width(Length::Fill)
        .padding([10, 12])
        .style(move |_| container::Style {
            background: Some(soft.into()),
            border: Border::default().rounded(10.0).color(rim).width(1.0),
            ..container::Style::default()
        })
        .into()
}

/// An agent's draft (writing.md, section 7): who prepared it, when, and
/// whether the user changed it since; nothing else marks what it added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct By {
    /// As the agent named itself when it connected.
    pub agent: String,
    /// Its last change, seconds since the epoch.
    pub at: i64,
    /// The user changed it: his from then on.
    pub edited: bool,
}

impl By {
    fn of(draft: &owl_store::Draft) -> Option<By> {
        let owl_types::Actor::Agent(agent) = &draft.origin else {
            return None;
        };
        Some(By {
            agent: agent.as_str().to_owned(),
            at: draft.saved_at,
            edited: draft.edited_by_user,
        })
    }

    /// Its first line: "Préparé par secretaire (MCP)", "à 8:40"; once the
    /// user changed it, "Préparé par secretaire", "modifié par toi".
    pub fn said(&self, lang: owl_words::Lang, clock: &crate::clock::Clock) -> (String, String) {
        let agent = self.agent.as_str();
        if self.edited {
            return (
                words::prepared_edited(lang, agent),
                words::EDITED_BY_YOU.get(lang).to_owned(),
            );
        }
        let local = clock.local(self.at);
        let when = if local.day >= clock.today() {
            words::prepared_at(lang, when::time(lang, local))
        } else {
            crate::list::saved_when(lang, clock, self.at)
        };
        (words::prepared(lang, agent), when)
    }
}

impl Draft {
    /// Who prepared it, as the store says; the user's change seen here
    /// first stays.
    pub(super) fn by_read(&mut self, by: Option<By>) {
        let edited = self.by.as_ref().is_some_and(|b| b.edited);
        self.by = by.map(|mut b| {
            b.edited |= edited;
            b
        });
    }
}
