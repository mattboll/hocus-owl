//! The account's signature in its writing settings (richer-writing.md
//! section 2; S42): one for each address, kept by the background process.
//! "Reprendre ta signature de Gmail" shows what it found before "La
//! garder"; pasted HTML is cleaned here first, what was removed said
//! before it can be kept; "Image…" adds a file under the text. The
//! preview is the reader's drawing, in the window's theme or the other
//! one, and its plain-text version under it. Nothing is fetched before
//! the user keeps it.

use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::{column, container, row, text, text_editor};
use iced::{Alignment, Border, Element, Length};
use owl_link::{AccountSettings, GmailSignatureAnswer, SignatureKeptAnswer};
use owl_reader::Theme;
use owl_sanitize::signature::{self as clean, Cleaned, Removed};
use owl_store::KeptSignature;
use owl_types::AccountId;
use owl_words::{Lang, settings as words, sheet};

use super::{At, Msg, Settings, on};
use crate::app::Message;
use crate::clock::Clock;
use crate::fonts;
use crate::reader::aside::{Aside, Asides, Where};
use crate::sheets::{Answer, Ask, Effect, SignatureFile};
use crate::signed;
use crate::theme::Look;
use crate::ui::{self, note::Kind, sheet::Sheet};

/// The preview's width, inside a sheet.
const PREVIEW_WIDTH: f32 = 520.0;
/// The source "Image…"'s file takes until the background process names
/// it by its bytes.
const ADDED: &str = "cid:added@hocus-owl";

/// The signature's gestures.
#[derive(Debug, Clone)]
pub enum SigMsg {
    /// "Reprendre ta signature de Gmail".
    FromGmail,
    /// "Une autre", "La plus récente".
    Another,
    Newest,
    /// "La garder", "Garder, images intégrées".
    Keep,
    /// "Garder sans les images à distance".
    KeepWithout,
    /// "HTML…".
    Html,
    Paste(text_editor::Action),
    /// "Ouvrir un fichier…".
    OpenFile,
    /// "Image…".
    Image,
    /// "Revenir au texte".
    ToText,
    /// "Clair · Sombre".
    Theme(Theme),
    /// "En texte brut", folded or not.
    Plain,
}

/// What "Reprendre ta signature de Gmail" found, and which it is.
struct Found {
    answer: GmailSignatureAnswer,
    skip: usize,
    stamp: u64,
}

/// A paste cleaned: what is kept, or how long it was.
type Pasted = Result<Cleaned, usize>;

/// The signature's part of the sheet.
pub(super) struct Sig {
    /// The address set: the account's own or an alias's.
    address: String,
    /// What the account's folder keeps for it: `None` until read,
    /// `Some(None)` for a text signature.
    kept: Option<Option<Arc<KeptSignature>>>,
    /// The preview's theme, when not the window's.
    theme: Option<Theme>,
    plain: bool,
    looking: bool,
    found: Option<Found>,
    pasted: text_editor::Content,
    cleaned: Option<Pasted>,
    pasted_stamp: u64,
    keeping: bool,
    refusal: Option<String>,
    /// Said once kept: the images that did not come.
    said: Option<String>,
}

impl Sig {
    pub(super) fn new(settings: &AccountSettings) -> Sig {
        Sig::of(settings.address.trim().to_lowercase())
    }

    /// The signature of `address`, lower case, not read yet.
    pub(super) fn of(address: String) -> Sig {
        Sig {
            address,
            kept: None,
            theme: None,
            plain: false,
            looking: false,
            found: None,
            pasted: text_editor::Content::new(),
            cleaned: None,
            pasted_stamp: 0,
            keeping: false,
            refusal: None,
            said: None,
        }
    }

    /// The kept signature read from the account's folder.
    pub(super) fn read(&self, account: &AccountId) -> Effect {
        Effect::ReadSignature(account.clone(), self.address.clone())
    }

    /// An HTML or image signature is kept: the text is generated from it.
    pub(super) fn is_rich(&self) -> bool {
        matches!(self.kept, Some(Some(_)))
    }
}

