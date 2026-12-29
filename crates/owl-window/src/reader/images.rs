//! A mail's remote images (window-reading.md, section 6; CONT-07): none
//! before a gesture; "Afficher pour ce mail" until the window closes, or
//! always for a sender the account allows, asked of the background
//! process; fetched by the window's worker, the mail laid out again with
//! them.

use iced::Task;
use owl_link::{AccountRights, Request as LinkRequest, SettingsRequest};
use owl_types::LocalId;

use super::{Body, Ctx, Images, Msg, Reader, allowed_by_sender, always_offered, ask};

impl Reader {
    /// "Afficher pour ce mail": its images, until the window closes.
    pub(super) fn allow_once(&mut self, message: LocalId) -> Task<Msg> {
        if let Some(shown) = &self.shown {
            self.images_once.insert((shown.account.clone(), message));
        }
        self.images_changed(message)
    }

    /// "Toujours pour <adresse>": asked of the background process,
    /// whose accounts' event then shows them.
    pub(super) fn allow_always(&mut self, message: LocalId, cx: &Ctx<'_>) -> Task<Msg> {
        let Some((client, account)) = self.asking(cx) else {
            return Task::none();
        };
        if !self.mail(message).is_some_and(always_offered) {
            return Task::none();
        }
        ask(
            client,
            LinkRequest::Settings(SettingsRequest::AllowImages {
                account,
                message,
                on: true,
            }),
        )
    }

    /// Its images no longer shown: neither once nor for its sender.
    pub(super) fn images_off(&mut self, message: LocalId, cx: &Ctx<'_>) -> Task<Msg> {
        let mut tasks = Vec::new();
        if let Some(shown) = &self.shown {
            let account = shown.account.clone();
            self.images_once.remove(&(account.clone(), message));
            let by_sender = self
                .mail(message)
                .is_some_and(|m| allowed_by_sender(m, cx.account));
            if by_sender && let Some(client) = cx.client.clone() {
                tasks.push(ask(
                    client,
                    LinkRequest::Settings(SettingsRequest::AllowImages {
                        account,
                        message,
                        on: false,
                    }),
                ));
            }
        }
        if let Some(mail) = self.mail_mut(message) {
            mail.images.forget();
        }
        self.reload(message);
        Task::batch(tasks)
    }

    /// The worker's images for `message`: the mail laid out with those
    /// that came, the others counted.
    pub(super) fn fetched(
        &mut self,
        generation: u64,
        message: LocalId,
        images: Vec<(String, Option<Vec<u8>>)>,
    ) -> Task<Msg> {
        if !self.generation_is(generation) {
            return Task::none();
        }
        if let Some(mail) = self.mail_mut(message) {
            let failed_now = images.iter().filter(|(_, b)| b.is_none()).count();
            let asked_now: Vec<String> = images.iter().map(|(url, _)| url.clone()).collect();
            let came = images
                .into_iter()
                .filter_map(|(url, bytes)| Some((url, bytes?)));
            match &mut mail.images {
                // More of them, its history unfolded.
                Images::Fetched {
                    images,
                    failed,
                    asked,
                } => {
                    images.extend(came);
                    *failed += failed_now;
                    for url in asked_now {
                        if !asked.contains(&url) {
                            asked.push(url);
                        }
                    }
                }
                other => {
                    *other = Images::Fetched {
                        images: came.collect(),
                        failed: failed_now,
                        asked: asked_now,
                    }
                }
            }
        }
        self.reload(message);
        Task::none()
    }

    /// Whether `message`'s remote images show: once, until the window
    /// closes, or for its sender.
    pub(super) fn images_allowed(&self, message: LocalId) -> bool {
        let Some(shown) = &self.shown else {
            return false;
        };
        self.images_once.contains(&(shown.account.clone(), message))
            || self.mail(message).is_some_and(|m| m.by_sender)
    }

