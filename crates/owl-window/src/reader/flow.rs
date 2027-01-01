//! The reader's flows: a conversation read, its mails laid out and
//! painted, the pointer, the keys, links, attachments, "Pas pour
//! les agents".

use iced::Task;
use iced::widget::scrollable::AbsoluteOffset;
use owl_link::{
    AccountRequest, CallError, FetchNowAnswer, GestureRequest, Request as LinkRequest,
    SettingsRequest,
};
use owl_reader::{Body as ReaderBody, ErrorCode, Event, History, Load, PointerKind, Request};
use owl_types::LocalId;
use owl_words::{Lang, reader as words};

use super::page::Tile;
use super::{
    Apart, Body, CLICK_SLOP, Ctx, Doc, FIRST_PAINT, FetchNow, Images, Key, LinkSheet, Mail, Msg,
    PageEvent, Read, Reader, TILES_BYTES, allowed_by_sender, ask, files, scrollable_id,
};
use crate::theme::Accent;

impl Reader {
    /// The store's answer: the mails as it has them now, those open kept
    /// open, a mail made whole since read again.
    pub(super) fn read_came(&mut self, read: Read, cx: &Ctx<'_>) -> Task<Msg> {
        self.accent = cx
            .account
            .and_then(|a| a.settings.as_ref())
            .map(|s| s.colour.clone());
        let Some(shown) = &mut self.shown else {
            return Task::none();
        };
        let last = read.messages.last().map(|m| m.id);
        // The first read: the mail to read, what follows it and what is
        // unread open; the read ones above it folded.
        let first = shown.read.is_none();
        let from = if first {
            shown.to_read = super::to_read(&read.messages, shown.named.then_some(shown.chosen));
            shown.opening = shown.to_read.is_some();
            read.messages
                .iter()
                .position(|m| Some(m.id) == shown.to_read)
        } else {
            None
        };
        let mut old = std::mem::take(&mut shown.mails);
        let mut to_read = Vec::new();
        for (n, message) in read.messages.iter().enumerate() {
            let trust = read.trust.get(n).cloned().flatten();
            let kept = old
                .iter()
                .position(|m| m.read.id == message.id)
                .map(|at| old.remove(at));
            let mail = match kept {
                Some(mut mail) => {
                    mail.by_sender = false;
                    let whole_now = mail.read.headers_only && !message.headers_only;
                    let damaged_now = message.state != mail.read.state;
                    mail.read = message.clone();
                    mail.trust = trust;
                    if (whole_now || damaged_now) && mail.open {
                        mail.body = Body::Waiting;
                        mail.fetch_now = FetchNow::Idle;
                        to_read.push(message.id);
                    }
                    mail
                }
                None => {
                    let open = Some(message.id) == last
                        || message.id == shown.chosen
                        || from.is_some_and(|from| n >= from)
                        || (first && !message.view.seen);
                    if open {
                        to_read.push(message.id);
                    }
                    Mail {
                        read: message.clone(),
                        trust,
                        open,
                        body: Body::Waiting,
                        plain: false,
                        images: Images::None,
                        remote: 0,
                        by_sender: false,
                        fetch_now: super::FetchNow::Idle,
                        notice: None,
                        history_open: false,
                    }
                }
            };
            shown.mails.push(mail);
        }
        // Mails no longer in it: their layouts dropped.
        for mail in old {
            if let Body::Read { doc: Some(doc), .. } = mail.body {
                self.send(Request::Drop { doc: doc.id });
            }
        }
        if let Some(shown) = &mut self.shown {
            shown.read = Some(read);
            for mail in &mut shown.mails {
                mail.by_sender = allowed_by_sender(mail, cx.account);
            }
        }
        let client = cx.client.clone();
        Task::batch(
            to_read
                .into_iter()
                .map(|message| self.read_body(message, client.clone())),
        )
    }