impl Settings {
    pub(super) fn sig_update(&mut self, msg: SigMsg, settings: &AccountSettings) -> Effect {
        let account = self.account.clone();
        let sig = &mut self.sig;
        if sig.keeping {
            return Effect::None;
        }
        match msg {
            SigMsg::FromGmail => {
                self.at = At::Gmail;
                sig.found = None;
                sig.refusal = None;
                sig.said = None;
                self.sig_find(0)
            }
            SigMsg::Another => {
                let next = sig
                    .found
                    .as_ref()
                    .and_then(|f| f.answer.found.as_ref())
                    .map(|f| f.next);
                match next {
                    Some(next) if !sig.looking => self.sig_find(next),
                    _ => Effect::None,
                }
            }
            SigMsg::Newest if !sig.looking => self.sig_find(0),
            SigMsg::Newest => Effect::None,
            SigMsg::Keep | SigMsg::KeepWithout => {
                let with = matches!(msg, SigMsg::Keep);
                let (html, remote) = match self.at {
                    At::Gmail => match sig.found.as_ref().and_then(|f| f.answer.found.as_ref()) {
                        Some(found) => (
                            found.html.clone(),
                            found.remote.iter().map(|r| r.url.clone()).collect(),
                        ),
                        None => return Effect::None,
                    },
                    At::Html => match &sig.cleaned {
                        Some(Ok(cleaned)) => (
                            cleaned.html.clone(),
                            if with {
                                cleaned.remote.iter().map(|r| r.url.clone()).collect()
                            } else {
                                Vec::new()
                            },
                        ),
                        _ => return Effect::None,
                    },
                    _ => return Effect::None,
                };
                sig.keeping = true;
                sig.refusal = None;
                Effect::KeepSignature {
                    account,
                    address: sig.address.clone(),
                    html: Some(html),
                    remote,
                    file: None,
                }
            }
            SigMsg::Html => {
                self.at = At::Html;
                sig.refusal = None;
                sig.said = None;
                Effect::None
            }
            SigMsg::Paste(action) => {
                let edits = action.is_edit();
                sig.pasted.perform(action);
                if edits {
                    let raw = sig.pasted.text();
                    sig.set_pasted(&raw);
                }
                Effect::None
            }
            SigMsg::OpenFile => Effect::ChooseSignatureFile(SignatureFile::Html),
            SigMsg::Image => {
                sig.refusal = None;
                sig.said = None;
                Effect::ChooseSignatureFile(SignatureFile::Image)
            }
            SigMsg::ToText => {
                sig.keeping = true;
                sig.refusal = None;
                Effect::KeepSignature {
                    account,
                    address: sig.address.clone(),
                    html: None,
                    remote: Vec::new(),
                    file: None,
                }
            }
            SigMsg::Theme(theme) => {
                sig.theme = Some(theme);
                Effect::None
            }
            SigMsg::Plain => {
                sig.plain = !sig.plain;
                let _ = settings;
                Effect::None
            }
        }
    }

    fn sig_find(&mut self, skip: usize) -> Effect {
        self.sig.looking = true;
        self.sig.refusal = None;
        if let Some(found) = &mut self.sig.found {
            found.skip = skip;
        }
        Effect::Ask(Ask::FindGmailSignature {
            account: self.account.clone(),
            address: self.sig.address.clone(),
            skip,
        })
    }

    /// "Image…"'s file chosen: under the text, or under the kept
    /// signature, its name as its `alt`.
    fn sig_image(&mut self, path: PathBuf) -> Effect {
        let alt = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let above = match &self.sig.kept {
            Some(Some(kept)) => kept.html.clone(),
            _ => signed::text_html(self.signature.text().trim_end_matches('\n')),
        };
        let html = format!(
            "{above}<div><img src=\"{ADDED}\" alt=\"{}\"></div>",
            owl_sanitize::escape(&alt)
        );
        self.sig.keeping = true;
        Effect::KeepSignature {
            account: self.account.clone(),
            address: self.sig.address.clone(),
            html: Some(html),
            remote: Vec::new(),
            file: Some((ADDED.to_owned(), path)),
        }
    }

