//! What the reader process is asked to print (gmail-misses.md section
//! 4.3): the conversation shown, every mail of it, folded ones too, or
//! one mail; each head in the window's words, each body as the reader
//! draws it, with the remote images the window had for it (those shown).

use owl_reader::{Body as ReaderBody, ErrorCode, Paper, Print, PrintMail, Request};
use owl_store::Person;
use owl_types::LocalId;
use owl_words::{Lang, print as words, when};

use super::{Body, Images, Mail, Reader};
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

impl Reader {
    /// Asks the reader process for `which` mail's print, or the whole
    /// conversation's, on `paper`; the job's number, none when nothing is
    /// shown or no reader runs.
    pub fn print(
        &mut self,
        which: Option<LocalId>,
        paper: Paper,
        account: String,
        clock: &Clock,
    ) -> Option<u64> {
        if !matches!(self.process, super::Process::Ready { .. }) {
            return None;
        }
        let lang = self.lang;
        let shown = self.shown.as_ref()?;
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
            (Some(_), None) => return None,
            (None, _) => words::count(lang, total as u64),
        };
        let subject = chosen
            .first()
            .map(|(_, m)| m.read.subject.clone())
            .unwrap_or_default();
        let mails = chosen
            .iter()
            .map(|(_, mail)| self.print_mail(mail, clock))
            .collect();
        let job = self.next_doc;
        self.next_doc += 1;
        self.printing = Some(job);
        self.send(Request::Print(Box::new(Print {
            job,
            paper,
            account,
            subject,
            count,
            mails,
        })));
        Some(job)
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