    /// `message` given to the reader, when it has a body to draw and a
    /// reader is there.
    pub(super) fn load(&mut self, message: LocalId) {
        if !matches!(self.process, super::Process::Ready { .. }) {
            return;
        }
        let images_allowed = self.images_allowed(message);
        let id = self.next_doc;
        let width = self.width;
        let (scale, theme) = (self.scale, self.scheme.reader());
        let text_says = words::text_says(self.lang, "{domain}");
        let find = self
            .hit
            .as_ref()
            .filter(|(hit, _)| *hit == message)
            .map(|(_, find)| find.clone());
        let history = self.history_words();
        // Folded, it is laid out only for the find to look in it.
        let probe = self.find_probes(message);
        let Some(mail) = self.mail_mut(message) else {
            return;
        };
        if !mail.open && !probe {
            return;
        }
        let plain = mail.plain;
        // A forward is the content: kept whole (section 6.2).
        let history = (!forwarded(&mail.read.subject)).then(|| {
            Box::new(History {
                open: mail.history_open,
                find,
                ..history
            })
        });
        let images = match &mail.images {
            Images::Fetched { images, .. } if images_allowed => images.clone(),
            _ => Vec::new(),
        };
        let Body::Read {
            content,
            doc,
            fallback: false,
        } = &mut mail.body
        else {
            return;
        };
        let display = &content.display;
        let body = match (&display.html, &display.text) {
            _ if display.encrypted => return,
            (Some(html), _) => ReaderBody::Html(html.clone()),
            (None, Some(text)) => ReaderBody::Text(text.clone()),
            (None, None) => return,
        };
        let load = Load {
            doc: id,
            body,
            parts: display.parts.clone(),
            images,
            width: width.round().max(1.0) as u32,
            scale,
            theme,
            plain,
            text_says,
            history,
        };
        let old = doc.replace(Doc {
            id,
            width,
            laid: None,
            tiles: Default::default(),
            asked: Default::default(),
        });
        self.next_doc += 1;
        if let Some(old) = old {
            self.forget_tiles(&old);
            self.send(Request::Drop { doc: old.id });
        }
        self.send(Request::Load(load));
        // The hit's words asked once: folded again, it stays folded.
        if self.hit.as_ref().is_some_and(|(hit, _)| *hit == message) {
            self.hit = None;
        }
    }

    /// The search's hit shown, with its words: its quoted history unfolds
    /// when they are in it (smoothness.md, section 6.3). Laid out already
    /// (another of the conversation's hits), it is laid out again.
    pub fn hit(&mut self, hit: Option<(LocalId, owl_reader::Find)>) {
        self.hit = hit;
        let Some((message, _)) = &self.hit else {
            return;
        };
        let message = *message;
        if self
            .mail(message)
            .is_some_and(|m| matches!(&m.body, Body::Read { doc: Some(_), .. }))
        {
            self.reload(message);
        }
    }

    /// A mail's history line pressed, or entered: unfolded, or folded
    /// again, by laying the mail out anew.
    fn toggle_history(&mut self, doc: u64) {
        let Some(message) = self.mail_of_doc(doc) else {
            return;
        };
        self.find_keeps(message);
        if let Some(mail) = self.mail_mut(message) {
            mail.history_open = !mail.history_open;
        }
        if self.focus.is_some_and(|(d, _)| d == doc) {
            self.refocus = Some(message);
        }
        self.focus = None;
        self.hover = None;
        self.reload(message);
    }

    /// The fold line's words in the window's language; open is the
    /// mail's own.
    fn history_words(&self) -> History {
        let accent = match &self.accent {
            Some(colour) => Accent::of_colour(colour, self.scheme),
            None => Accent::none(self.scheme),
        }
        .acc;
        let channel = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        History {
            open: false,
            one: words::HISTORY_ONE.get(self.lang).to_owned(),
            many: words::history_many(self.lang, "{n}"),
            uncounted: words::HISTORY_UNCOUNTED.get(self.lang).to_owned(),
            from_day: words::history_from_day(
                self.lang,
                words::HistoryFromDay {
                    name: "{name}",
                    day: "{day}",
                },
            ),
            from: words::history_from(self.lang, "{name}"),
            accent: [channel(accent.r), channel(accent.g), channel(accent.b)],
            find: None,
        }
    }

    /// `message` laid out again: its width, its view or its images changed.
    pub(super) fn reload(&mut self, message: LocalId) {
        self.load(message);
    }