    /// An answer about the signature; given back when it is another's.
    pub(super) fn sig_answered(
        &mut self,
        answer: Answer,
        lang: Lang,
    ) -> Result<Effect, Box<Answer>> {
        let said = |problem: &owl_link::Problem| crate::words::refusal(lang, problem).to_owned();
        let sig = &mut self.sig;
        match answer {
            Answer::KeptSignature(account, address, kept) => {
                if account == self.account && address == sig.address {
                    sig.kept = Some(kept);
                }
            }
            Answer::GmailSignature(result) => {
                sig.looking = false;
                match result {
                    Ok(answer) => {
                        sig.refusal = None;
                        let skip = sig.found.as_ref().map_or(0, |f| f.skip);
                        let stamp = answer.found.as_ref().map_or(0, |f| signed::stamp(&f.html));
                        sig.found = Some(Found {
                            answer,
                            skip,
                            stamp,
                        });
                    }
                    Err(problem) => sig.refusal = Some(said(&problem)),
                }
            }
            Answer::SignatureKept(result) => {
                sig.keeping = false;
                match result {
                    Ok(kept) => {
                        sig.said = (!kept.failed.is_empty())
                            .then(|| words::sig_not_fetched(lang, kept.failed.join(", ")));
                        sig.found = None;
                        sig.pasted = text_editor::Content::new();
                        sig.cleaned = None;
                        sig.kept = None;
                        self.signature = text_editor::Content::with_text(&kept.answer.text);
                        self.at = At::Settings;
                        return Ok(self.sig.read(&self.account));
                    }
                    Err(problem) => sig.refusal = Some(said(&problem)),
                }
            }
            Answer::SignatureChosen(SignatureFile::Image, Some(path)) => {
                return Ok(self.sig_image(path));
            }
            Answer::SignatureChosen(_, _) => {}
            Answer::SignatureHtml(Ok(raw)) => {
                sig.pasted = text_editor::Content::with_text(&raw);
                sig.set_pasted(&raw);
            }
            Answer::SignatureHtml(Err(words)) => sig.refusal = Some(words),
            other => return Err(Box::new(other)),
        }
        Ok(Effect::None)
    }

    /// "Reprendre ta signature de Gmail" waits for its answer, for the
    /// tests.
    pub fn sig_looking(&self) -> bool {
        self.sig.looking
    }

    /// The text typed is not the signature when an HTML or image one is
    /// kept: its plain version is generated.
    pub(super) fn sig_is_rich(&self) -> bool {
        self.sig.is_rich()
    }

    /// What the reader draws for the preview, the window in `window`'s
    /// theme.
    pub fn preview(&self, window: Theme) -> Option<Aside> {
        let sig = &self.sig;
        let theme = sig.theme.unwrap_or(window);
        let (html, parts, stamp) = match self.at {
            At::Gmail => {
                let found = sig.found.as_ref()?;
                (
                    found.answer.found.as_ref()?.html.clone(),
                    Vec::new(),
                    found.stamp,
                )
            }
            At::Html => match &sig.cleaned {
                Some(Ok(cleaned)) => (cleaned.html.clone(), Vec::new(), sig.pasted_stamp),
                _ => return None,
            },
            At::Settings => {
                let kept = sig.kept.as_ref()?.as_ref()?;
                let (html, parts) = signed::drawn(kept);
                let stamp = signed::stamp(&html);
                (html, parts, stamp)
            }
            _ => return None,
        };
        Some(Aside {
            html,
            parts,
            stamp,
            theme,
            width: PREVIEW_WIDTH,
        })
    }

    /// The signature is written in a field: no kept one (HTML, an image)
    /// is shown instead.
    pub(super) fn signature_written(&self) -> bool {
        self.sig.kept.as_ref().and_then(|k| k.as_ref()).is_none()
    }

    /// The signature's gestures wait while one is kept.
    pub(super) fn signature_idle(&self) -> bool {
        !self.sig.keeping
    }

