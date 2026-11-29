//! The signatures the reader draws beside the mails (richer-writing.md
//! sections 2.5 and 2.6): the composer's block, De's address's signature
//! as it is kept, and the writing settings' preview. Each is asked again
//! after every message, and drawn again only when it changed.

use std::sync::Arc;

use iced::Task;
use owl_reader::Theme;
use owl_store::KeptSignature;
use owl_types::AccountId;

use super::{Message, Window};
use crate::reader::aside::{Aside, Where};
use crate::signed;
use crate::theme::Scheme;

/// The composer's block: its padding and rim, inside the reader's width.
const BLOCK_INSET: f32 = 30.0;

impl Window {
    pub(super) fn reader_theme(&self) -> Theme {
        match self.scheme {
            Scheme::Light => Theme::Light,
            Scheme::Dark => Theme::Dark,
        }
    }

    /// The signatures drawn as the window now is; a kept one not yet read
    /// is read from the account's folder.
    pub(super) fn draw_signatures(&mut self) -> Task<Message> {
        let theme = self.reader_theme();
        let mut task = Task::none();
        let composer = self.composing.get().map(|c| c.account.clone());
        let wanted = match (composer, self.composing.draft()) {
            (Some(account), Some(draft)) if draft.signed && !draft.signature.trim().is_empty() => {
                let key = (account.clone(), draft.from.address.trim().to_lowercase());
                match self.signatures.get(&key) {
                    Some(kept) => {
                        let (html, parts) = match kept {
                            Some(kept) => signed::drawn(kept),
                            None => (signed::text_html(&draft.signature), Vec::new()),
                        };
                        Some(Aside {
                            stamp: signed::stamp(&html),
                            html,
                            parts,
                            theme,
                            width: (self.reader.body_width() - BLOCK_INSET).max(120.0),
                        })
                    }
                    None => {
                        if self.signatures_asked.insert(key.clone()) {
                            let dir = self.paths.store_dir(&account);
                            let (account, address) = key;
                            task = Task::perform(signed::kept(dir, address.clone()), move |kept| {
                                Message::SignatureRead(account.clone(), address.clone(), kept)
                            });
                        }
                        None
                    }
                }
            }
            _ => None,
        };
        self.reader.draw_aside(Where::Composer, wanted);
        let preview = self.sheets.settings().and_then(|s| s.preview(theme));
        self.reader.draw_aside(Where::Settings, preview);
        task
    }

    /// A kept signature read, or none.
    pub(super) fn signature_read(
        &mut self,
        account: AccountId,
        address: String,
        kept: Option<Arc<KeptSignature>>,
    ) -> Task<Message> {
        self.signatures_asked
            .remove(&(account.clone(), address.clone()));
        self.signatures.insert((account, address), kept);
        Task::none()
    }

    /// A signature kept or set back to text: read again when drawn.
    pub(super) fn signatures_changed(&mut self) {
        self.signatures.clear();
    }
}