    pub(super) fn reload_all(&mut self) {
        let laid: Vec<LocalId> = self
            .shown
            .iter()
            .flat_map(|s| s.mails.iter())
            .filter(|m| matches!(m.body, Body::Read { doc: Some(_), .. }))
            .map(|m| m.read.id)
            .collect();
        for message in laid {
            self.load(message);
        }
    }

    fn forget_tiles(&mut self, doc: &Doc) {
        let bytes: usize = doc.tiles.values().map(|t| (t.w * t.h * 4) as usize).sum();
        self.tiles_bytes = self.tiles_bytes.saturating_sub(bytes);
    }

    pub(super) fn event(&mut self, event: Event) -> Task<Msg> {
        match event {
            Event::Ready { .. } => Task::none(),
            Event::LaidOut(laid) => {
                let id = laid.doc;
                let width = self.width;
                let Some(message) = self.mail_of_doc(id) else {
                    return Task::none();
                };
                let mut stale = false;
                let laid_fold = laid.fold.map(|f| f.stop);
                if let Some(mail) = self.mail_mut(message)
                    && let Body::Read { doc: Some(doc), .. } = &mut mail.body
                {
                    stale = (doc.width - width).abs() > 1.0;
                    // Unfolded by a search's hit: it stays so.
                    if laid.fold.is_some_and(|f| f.open) {
                        mail.history_open = true;
                    }
                    mail.remote = mail.remote.max(laid.remote.len());
                    doc.laid = Some(laid);
                    doc.asked.extend(first_tiles());
                }
                if stale {
                    self.reload(message);
                    return Task::none();
                }
                if self.refocus == Some(message)
                    && let Some(fold) = laid_fold
                {
                    self.refocus = None;
                    self.focus = Some((id, fold));
                    self.send(Request::FocusLink {
                        doc: id,
                        index: fold,
                    });
                }
                self.send(Request::Paint {
                    doc: id,
                    y: 0.0,
                    height: FIRST_PAINT,
                });
                self.find_laid_out(id);
                self.fetch_images(message)
            }
            Event::Tile(tile) => {
                let Some(message) = self.mail_of_doc(tile.doc) else {
                    return Task::none();
                };
                let bytes = tile.rgba.len();
                let image = Tile {
                    handle: iced::advanced::image::Handle::from_rgba(tile.w, tile.h, tile.rgba),
                    w: tile.w,
                    h: tile.h,
                };
                let mut added = 0;
                if let Some(mail) = self.mail_mut(message)
                    && let Body::Read { doc: Some(doc), .. } = &mut mail.body
                {
                    let old = doc.tiles.insert(tile.y, image);
                    added = bytes.saturating_sub(old.map_or(0, |t| (t.w * t.h * 4) as usize));
                }
                self.tiles_bytes += added;
                self.evict(tile.doc, tile.y);
                Task::none()
            }
            Event::Hover { doc, link, rect } => {
                self.hover = link.map(|l| (doc, l));
                if let (Some(rect), Some(_)) = (rect, link) {
                    self.reveal = Some((doc, rect));
                    self.reveal_centre = false;
                }
                Task::none()
            }
            // Selected is copied to the primary selection at once, for the
            // middle button's paste; Ctrl+C copies to the clipboard.
            Event::Selection { text, .. } => {
                self.selection = (!text.trim().is_empty()).then_some(text);
                match &self.selection {
                    Some(text) => iced::clipboard::write_primary(text.clone()),
                    None => Task::none(),
                }
            }
            Event::Found {
                doc,
                generation,
                count,
                current,
                folded,
            } => {
                self.found(doc, generation, count, current, folded);
                Task::none()
            }
            Event::Printed { job, pdf } => {
                if self.printed(job) {
                    return Task::done(Msg::Printed { job, pdf: Ok(pdf) });
                }
                Task::none()
            }
            Event::Error {
                doc: Some(job),
                code,
            } if self.printed(job) => Task::done(Msg::Printed {
                job,
                pdf: Err(code),
            }),
            Event::Error { doc, code } => {
                match (doc, code) {
                    (Some(id), ErrorCode::Render | ErrorCode::UnknownDoc) => {
                        if let Some(message) = self.mail_of_doc(id)
                            && let Some(mail) = self.mail_mut(message)
                            && let Body::Read { doc, fallback, .. } = &mut mail.body
                        {
                            tracing::warn!(?code, "the reader could not draw a mail");
                            *doc = None;
                            *fallback = true;
                        }
                    }
                    _ => tracing::warn!(?code, "the reader refused a request"),
                }
                Task::none()
            }
        }
    }