    /// The signature in the settings: its heading, the text or the
    /// preview, its gestures.
    pub(super) fn signature_part<'a>(
        &'a self,
        look: Look,
        lang: Lang,
        gmail: bool,
        window: Theme,
        asides: &'a Asides,
        settings: &'a AccountSettings,
    ) -> Element<'a, Message> {
        let sig = &self.sig;
        let rich = sig.kept.as_ref().and_then(|k| k.as_ref());
        let same = rich.is_none() && super::addresses::signs_as_account(settings, &sig.address);
        let kind: String = match rich {
            None if same => words::sig_same_as(lang, settings.address.trim()),
            None => words::SIG_KIND_TEXT.get(lang).to_owned(),
            Some(kept) if !kept.images.is_empty() && !kept.html.contains("<table") => {
                words::SIG_KIND_IMAGE.get(lang).to_owned()
            }
            Some(_) => words::SIG_KIND_HTML.get(lang).to_owned(),
        };
        let t = look.t;
        let mut head = row![
            text(words::sig_of(lang, &sig.address))
                .size(13.0)
                .font(fonts::MANROPE_BOLD)
                .color(t.text),
            text(kind).size(12.0).font(fonts::MANROPE).color(t.faint),
            iced::widget::Space::new().width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let mut c = column![].spacing(10);
        match rich {
            Some(_) => {
                head = head.push(themes(look, lang, sig.theme.unwrap_or(window)));
                c = c.push(head).push(paper(look, asides));
                let plain = super::addresses::signature_of(settings, &sig.address);
                c = c.push(plain_fold(look, lang, sig.plain, plain));
            }
            None => {
                c = c.push(head).push(
                    ui::area(look, words::SIGNATURE.get(lang), &self.signature)
                        .id(crate::sheets::ids::signature())
                        .hint(words::SIGNATURE_LINE.get(lang))
                        .on_action(move |a| on(Msg::Signature(a))),
                );
            }
        }
        let idle = !sig.keeping;
        let press = |b: ui::button::Button<'a, Message>, m: SigMsg| {
            if idle { b.on_press(on(Msg::Sig(m))) } else { b }
        };
        let mut acts = row![].spacing(8).align_y(Alignment::Center);
        if gmail {
            acts = acts.push(press(
                ui::button(look, words::SIG_FROM_GMAIL.get(lang)).primary(),
                SigMsg::FromGmail,
            ));
        }
        acts = acts
            .push(press(
                ui::button(look, words::SIG_IMAGE.get(lang)).icon(ui::Icon::Image),
                SigMsg::Image,
            ))
            .push(press(
                ui::button(look, words::SIG_HTML.get(lang)),
                SigMsg::Html,
            ));
        if rich.is_some() {
            acts = acts.push(press(
                ui::button(look, words::SIG_TO_TEXT.get(lang)).small(),
                SigMsg::ToText,
            ));
        }
        c = c.push(acts);
        if let Some(words) = &sig.said {
            c = c.push(ui::note(look, Kind::Refused, words.clone()));
        }
        if self.at == At::Settings
            && let Some(words) = &sig.refusal
        {
            c = c.push(ui::note(look, Kind::Refused, words.clone()));
        }
        c.into()
    }

    /// "Ta signature sur Gmail": what was found, from which mail, the
    /// image it names, "La garder".
    pub(super) fn gmail_step<'a>(
        &'a self,
        look: Look,
        lang: Lang,
        clock: Clock,
        window: Theme,
        asides: &'a Asides,
    ) -> Sheet<'a, Message> {
        let sig = &self.sig;
        let mut s = ui::sheet(look, words::SIG_GMAIL_TITLE.get(lang));
        let found = sig.found.as_ref();
        let shown = found.and_then(|f| f.answer.found.as_ref());
        if sig.looking && shown.is_none() {
            s = s.push(ui::note(
                look,
                Kind::Busy(None),
                words::SIG_LOOKING.get(lang),
            ));
        }
        if let (Some(f), None, false) = (found, shown, sig.looking) {
            s = s.push(ui::note(
                look,
                Kind::Plain,
                words::sig_none(
                    lang,
                    words::SigNone {
                        n: f.answer.looked_at,
                        address: &sig.address,
                    },
                ),
            ));
            // After "Une autre", none older: back to the newest.
            if f.skip > 0 {
                s = s.push(
                    ui::link(look, words::SIG_NEWEST.get(lang))
                        .on_press(on(Msg::Sig(SigMsg::Newest))),
                );
            }
        }
        if let Some(shown) = shown {
            let at = clock.local(shown.date);
            let date = owl_words::when::long_day(lang, at.day, clock.today());
            let source = match &shown.to {
                Some(to) => words::sig_source(
                    lang,
                    words::SigSource {
                        date: &date,
                        to,
                        address: &sig.address,
                    },
                ),
                None => words::sig_source_alone(
                    lang,
                    words::SigSourceAlone {
                        date: &date,
                        address: &sig.address,
                    },
                ),
            };
            let mut link = ui::link(look, words::SIG_ANOTHER.get(lang));
            if !sig.looking {
                link = link.on_press(on(Msg::Sig(SigMsg::Another)));
            }
            s = s.push(
                ui::note(look, Kind::Found, "").words(
                    row![text(source).size(13.0).width(Length::Fill), link,]
                        .spacing(10)
                        .align_y(Alignment::Center),
                ),
            );
            s = s.push(shown_head(look, lang, sig.theme.unwrap_or(window)));
            s = s.push(paper(look, asides));
            s = s.push_maybe(remote_note(look, lang, &shown.remote));
            s = s.push(plain_fold(look, lang, sig.plain, &shown.plain));
        }
        s = s.push_maybe(
            sig.refusal
                .as_ref()
                .map(|w| ui::note(look, Kind::Refused, w.clone())),
        );
        let mut keep = ui::button(look, words::SIG_KEEP.get(lang)).primary();
        if shown.is_some() && !sig.keeping && !sig.looking {
            keep = keep.on_press(on(Msg::Sig(SigMsg::Keep)));
        }
        let mut cancel = ui::button(look, sheet::CANCEL.get(lang));
        if !sig.keeping {
            cancel = cancel.on_press(on(Msg::Back));
        }
        s.action(cancel).action(keep)
    }

    /// "Coller du HTML": the field, what the cleaning removed, the remote
    /// images named, the preview.
    pub(super) fn html_step<'a>(
        &'a self,
        look: Look,
        lang: Lang,
        window: Theme,
        asides: &'a Asides,
    ) -> Sheet<'a, Message> {
        let sig = &self.sig;
        let mut s = ui::sheet(look, words::SIG_HTML_TITLE.get(lang))
            .wide()
            .push(
                ui::area(look, words::SIG_HTML_FIELD.get(lang), &sig.pasted)
                    .id(crate::sheets::ids::signature_html())
                    .on_action(move |a| on(Msg::Sig(SigMsg::Paste(a)))),
            );
        let mut remote = false;
        match &sig.cleaned {
            Some(Err(chars)) => {
                s = s.push(ui::note(
                    look,
                    Kind::Refused,
                    words::sig_too_long(lang, chars),
                ));
            }
            Some(Ok(cleaned)) => {
                if let Some(said) = removed_words(lang, &cleaned.removed) {
                    s = s.push(ui::note(look, Kind::Refused, said));
                }
                s = s.push_maybe(remote_note(
                    look,
                    lang,
                    &cleaned
                        .remote
                        .iter()
                        .map(|r| owl_link::SignatureRemote {
                            url: r.url.clone(),
                            name: r.name.clone(),
                            host: r.host.clone(),
                        })
                        .collect::<Vec<_>>(),
                ));
                remote = !cleaned.remote.is_empty();
                s = s.push(shown_head(look, lang, sig.theme.unwrap_or(window)));
                s = s.push(paper(look, asides));
            }
            None => {}
        }
        s = s.push_maybe(
            sig.refusal
                .as_ref()
                .map(|w| ui::note(look, Kind::Refused, w.clone())),
        );
        let ready = matches!(sig.cleaned, Some(Ok(_))) && !sig.keeping;
        let idle = !sig.keeping;
        let mut open = ui::button(look, words::SIG_HTML_FILE.get(lang));
        let mut cancel = ui::button(look, sheet::CANCEL.get(lang));
        if idle {
            open = open.on_press(on(Msg::Sig(SigMsg::OpenFile)));
            cancel = cancel.on_press(on(Msg::Back));
        }
        s = s.back(open).action(cancel);
        if remote {
            let mut without = ui::button(look, words::SIG_HTML_KEEP_WITHOUT.get(lang));
            let mut with = ui::button(look, words::SIG_HTML_KEEP_WITH.get(lang)).primary();
            if ready {
                without = without.on_press(on(Msg::Sig(SigMsg::KeepWithout)));
                with = with.on_press(on(Msg::Sig(SigMsg::Keep)));
            }
            s.action(without).action(with)
        } else {
            let mut keep = ui::button(look, words::SIG_HTML_KEEP.get(lang)).primary();
            if ready {
                keep = keep.on_press(on(Msg::Sig(SigMsg::Keep)));
            }
            s.action(keep)
        }
    }
}

