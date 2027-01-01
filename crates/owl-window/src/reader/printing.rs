//! What the reader process is asked to print (gmail-misses.md section
//! 4.3): the conversation shown, every mail of it, folded ones too, or
//! one mail; each head in the window's words, each body as the reader
//! draws it, with the remote images the window had for it (those shown).

use owl_reader::{Body as ReaderBody, ErrorCode, Paper, Print, PrintMail, Request};
use owl_store::Person;
use owl_types::LocalId;
use owl_words::{Lang, print as words, when};

use iced::Task;

use super::{Body, Ctx, Images, Mail, Msg, Reader};
use crate::clock::Clock;

/// A person as a print's head writes them: their name, else their
/// address.
fn who(person: &Person) -> String {
    person
        .name
        .clone()
        .unwrap_or_else(|| person.address.clone())
}

fn people(list: &[Person]) -> String {
    list.iter().map(who).collect::<Vec<_>>().join(", ")
}

/// The day with its year, whatever today is, and the time: a page is
/// read later.
fn date(lang: Lang, clock: &Clock, seconds: i64) -> String {
    let moment = clock.local(seconds);
    let other_year = when::Day::from_days(moment.day.to_days() + 400);
    format!(
        "{}, {}",
        when::long_day(lang, moment.day, other_year),
        when::time(lang, moment)
    )
}

/// A print asked while some of its mails (folded ones) were not read
/// from the store yet: sent to the reader process once they are.
#[derive(Debug)]
pub(super) struct Pending {
    job: u64,
    /// The conversation shown when it was asked.
    generation: u64,
    which: Option<LocalId>,
    paper: Paper,
    account: String,
    clock: Clock,
}

impl Reader {
    /// Asks the reader process for `which` mail's print, or the whole
    /// conversation's, on `paper`, once every mail of it is read from the
    /// store (the folded ones are read here); the job's number and the
    /// reading, none when nothing is shown or no reader runs.
    pub fn print(
        &mut self,
        which: Option<LocalId>,
        paper: Paper,
        account: String,
        clock: &Clock,
        cx: &Ctx<'_>,
    ) -> Option<(u64, Task<Msg>)> {
        if !matches!(self.process, super::Process::Ready { .. }) {
            return None;
        }
        let shown = self.shown.as_ref()?;
        let chosen: Vec<&Mail> = shown
            .mails
            .iter()
            .filter(|m| which.is_none_or(|id| m.read.id == id))
            .collect();
        if chosen.is_empty() {
            return None;
        }
        let unread: Vec<LocalId> = chosen
            .iter()
            .filter(|m| matches!(m.body, Body::Waiting))
            .map(|m| m.read.id)
            .collect();
        let job = self.next_doc;
        self.next_doc += 1;
        self.printing = Some(job);
        let pending = Pending {
            job,
            generation: shown.generation,
            which,
            paper,
            account,
            clock: *clock,
        };
        if unread.is_empty() {
            self.send_print(pending);
            return Some((job, Task::none()));
        }
        self.print_pending = Some(pending);
        let reads = unread
            .into_iter()
            .map(|id| self.read_body(id, cx.client.clone()));
        Some((job, Task::batch(reads)))
    }

    /// A body came for the conversation `generation`: the print waiting
    /// for it sent once nothing it holds is still being read, or failed
    /// when another conversation is shown by now.
    pub(super) fn print_body_came(&mut self, generation: u64) -> Task<Msg> {
        let Some(pending) = self.print_pending.take() else {
            return Task::none();
        };
        if pending.generation != generation || !self.generation_is(generation) {
            self.printing = None;
            return Task::done(Msg::Printed {
                job: pending.job,
                pdf: Err(ErrorCode::Render),
            });
        }
        let waiting = self.shown.as_ref().is_some_and(|s| {
            s.mails.iter().any(|m| {
                pending.which.is_none_or(|id| m.read.id == id) && matches!(m.body, Body::Waiting)
            })
        });
        if waiting {
            self.print_pending = Some(pending);
        } else {
            self.send_print(pending);
        }
        Task::none()
    }

    fn send_print(&mut self, pending: Pending) {
        let Pending {
            job,
            which,
            paper,
            account,
            clock,
            ..
        } = pending;
        let lang = self.lang;
        let Some(shown) = self.shown.as_ref() else {
            return;
        };
        let total = shown.mails.len();
        let chosen: Vec<(usize, &Mail)> = shown
            .mails
            .iter()
            .enumerate()
            .filter(|(_, m)| which.is_none_or(|id| m.read.id == id))
            .collect();
        let count = match (which, chosen.first()) {
            (Some(_), Some((at, _))) => words::one_of(
                lang,
                words::OneOf {
                    at: (at + 1).to_string(),
                    count: total.to_string(),
                },
            ),
            _ => words::count(lang, total as u64),
        };
        let subject = chosen
            .first()
            .map(|(_, m)| m.read.subject.clone())
            .unwrap_or_default();
        let mails = chosen
            .iter()
            .map(|(_, mail)| self.print_mail(mail, &clock))
            .collect();
        self.send(Request::Print(Box::new(Print {
            job,
            paper,
            account,
            subject,
            count,
            mails,
        })));
    }

    fn print_mail(&self, mail: &Mail, clock: &Clock) -> PrintMail {
        let lang = self.lang;
        let m = &mail.read;
        let from = m.from.first();
        let mut lines = Vec::new();
        if !m.to.is_empty() {
            lines.push((words::TO.get(lang).to_owned(), people(&m.to)));
        }
        if !m.cc.is_empty() {
            lines.push((words::CC.get(lang).to_owned(), people(&m.cc)));
        }
        let names: Vec<&str> = m
            .attachments
            .iter()
            .filter_map(|a| a.name.as_deref())
            .collect();
        if !names.is_empty() {
            lines.push((words::ATTACHMENTS.get(lang).to_owned(), names.join(", ")));
        }
        let allowed = self.images_allowed(m.id);
        let images = match &mail.images {
            Images::Fetched { images, .. } if allowed => images.clone(),
            _ => Vec::new(),
        };
        // What the reader cannot draw prints as the text the window has.
        let (body, parts) = match &mail.body {
            Body::Read { content, .. } if !content.display.encrypted => {
                let display = &content.display;
                match (&display.html, &display.text) {
                    (Some(html), _) => (ReaderBody::Html(html.clone()), display.parts.clone()),
                    (None, Some(text)) => (ReaderBody::Text(text.clone()), Vec::new()),
                    (None, None) => (ReaderBody::Text(String::new()), Vec::new()),
                }
            }
            _ => (ReaderBody::Text(String::new()), Vec::new()),
        };
        PrintMail {
            from: from.map(who).unwrap_or_else(|| m.sender.clone()),
            address: from.map(|f| f.address.clone()).unwrap_or_default(),
            date: date(lang, clock, m.date),
            lines,
            body,
            parts,
            images,
        }
    }

    /// The reader's answer to the print asked, when it is that one:
    /// its PDF, or why there is none.
    pub(super) fn printed(&mut self, job: u64) -> bool {
        if self.printing == Some(job) {
            self.printing = None;
            self.print_pending = None;
            true
        } else {
            false
        }
    }
}

/// Why a print failed, in the window's words.
pub fn failure(lang: Lang, code: Option<ErrorCode>) -> String {
    let why = match code {
        Some(ErrorCode::TooLarge) => words::TOO_LARGE.get(lang),
        Some(_) => words::ENGINE.get(lang),
        None => words::DESKTOP.get(lang),
    };
    words::failed(lang, why.to_owned())
}