    /// The tiles over 64 MB dropped: another mail's first, then this
    /// one's farthest from `near`.
    fn evict(&mut self, doc: u64, near: u32) {
        if self.tiles_bytes <= TILES_BYTES {
            return;
        }
        let Some(shown) = &mut self.shown else {
            return;
        };
        let mut docs: Vec<&mut Doc> = shown
            .mails
            .iter_mut()
            .filter_map(|m| match &mut m.body {
                Body::Read { doc: Some(d), .. } => Some(d),
                _ => None,
            })
            .collect();
        docs.sort_by_key(|d| d.id == doc);
        for d in docs {
            let mut tops: Vec<u32> = d.tiles.keys().copied().collect();
            tops.sort_by_key(|y| std::cmp::Reverse(y.abs_diff(near)));
            for y in tops {
                if self.tiles_bytes <= TILES_BYTES {
                    return;
                }
                if d.id == doc && y == near {
                    continue;
                }
                if let Some(t) = d.tiles.remove(&y) {
                    d.asked.remove(&y);
                    self.tiles_bytes = self.tiles_bytes.saturating_sub((t.w * t.h * 4) as usize);
                }
            }
        }
    }

    pub(super) fn mail_of_doc(&self, id: u64) -> Option<LocalId> {
        self.shown
            .as_ref()?
            .mails
            .iter()
            .find_map(|m| match &m.body {
                Body::Read { doc: Some(d), .. } if d.id == id => Some(m.read.id),
                _ => None,
            })
    }

    pub(super) fn page(&mut self, id: u64, event: PageEvent) -> Task<Msg> {
        match event {
            PageEvent::Paint { y, height } => {
                let Some(message) = self.mail_of_doc(id) else {
                    return Task::none();
                };
                let tile = owl_reader::protocol::TILE_HEIGHT;
                let mut wanted = Vec::new();
                if let Some(mail) = self.mail_mut(message)
                    && let Body::Read { doc: Some(doc), .. } = &mut mail.body
                {
                    let first = (y.max(0.0) as u32) / tile;
                    let last = ((y + height).max(0.0) as u32).div_ceil(tile);
                    for n in first..last {
                        let top = n * tile;
                        if !doc.tiles.contains_key(&top) && doc.asked.insert(top) {
                            wanted.push(top);
                        }
                    }
                }
                if let (Some(first), Some(last)) = (wanted.first(), wanted.last()) {
                    self.send(Request::Paint {
                        doc: id,
                        y: *first as f32,
                        height: (last - first + tile) as f32,
                    });
                }
                Task::none()
            }
            PageEvent::Pointer { x, y, kind } => {
                self.send(Request::Pointer {
                    doc: id,
                    x,
                    y,
                    kind,
                });
                match kind {
                    // A link opens on a first click alone: a double click
                    // on it opens it once.
                    PointerKind::Down { clicks, .. } => {
                        let link = self
                            .hover
                            .filter(|(d, _)| *d == id && clicks == 1)
                            .map(|(_, l)| l);
                        self.pressed = Some((id, x, y, link));
                        self.focus = None;
                        Task::none()
                    }
                    PointerKind::Up => match self.pressed.take() {
                        Some((doc, px, py, Some(link)))
                            if doc == id
                                && (x - px).abs() + (y - py).abs() < CLICK_SLOP
                                && self.hover == Some((id, link)) =>
                        {
                            self.open_link(id, link)
                        }
                        _ => Task::none(),
                    },
                    PointerKind::Leave => {
                        if self.hover.is_some_and(|(d, _)| d == id) {
                            self.hover = None;
                        }
                        Task::none()
                    }
                    PointerKind::Move => Task::none(),
                }
            }
            PageEvent::Width(width) => {
                if (width - self.width).abs() > 1.0 {
                    self.width = width;
                    // A mail being laid out is laid out again once it is.
                    let laid: Vec<LocalId> = self
                        .shown
                        .iter()
                        .flat_map(|s| s.mails.iter())
                        .filter(|m| {
                            matches!(&m.body, Body::Read { doc: Some(d), .. } if d.laid.is_some())
                        })
                        .map(|m| m.read.id)
                        .collect();
                    for message in laid {
                        self.load(message);
                    }
                }
                Task::none()
            }
            PageEvent::Reveal(delta) => {
                self.reveal = None;
                iced::widget::operation::scroll_by(
                    scrollable_id(),
                    AbsoluteOffset { x: 0.0, y: delta },
                )
            }
        }
    }