impl Sig {
    fn set_pasted(&mut self, raw: &str) {
        self.cleaned = if raw.trim().is_empty() {
            None
        } else {
            Some(clean::clean(raw).map_err(|_| raw.chars().count()))
        };
        self.pasted_stamp = self
            .cleaned
            .as_ref()
            .and_then(|c| c.as_ref().ok())
            .map_or(0, |c| signed::stamp(&c.html));
    }
}

/// "Retiré : 1 script, 1 formulaire, …", none when nothing was.
pub fn removed_words(lang: Lang, removed: &Removed) -> Option<String> {
    let parts: Vec<String> = [
        (
            removed.scripts,
            words::sig_removed_scripts as fn(Lang, u64) -> String,
        ),
        (removed.forms, words::sig_removed_forms),
        (removed.frames, words::sig_removed_frames),
        (removed.events, words::sig_removed_events),
        (removed.styles, words::sig_removed_styles),
        (removed.metas, words::sig_removed_metas),
        (removed.links, words::sig_removed_links),
        (removed.images, words::sig_removed_images),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, said)| said(lang, n as u64))
    .collect();
    (!parts.is_empty()).then(|| words::sig_removed(lang, parts.join(", ")))
}

/// "1 image à distance : logo.png chez googleusercontent.com, …".
fn remote_note<'a>(
    look: Look,
    lang: Lang,
    remote: &[owl_link::SignatureRemote],
) -> Option<Element<'a, Message>> {
    if remote.is_empty() {
        return None;
    }
    let names: Vec<String> = remote
        .iter()
        .map(|r| {
            words::sig_remote_at(
                lang,
                words::SigRemoteAt {
                    name: &r.name,
                    host: &r.host,
                },
            )
        })
        .collect();
    let said = words::sig_remote(
        lang,
        words::SigRemote {
            n: remote.len() as u64,
            names: names.join(", "),
        },
    );
    Some(ui::note(look, Kind::Plain, said).into())
}