    /// The images of `message` allowed or no longer: fetched when they
    /// are and are not here yet, else the mail drawn without them.
    pub(super) fn images_changed(&mut self, message: LocalId) -> Task<Msg> {
        let fetched = self
            .mail(message)
            .is_some_and(|m| matches!(m.images, Images::Fetched { .. }));
        if !self.images_allowed(message) || fetched {
            self.reload(message);
            return Task::none();
        }
        self.fetch_images(message)
    }

    /// The remote images the reader left out of `message`, fetched by the
    /// window's worker: only once they are allowed.
    pub(super) fn fetch_images(&mut self, message: LocalId) -> Task<Msg> {
        if !self.images_allowed(message) {
            return Task::none();
        }
        let generation = self.generation;
        let web = self.setup.desktop.web.clone();
        let Some(mail) = self.mail_mut(message) else {
            return Task::none();
        };
        let remote: Vec<String> = match &mail.body {
            Body::Read { doc: Some(doc), .. } => doc
                .laid
                .as_ref()
                .map(|l| l.remote.clone())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let urls = match &mut mail.images {
            // Fetched already: those the reader could not draw counted;
            // those it lists anew (its quoted history unfolded, section
            // 6.3) fetched in turn.
            Images::Fetched {
                images,
                failed,
                asked,
            } => {
                if !mail.plain {
                    *failed += undrawn(images, &remote);
                }
                let more: Vec<String> = web_urls(remote)
                    .into_iter()
                    .filter(|url| !asked.contains(url))
                    .collect();
                asked.extend(more.iter().cloned());
                more
            }
            Images::None => web_urls(remote),
            Images::Fetching => Vec::new(),
        };
        if urls.is_empty() {
            return Task::none();
        }
        if matches!(mail.images, Images::None) {
            mail.images = Images::Fetching;
        }
        Task::perform(async move { web.fetch_all(urls).await }, move |images| {
            Msg::Fetched {
                generation,
                message,
                images,
            }
        })
    }

    /// The account's settings changed: images allowed for a sender now
    /// fetched, those no longer drawn without them.
    pub fn accounts(&mut self, account: Option<&AccountRights>) -> Task<Msg> {
        let Some(shown) = &mut self.shown else {
            return Task::none();
        };
        let mut changed = Vec::new();
        for mail in &mut shown.mails {
            let now = allowed_by_sender(mail, account);
            if now != mail.by_sender {
                mail.by_sender = now;
                changed.push(mail.read.id);
            }
        }
        let tasks: Vec<Task<Msg>> = changed
            .into_iter()
            .map(|message| {
                if self.images_allowed(message) {
                    self.fetch_images(message)
                } else {
                    if let Some(mail) = self.mail_mut(message) {
                        mail.images.forget();
                    }
                    self.reload(message);
                    Task::none()
                }
            })
            .collect();
        Task::batch(tasks)
    }
}

/// The web's addresses among `remote`, each once: a mail repeats its
/// spacer or its logo.
fn web_urls(remote: Vec<String>) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for url in remote {
        let lower = url.to_ascii_lowercase();
        let web = lower.starts_with("http://") || lower.starts_with("https://");
        if web && !urls.contains(&url) {
            urls.push(url);
        }
    }
    urls
}

/// The fetched images a layout made with them still left out (not an
/// image, a type the reader does not decode, too many pixels): taken out
/// of `images`, so that the mail is not sent them again, and counted with
/// those that did not come instead of staying grey without a word.
fn undrawn(images: &mut Vec<(String, Vec<u8>)>, remote: &[String]) -> usize {
    let before = images.len();
    images.retain(|(url, _)| !remote.contains(url));
    before - images.len()
}

impl Images {
    /// No longer shown: those fetched dropped; a fetch under way left to
    /// end, so that a gesture meanwhile does not fetch them twice.
    fn forget(&mut self) {
        if matches!(self, Images::Fetched { .. }) {
            *self = Images::None;
        }
    }
}