    pub(super) fn key(&mut self, key: Key, cx: &Ctx<'_>) -> Task<Msg> {
        match key {
            Key::Plain => {
                let html: Vec<LocalId> = self
                    .shown
                    .iter()
                    .flat_map(|s| s.mails.iter())
                    .filter(|m| m.open && is_html(m))
                    .map(|m| m.read.id)
                    .collect();
                for message in html {
                    if let Some(mail) = self.mail_mut(message) {
                        mail.plain = !mail.plain;
                    }
                    self.reload(message);
                }
                self.hover = None;
                self.focus = None;
                Task::none()
            }
            Key::Next | Key::Previous => {
                let links = self.stops();
                if links.is_empty() {
                    return Task::none();
                }
                let at = self.focus.and_then(|f| links.iter().position(|s| *s == f));
                let next = match (key, at) {
                    (Key::Next, None) => 0,
                    (Key::Next, Some(at)) => (at + 1) % links.len(),
                    (_, None) => links.len() - 1,
                    (_, Some(at)) => (at + links.len() - 1) % links.len(),
                };
                let (doc, index) = links[next];
                self.focus = Some((doc, index));
                self.send(Request::FocusLink { doc, index });
                Task::none()
            }
            Key::Open => match self.focus {
                Some((doc, index)) => self.open_link(doc, index),
                None => Task::none(),
            },
            Key::Copy => match &self.selection {
                Some(text) => iced::clipboard::write(text.clone()),
                None => Task::none(),
            },
            Key::Scroll(by) => iced::widget::operation::scroll_by(
                scrollable_id(),
                AbsoluteOffset { x: 0.0, y: by },
            ),
            Key::Close => {
                self.sheet = None;
                self.popover = false;
                let _ = cx;
                Task::none()
            }
        }
    }

    /// A link of a mail, clicked or entered: only `http(s)` opens, and
    /// `mailto:` writes, from the mail's account (daily-use.md, section
    /// 6.2); a deceptive one asks first (CONT-13, CONT-14). A `mailto:` link
    /// that does not decode does nothing: the status line says why.
    fn open_link(&mut self, doc: u64, index: usize) -> Task<Msg> {
        if self.is_fold(doc, index) {
            self.toggle_history(doc);
            return Task::none();
        }
        let Some((_, _, link)) = self
            .links()
            .into_iter()
            .find(|(d, i, _)| *d == doc && *i == index)
        else {
            return Task::none();
        };
        let target = link.target.trim().to_owned();
        let lower = target.to_ascii_lowercase();
        let mailto = owl_compose::mailto::is_mailto(&target);
        if !(lower.starts_with("http://") || lower.starts_with("https://") || mailto) {
            return Task::none();
        }
        if mailto && owl_compose::mailto(&target).is_err() {
            return Task::none();
        }
        if link.deceptive {
            self.sheet = Some(LinkSheet {
                text: link.text,
                target,
            });
            return Task::none();
        }
        self.follow(target)
    }

    /// A link's target followed: a `mailto:` one a new message from the
    /// mail's account, as Nouveau message opens it; another the browser.
    pub(super) fn follow(&mut self, target: String) -> Task<Msg> {
        if !owl_compose::mailto::is_mailto(&target) {
            return self.open_uri(target);
        }
        let Some(shown) = &self.shown else {
            return Task::none();
        };
        let open = crate::composer::Open::mailto(shown.account.clone(), target, false);
        Task::done(Msg::Compose(Box::new(crate::composer::Msg::Open(open))))
    }