/// "Ce qui sera gardé", and the preview's theme.
fn shown_head<'a>(look: Look, lang: Lang, theme: Theme) -> Element<'a, Message> {
    row![
        text(words::SIG_SHOWN.get(lang).to_owned())
            .size(12.5)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(look.t.dim)
            .width(Length::Fill),
        themes(look, lang, theme),
    ]
    .align_y(Alignment::Center)
    .into()
}

/// "Clair · Sombre".
fn themes<'a>(look: Look, lang: Lang, theme: Theme) -> Element<'a, Message> {
    ui::seg::seg(
        look,
        [
            (words::LIGHT.get(lang).to_owned(), Theme::Light),
            (words::DARK.get(lang).to_owned(), Theme::Dark),
        ],
        &theme,
        |t| on(Msg::Sig(SigMsg::Theme(t))),
    )
}

/// The reader's drawing on its paper, or a line while it lays it out.
fn paper<'a>(look: Look, asides: &'a Asides) -> Element<'a, Message> {
    let rim = look.t.rim;
    let inside: Element<'a, Message> = match asides.view(Where::Settings) {
        Some(drawn) => drawn,
        None => text("…").size(14.0).color(look.t.faint).into(),
    };
    container(inside)
        .width(Length::Fixed(PREVIEW_WIDTH + 2.0))
        .padding(1)
        .clip(true)
        .style(move |_| container::Style {
            border: Border {
                color: rim,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// "En texte brut": what the plain part carries after `-- `.
fn plain_fold<'a>(look: Look, lang: Lang, open: bool, plain: &str) -> Element<'a, Message> {
    let t = look.t;
    let head = ui::link(look, words::SIG_PLAIN.get(lang)).on_press(on(Msg::Sig(SigMsg::Plain)));
    if !open {
        return head.into();
    }
    column![
        head,
        text(format!("-- \n{plain}"))
            .size(12.5)
            .font(fonts::MANROPE)
            .color(t.text2),
    ]
    .spacing(6)
    .into()
}

/// What keeping gave back: the background process's answer, and the
/// remote images that did not come, by name.
#[derive(Debug, Clone)]
pub struct KeptNow {
    pub answer: SignatureKeptAnswer,
    pub failed: Vec<String>,
}
