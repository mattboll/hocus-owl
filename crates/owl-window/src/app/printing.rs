//! "Imprimer" as the window runs it (gmail-misses.md section 4.2): the
//! desktop's dialog first (its paper decides the layout), then the reader
//! makes the PDF while a toast says so, then the desktop prints it with
//! the dialog's token and shows its own job. A cancelled dialog leaves
//! nothing; a failure is said in plain words.

use iced::Task;
use owl_reader::ErrorCode;
use owl_types::LocalId;
use owl_words::print as words;

use super::{Message, Window};
use crate::printing::{self, Prepared};
use crate::reader;
use crate::triage::Toast;

#[derive(Debug, Clone)]
pub enum Msg {
    /// Whether the desktop has the Print portal.
    Available(bool),
    /// The dialog's answer for `which` mail, or the conversation: none
    /// when cancelled.
    Prepared {
        which: Option<LocalId>,
        answer: Result<Option<Prepared>, String>,
    },
    /// The desktop took the PDF, or refused it.
    HandedOver(Result<(), String>),
}

/// The print under way: the dialog's token, until the reader's PDF comes.
#[derive(Debug, Default)]
pub struct Printing {
    /// None until the portal said: "Imprimer" shows where there is a
    /// session bus.
    available: Option<bool>,
    job: Option<(u64, u32)>,
    /// The toast that says it is being made: taken down once handed over.
    preparing: Option<String>,
}

impl Window {
    /// Whether "Imprimer" is offered: the desktop has the Print portal.
    pub(super) fn can_print(&self) -> bool {
        self.desktop.portal.is_some() && self.printing.available != Some(false)
    }

    /// The portal asked whether it is there.
    pub(super) fn print_probe(&self) -> Task<Message> {
        let bus = self.desktop.portal.clone();
        Task::perform(printing::available(bus), |on| {
            Message::Print(Msg::Available(on))
        })
    }

    fn print_title(&self) -> String {
        self.reader
            .shown()
            .and_then(|s| s.mails.first())
            .map(|m| m.read.subject.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| owl_types::NAME.to_owned())
    }

    /// "Imprimer" or Ctrl+P (`which` none: the conversation), or a
    /// mail's printer: the desktop's dialog.
    pub(super) fn print(&mut self, which: Option<LocalId>) -> Task<Message> {
        if !self.can_print() || self.reader.shown().is_none() || self.printing.job.is_some() {
            return Task::none();
        }
        let bus = self.desktop.portal.clone();
        let title = self.print_title();
        Task::perform(printing::prepare(bus, title), move |answer| {
            Message::Print(Msg::Prepared { which, answer })
        })
    }

    pub(super) fn on_print(&mut self, msg: Msg) -> Task<Message> {
        let lang = self.lang;
        match msg {
            Msg::Available(on) => {
                self.printing.available = Some(on);
                Task::none()
            }
            Msg::Prepared {
                which,
                answer: Ok(Some(prepared)),
            } => {
                let account = self
                    .reader
                    .shown()
                    .and_then(|s| self.address(&s.account))
                    .unwrap_or_default();
                let clock = self.clock;
                let reader_account = self.reader_account();
                let cx = super::reader_cx(
                    self.lang,
                    &self.link,
                    &self.accounts,
                    reader_account.as_ref(),
                );
                match self
                    .reader
                    .print(which, prepared.paper, account, &clock, &cx)
                {
                    Some((job, reading)) => {
                        self.printing.job = Some((job, prepared.token));
                        let said = words::PREPARING.get(lang).to_owned();
                        self.printing.preparing = Some(said.clone());
                        self.triage.toast = Some(Toast::said(said));
                        reading.map(Message::Reader)
                    }
                    None => {
                        self.print_failed(Some(ErrorCode::Render));
                        Task::none()
                    }
                }
            }
            Msg::Prepared {
                answer: Ok(None), ..
            } => Task::none(),
            Msg::Prepared { answer: Err(e), .. } => {
                tracing::warn!(error = %e, "the print dialog was not shown");
                self.print_failed(None);
                Task::none()
            }
            Msg::HandedOver(done) => {
                if let Err(e) = done {
                    tracing::warn!(error = %e, "the desktop did not take the print");
                    self.print_failed(None);
                } else if self.triage.toast.as_ref().map(|t| &t.words)
                    == self.printing.preparing.as_ref()
                {
                    // The desktop shows its own job.
                    self.triage.toast = None;
                }
                self.printing.preparing = None;
                Task::none()
            }
        }
    }

    /// The reader's PDF, or why there is none.
    pub(super) fn printed(&mut self, job: u64, pdf: Result<Vec<u8>, ErrorCode>) -> Task<Message> {
        let Some((asked, token)) = self.printing.job else {
            return Task::none();
        };
        if asked != job {
            return Task::none();
        }
        self.printing.job = None;
        match pdf {
            Ok(pdf) => {
                let bus = self.desktop.portal.clone();
                let title = self.print_title();
                Task::perform(printing::hand_over(bus, title, pdf, token), |done| {
                    Message::Print(Msg::HandedOver(done))
                })
            }
            Err(code) => {
                tracing::warn!(?code, "the reader did not make the print");
                self.print_failed(Some(code));
                Task::none()
            }
        }
    }

    fn print_failed(&mut self, code: Option<ErrorCode>) {
        self.printing.preparing = None;
        self.triage.toast = Some(Toast::said(reader::print_failure(self.lang, code)));
    }
}