    pub(super) fn open_uri(&mut self, uri: String) -> Task<Msg> {
        let desktop = self.setup.desktop.clone();
        let generation = self.generation;
        let lang = self.lang;
        let message = self.shown.as_ref().map(|s| s.chosen);
        Task::perform(desktop.open_page(uri), move |opened| {
            match (opened, message) {
                (Err(e), Some(message)) => {
                    tracing::warn!(error = %e, "a link did not open");
                    Msg::Notice {
                        generation,
                        message,
                        words: Some(words::LINK_FAILED.get(lang).to_owned()),
                    }
                }
                _ => Msg::Done,
            }
        })
    }

    /// "Le copier maintenant": a mail whose body is not copied yet, asked
    /// of the background process.
    pub(super) fn fetch_now(&mut self, message: LocalId, cx: &Ctx<'_>) -> Task<Msg> {
        let Some((client, account)) = self.asking(cx) else {
            return Task::none();
        };
        let generation = self.generation;
        if let Some(mail) = self.mail_mut(message) {
            mail.fetch_now = FetchNow::Asking;
        }
        let lang = cx.lang;
        Task::perform(
            async move {
                client
                    .typed::<FetchNowAnswer>(LinkRequest::Account(AccountRequest::FetchNow {
                        account,
                        message,
                    }))
                    .await
            },
            move |answer| Msg::FetchedNow {
                generation,
                message,
                answer: answer.map_err(|e| match e {
                    CallError::Answer(problem) => crate::words::refusal(lang, &problem).to_owned(),
                    CallError::Link(_) => owl_words::refusal::OTHER.get(lang).to_owned(),
                }),
            },
        )
    }

    /// What the background process answered "Le copier maintenant".
    pub(super) fn fetched_now(
        &mut self,
        generation: u64,
        message: LocalId,
        answer: Result<FetchNowAnswer, String>,
    ) -> Task<Msg> {
        if !self.generation_is(generation) {
            return Task::none();
        }
        let Some(mail) = self.mail_mut(message) else {
            return Task::none();
        };
        mail.fetch_now = match answer {
            // Whole: a `changed` redraws it; until then, asked.
            Ok(answer) if answer.whole => FetchNow::Asking,
            Ok(answer) => FetchNow::Said(answer.words),
            Err(words) => FetchNow::Said(words),
        };
        Task::none()
    }

    /// An attachment opened from a private copy, or saved; a program only
    /// saved.
    pub(super) fn attachment(
        &mut self,
        message: LocalId,
        n: usize,
        save: bool,
        _cx: &Ctx<'_>,
    ) -> Task<Msg> {
        let Some(shown) = &self.shown else {
            return Task::none();
        };
        let Some(mail) = self.mail(message) else {
            return Task::none();
        };
        let Some(attachment) = mail.read.attachments.get(n).cloned() else {
            return Task::none();
        };
        let program = match &mail.body {
            Body::Read { content, .. } => content.kinds.get(n).is_none_or(|k| k.program),
            _ => true,
        };
        if !save && program {
            return Task::none();
        }
        let store = shown.store.clone();
        let generation = shown.generation;
        let desktop = self.setup.desktop.clone();
        let open_dir = self.setup.open_dir.clone();
        let lang = self.lang;
        let name = files::save_name(attachment.name.as_deref().unwrap_or_default(), "attachment");
        let part = attachment.part.clone();
        Task::perform(
            async move {
                let raw = match crate::stores::raw(&store, None, message).await {
                    crate::stores::Raw::Whole(raw) => raw,
                    _ => return Err("the message is not whole".to_owned()),
                };
                let bytes =
                    tokio::task::spawn_blocking(move || owl_mime::attachment_bytes(&raw, &part))
                        .await
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| "no such part".to_owned())?;
                if save {
                    let title = words::SAVE.get(lang).to_owned();
                    let Some(chosen) = desktop.clone().save_as(title, name).await? else {
                        return Ok(None);
                    };
                    let saved = tokio::task::spawn_blocking(move || files::save(&chosen, &bytes))
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    Ok(Some(words::saved(lang, desktop.show(&saved))))
                } else {
                    let copy = tokio::task::spawn_blocking(move || {
                        files::private_copy(&open_dir, &name, &bytes)
                    })
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                    desktop.open_file(copy).await?;
                    Ok(None)
                }
            },
            move |done: Result<Option<String>, String>| {
                let words = match done {
                    Ok(words) => words,
                    Err(e) => {
                        tracing::warn!(error = %e, "an attachment was not handed over");
                        Some(
                            if save {
                                words::SAVE_FAILED
                            } else {
                                words::OPEN_FAILED
                            }
                            .get(lang)
                            .to_owned(),
                        )
                    }
                };
                Msg::Notice {
                    generation,
                    message,
                    words,
                }
            },
        )
    }

    /// "Pas pour les agents"'s choices, each its key for screen readers
    /// and its words: this mail, its sender, its domain (not a public
    /// webmail's).
    pub(super) fn apart_choices(&self, lang: Lang) -> Vec<(&'static str, String, Apart)> {
        let mut choices = vec![(
            "apart:mail",
            words::THIS_MAIL.get(lang).to_owned(),
            Apart::Mail,
        )];
        let from = self
            .shown
            .as_ref()
            .and_then(|s| s.mails.last())
            .and_then(|m| m.read.from.first())
            .map(|f| f.address.to_ascii_lowercase());
        if let Some(from) = from {
            choices.push((
                "apart:sender",
                words::all_from(lang, from.clone()),
                Apart::Sender(from.clone()),
            ));
            if let Some((_, domain)) = from.rsplit_once('@')
                && !files::webmail(domain)
            {
                let domain = format!("@{domain}");
                choices.push((
                    "apart:domain",
                    words::all_from(lang, domain.clone()),
                    Apart::Domain(domain),
                ));
            }
        }
        choices
    }

    /// "Pas pour les agents": the mail by hand (`set_apart`), or its
    /// sender or domain in the account's list (`set_apart_senders`).
    pub(super) fn set_apart(&mut self, choice: Apart, on: bool, cx: &Ctx<'_>) -> Task<Msg> {
        let Some((client, account)) = self.asking(cx) else {
            return Task::none();
        };
        let Some(shown) = &self.shown else {
            return Task::none();
        };
        match choice {
            Apart::Mail => ask(
                client,
                LinkRequest::Gesture(GestureRequest::SetApart {
                    account,
                    conversation: shown.conversation.to_string(),
                    on,
                }),
            ),
            Apart::Sender(sender) | Apart::Domain(sender) => {
                let mut senders = cx
                    .account
                    .and_then(|a| a.settings.as_ref())
                    .map(|s| s.set_apart_senders.clone())
                    .unwrap_or_default();
                if !senders.iter().any(|s| s.eq_ignore_ascii_case(&sender)) {
                    senders.push(sender);
                }
                ask(
                    client,
                    LinkRequest::Settings(SettingsRequest::SetApartSenders { account, senders }),
                )
            }
        }
    }

    /// The conversation's page in Gmail's web: the last resort, a click
    /// away.
    pub(super) fn gmail_page(&self, cx: &Ctx<'_>) -> Option<String> {
        let address = &cx.account?.settings.as_ref()?.address;
        let thrid = self.shown.as_ref()?.read.as_ref()?.gm_thrid?;
        Some(crate::desktop::google::conversation(address, thrid))
    }
}

/// The first tiles, asked as soon as a mail is laid out.
fn first_tiles() -> [u32; 2] {
    let tile = owl_reader::protocol::TILE_HEIGHT;
    [0, tile]
}

/// An HTML mail: `t` shows its text.
/// Whether a subject says its mail forwards another: its quote is the
/// content.
fn forwarded(subject: &str) -> bool {
    let s = subject.trim_start().to_lowercase();
    ["fwd:", "fw:", "tr:", "wg:", "rv:", "fwd :", "tr :"]
        .iter()
        .any(|p| s.starts_with(p))
}

pub(super) fn is_html(mail: &Mail) -> bool {
    matches!(&mail.body, Body::Read { content, .. } if content.display.html.is_some())
}
