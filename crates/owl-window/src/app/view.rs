//! The window's frame as it draws it (window-reading.md, sections 3, 4
//! and 10): the header strip, the banners, the sidebar, the list or the
//! search, the reader, and the sheet over them.

use iced::widget::{Space, column, container, mouse_area, opaque, row, stack, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length};
use owl_link::AccountRights;
use owl_words::window;

use super::{Link, Message, Window};
use crate::fonts;
use crate::list;
use crate::reader;
use crate::search;
use crate::sidebar;
use crate::states::AccountState;
use crate::theme::Look;
use crate::ui::{self, Icon, Tone};

impl Window {
    pub fn view(&self) -> Element<'_, Message> {
        let look = self.look();
        let mut page = column![header(self, look)];
        for banner in self.banners(look) {
            page = page.push(banner);
        }
        let mut panes = row![].height(Length::Fill);
        if !self.narrow() {
            panes = panes.push(
                self.sidebar
                    .view(self.side_context(look))
                    .map(Message::Sidebar),
            );
        }
        page = page.push(panes.push(self.panes(look)));
        let win = look.t.win;
        let page: Element<'_, Message> = container(page)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(win.into()),
                ..container::Style::default()
            })
            .into();
        let page = match self.foot_view(look) {
            Some(foot) => stack![page, foot].into(),
            None => page,
        };
        // A sheet comes faded, from a little above its place.
        let pose = self.sheet_pose();
        let sheet_look = look.faded(pose.opacity);
        let page = match self.trash_sheet(sheet_look) {
            Some(sheet) => sheet
                .offset(pose.offset())
                .still(self.still())
                .over(page, Some(Message::Triage(crate::triage::Msg::TrashCancel))),
            None => page,
        };
        let page = match self
            .reader
            .link_sheet(sheet_look, self.lang, Message::Reader)
        {
            Some(sheet) => sheet
                .offset(pose.offset())
                .still(self.still())
                .over(page, Some(Message::Reader(reader::Msg::CloseSheet))),
            None => page,
        };
        // Nothing closes the conflict sheet but an answer.
        let page = match self.composing.conflict_sheet(
            sheet_look,
            self.lang,
            self.clock,
            Message::Composer,
        ) {
            Some(sheet) => sheet
                .offset(pose.offset())
                .still(self.still())
                .over(page, None),
            None => page,
        };
        // A key pressed with Ctrl types nothing in a field (section 12).
        ui::typing(self.sheets.view(self.around(), page)).into()
    }

    /// The window's foot (`.wfoot`): the outbox's bars, newest on top,
    /// then the toast; 560 px at most, 16 px from the bottom and the
    /// sides, 8 px apart.
    fn foot_view(&self, look: Look) -> Option<Element<'_, Message>> {
        use crate::triage::Msg;
        let mut foot: Vec<Element<'_, Message>> = self
            .sending
            .bars_view(self.sending_cx(look))
            .into_iter()
            .map(|bar| bar.map(Message::Sending))
            .collect();
        if let Some(toast) = self.triage.toast.as_ref() {
            let pose = self.toast_pose();
            // With reduced motion its countdown is still, whole.
            let left = if self.still() { 1.0 } else { toast.left };
            let mut card = ui::toast(look.faded(pose.opacity), toast.words.clone())
                .line(toast.line.clone())
                .left(left)
                .on_close(
                    owl_words::toast::CLOSE.get(self.lang),
                    Message::Triage(Msg::Close),
                );
            if let Some(open) = &toast.open {
                card = card.action(
                    owl_words::toast::OPEN.get(self.lang),
                    Message::Sending(crate::sending::Msg::OpenDraft {
                        account: open.account.clone(),
                        draft: open.draft,
                        conversation: open.conversation,
                    }),
                );
            }
            if toast.undoes() {
                card = card.undo(
                    owl_words::toast::UNDO.get(self.lang),
                    Message::Triage(Msg::Undo),
                );
            }
            foot.push(ui::moving(card).offset(pose.offset()).into());
        }
        if foot.is_empty() {
            return None;
        }
        let width = ui::toast::WIDTH.min(self.width - 32.0).max(0.0);
        // Above the reader's foot, never over its buttons (S40's
        // `.win:has(.rfoot) .wfoot{bottom:72px}`).
        let bottom = if self.reader_foot(look) { 72.0 } else { 16.0 };
        Some(
            container(column(foot).spacing(8).width(width))
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(iced::Padding::default().bottom(bottom))
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .into(),
        )
    }

    /// Whether the reader shows its foot's buttons (Répondre…).
    fn reader_foot(&self, look: Look) -> bool {
        let Some(account) = self
            .reader
            .shown()
            .and_then(|shown| self.rights(&shown.account))
        else {
            return false;
        };
        self.reader
            .writes_at_foot(&self.reader_view_cx(look, account))
    }

    /// The Trash's sheet (triage.md, section 11), while it asks: how many,
    /// what happens to them; "Annuler", then "Mettre à la corbeille".
    fn trash_sheet(&self, look: Look) -> Option<ui::sheet::Sheet<'_, Message>> {
        use crate::triage::{Msg, grouped};
        use owl_words::triage as words;
        let ask = self.triage.trash.as_ref()?;
        let lang = self.lang;
        let n = grouped(lang, ask.n);
        let said = if ask.gmail {
            words::trash_gmail(lang, n)
        } else {
            words::trash_server(lang, n)
        };
        Some(
            ui::sheet(look, words::trash_title(lang, n))
                .push(ui::paragraph(look, said))
                .action(
                    ui::button(look, words::CANCEL.get(lang))
                        .on_press(Message::Triage(Msg::TrashCancel)),
                )
                .action(
                    ui::button(look, words::TRASH_GO.get(lang))
                        .primary()
                        .on_press(Message::Triage(Msg::TrashGo)),
                ),
        )
    }

    /// The list and the reader, once an account is shown; narrow, the
    /// list, or the reader with its way back.
    /// The reader with nothing open: its keys, and Nouveau message for an
    /// account that sends (the mockup's "Rien d'ouvert").
    fn nothing_open(&self, look: Look, account: &AccountRights) -> Element<'static, Message> {
        use owl_words::{a11y, reader as words};
        let t = look.t;
        let lang = self.lang;
        let writes = sidebar::group_of(account) != sidebar::Group::Kept;
        let said = |w: &'static str| -> Element<'static, Message> {
            iced::widget::text(w).size(13.0).color(t.faint).into()
        };
        let key = |k: &'static str| ui::key(look, k, false);
        let mut line: Vec<Element<'static, Message>> = vec![
            key("j"),
            key("k"),
            said(words::TO_BROWSE.get(lang)),
            key(a11y::ENTER.get(lang)),
            said(words::TO_READ.get(lang)),
            key("/"),
            said(words::TO_SEARCH.get(lang)),
        ];
        if writes {
            line.extend([key(crate::shortcut::NEW), said(words::TO_WRITE.get(lang))]);
        }
        line.extend([key("?"), said(words::FOR_EVERY_KEY.get(lang))]);
        let mut inside = column![
            iced::widget::text(words::NOTHING_OPEN.get(lang))
                .size(14.0)
                .font(fonts::MANROPE_BOLD)
                .color(t.dim),
            container(
                iced::widget::Row::with_children(line)
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .wrap()
                    .vertical_spacing(4)
                    .align_x(Alignment::Center),
            )
            .max_width(380),
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        if writes {
            inside = inside.push(
                container(
                    ui::button(look, owl_words::sidebar::NEW_MESSAGE.get(lang))
                        .icon(Icon::Pen)
                        .small()
                        .on_press(Message::Sidebar(sidebar::Message::NewMessage)),
                )
                .padding(iced::Padding::default().top(18.0)),
            );
        }
        container(inside).padding(24).center(Length::Fill).into()
    }

    fn panes(&self, look: Look) -> Element<'_, Message> {
        let paper = look.t.paper;
        let narrow = self.narrow();
        let Some(account) = self.current.as_ref().and_then(|id| self.rights(id)) else {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        };
        if self.store(&account.id).is_none() {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        }
        // The composer: under its conversation, else alone in the pane.
        let below = self.composer_below();
        let alone = if below {
            None
        } else {
            self.composer_view(look, true)
        };
        if narrow && let Some(alone) = alone {
            // Narrow, it fills the window, with its way back (Fermer).
            let back = ui::tool(
                look,
                Icon::ChevronLeft,
                30.0,
                ui::hint(owl_words::composer::CLOSE.get(self.lang))
                    .key(crate::shortcut::escape(self.lang)),
                Message::Composer(crate::composer::Msg::Close),
            );
            let top = column![
                container(row![back]).padding([8, 12]).width(Length::Fill),
                ui::banner::rule(look.t.div),
            ];
            return container(column![top, alone.map(Message::Composer)])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(paper.into()),
                    ..container::Style::default()
                })
                .into();
        }
        let reader = |top: Option<Element<'static, Message>>| {
            let mut inside = column![];
            if let Some(top) = top {
                inside = inside.push(top);
            }
            let shown = match alone {
                Some(alone) => alone.map(Message::Composer),
                None if self.opened().is_none() && self.reader.shown().is_none() => {
                    if self.asleep(&account.id) {
                        Space::new().into()
                    } else {
                        self.nothing_open(look, account)
                    }
                }
                None => {
                    let read = self.reader_view_cx(look, account);
                    let composer = self
                        .composer_view(look, false)
                        .filter(|_| below)
                        .map(|c| c.map(|m| reader::Msg::Compose(Box::new(m))));
                    self.reader.view_with(read, composer).map(Message::Reader)
                }
            };
            container(inside.push(shown))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(paper.into()),
                    ..container::Style::default()
                })
        };
        let searching = self.search.is_shown();
        if narrow && self.opened().is_some() {
            let back = if searching {
                Message::Search(search::Msg::Key(search::Key::Back))
            } else {
                Message::List(list::Message::Key(list::Key::Back))
            };
            let said = ui::hint(window::BACK.get(self.lang)).key(crate::shortcut::BACK);
            let back = container(row![ui::tool(look, Icon::ChevronLeft, 30.0, said, back)])
                .padding([8, 12])
                .width(Length::Fill);
            let top = column![back, ui::banner::rule(look.t.div)];
            return reader(Some(top.into())).into();
        }
        let list = if let Some(place) = self.writing_place() {
            let cx = self.sending_cx(look);
            let shown = if place == list::Place::Drafts {
                let open = self.composing.draft().map(|d| d.id);
                self.sending.drafts_view(cx, account, open, narrow)
            } else {
                self.sending.outbox_view(cx, account, narrow)
            };
            shown.map(Message::Sending)
        } else if searching {
            let cx = search::Context {
                look,
                lang: self.lang,
                fill: narrow,
                picker: self
                    .picker()
                    .filter(|p| p.from != crate::later::From::Reader),
                still: self.still(),
            };
            self.search.view(cx).map(Message::Search)
        } else {
            let cx = list::Context {
                look,
                lang: self.lang,
                account: account.name.as_str(),
                gmail: sidebar::gmail(account),
                fill: narrow,
                picker: self
                    .picker()
                    .filter(|p| p.from != crate::later::From::Reader),
                offers: self.offers(&account.id),
                drafts: self.sending.kept(&account.id),
                filling: self.filling(&account.id),
                unsubscribe: self
                    .writes(&account.id)
                    .then(|| self.unsubscribing.held_of(&account.id)),
            };
            self.list.view(cx).map(Message::List)
        };
        if narrow {
            return list;
        }
        row![list, reader(None)].height(Length::Fill).into()
    }

    /// The link's banners (the background process gone, not started, of
    /// another version), else the current account's state's.
    fn banners(&self, look: Look) -> Vec<Element<'_, Message>> {
        self.banners_said()
            .into_iter()
            .map(|said| {
                let mut banner = ui::banner(look, said.tone, said.title);
                if let Some(line) = said.line {
                    banner = banner.line(line);
                }
                for (words, message, primary) in said.actions {
                    let mut button = ui::button(look, words).small().on_press(message);
                    if primary {
                        button = button.primary();
                    }
                    banner = banner.action(button);
                }
                banner.into()
            })
            .collect()
    }

    /// What the banners say and offer, for the view and screen readers: a
    /// desktop's `mailto:` link that did not decode (daily-use.md, section
    /// 6.1), then the link's or the account's.
    pub(super) fn banners_said(&self) -> Vec<BannerSaid> {
        let mut all = Vec::new();
        if self.bad_link {
            all.push(BannerSaid {
                tone: Tone::Warning,
                title: owl_words::reader::MAILTO_MALFORMED
                    .get(self.lang)
                    .to_owned(),
                line: None,
                actions: vec![(
                    owl_words::toast::CLOSE.get(self.lang).to_owned(),
                    Message::LinkSeen,
                    false,
                )],
            });
        }
        all.extend(self.state_banners_said());
        all
    }

    fn state_banners_said(&self) -> Vec<BannerSaid> {
        let lang = self.lang;
        let said = |tone, title: &str| BannerSaid {
            tone,
            title: title.to_owned(),
            line: None,
            actions: Vec::new(),
        };
        match &self.link {
            Link::Gone => vec![BannerSaid {
                line: Some(window::RECONNECTING.get(lang).to_owned()),
                ..said(Tone::Warning, window::DAEMON_GONE.get(lang))
            }],
            Link::NotStarted => vec![BannerSaid {
                actions: vec![(window::RETRY.get(lang).to_owned(), Message::Retry, true)],
                ..said(Tone::Warning, window::DAEMON_NOT_STARTED.get(lang))
            }],
            Link::Refused(problem) => {
                vec![said(Tone::Warning, crate::words::refusal(lang, problem))]
            }
            // The states are the background process's: none until it
            // answered, none once it went.
            Link::Starting | Link::Up(_) => {
                let Some((account, state)) = self.current_state() else {
                    return Vec::new();
                };
                let Some(banner) = state.banner(&sidebar::said(lang, account)) else {
                    return Vec::new();
                };
                // Gestures recorded meanwhile wait here (triage.md,
                // section 4), and messages sent (writing.md, section 6).
                let line = waiting_line(
                    lang,
                    &state,
                    self.sending.queued(&account.id),
                    self.waiting(&account.id),
                );
                vec![BannerSaid {
                    tone: banner.tone,
                    title: banner.title,
                    line,
                    actions: banner
                        .actions
                        .into_iter()
                        .map(|(action, primary)| {
                            (
                                action.words(lang).to_owned(),
                                Message::Act(account.id.clone(), action),
                                primary,
                            )
                        })
                        .collect(),
                }]
            }
        }
    }
}

/// What waits here to leave once the network or the account is back:
/// "1 message et 2 gestes attendent ici et partiront…".
fn waiting_line(
    lang: owl_words::Lang,
    state: &AccountState,
    sends: u64,
    gestures: u64,
) -> Option<String> {
    use crate::triage::grouped;
    use owl_words::triage as w;
    let network = match state {
        AccountState::Offline { .. } => true,
        AccountState::SignIn(_) => false,
        _ => return None,
    };
    let (s, g) = (grouped(lang, sends), grouped(lang, gestures));
    Some(match (sends, gestures, network) {
        (0, 0, _) => return None,
        (0, _, true) => w::waiting_network(lang, g),
        (0, _, false) => w::waiting_sign_in(lang, g),
        (_, 0, true) => w::sends_waiting_network(lang, s),
        (_, 0, false) => w::sends_waiting_sign_in(lang, s),
        (_, _, true) => w::both_waiting_network(
            lang,
            w::BothWaitingNetwork {
                sends: w::sends_n(lang, s),
                gestures: w::gestures_n(lang, g),
            },
        ),
        (_, _, false) => w::both_waiting_sign_in(
            lang,
            w::BothWaitingSignIn {
                sends: w::sends_n(lang, s),
                gestures: w::gestures_n(lang, g),
            },
        ),
    })
}

/// A banner's words and actions.
pub(super) struct BannerSaid {
    pub(super) tone: Tone,
    pub(super) title: String,
    pub(super) line: Option<String>,
    /// Each button's words, what it gives, whether it is the main one.
    pub(super) actions: Vec<(String, Message, bool)>,
}

/// The header strip (the mockup's `.wh`): the owl on the account's
/// colour, saying Hocus Owl on hover, the account's name and address, the
/// search field, the state's pill, and ✕ that closes the window. It is
/// the window's frame where the desktop draws no title bar: a press on
/// its empty space moves the window (#209).
fn header<'a>(w: &'a Window, look: Look) -> Element<'a, Message> {
    let t = look.t;
    let accent = look.accent;
    // The mockup's `.logo.owl`: the 24 px owl on a 28 px tile.
    let owl = container(ui::owl(24.0))
        .center(28)
        .style(move |_| container::Style {
            background: Some(accent.acc.into()),
            border: Border::default().rounded(8.0),
            ..container::Style::default()
        });
    let owl = ui::tip_below(look, owl, owl_types::NAME);
    let account = w.current.as_ref().and_then(|id| w.rights(id));
    let mut id = row![owl].spacing(9).align_y(Alignment::Center);
    if let Some(account) = account.filter(|_| !w.narrow()) {
        id = id.push(
            ui::text(account.name.clone())
                .size(12.5)
                .font(fonts::MANROPE_BOLD)
                .color(accent.text),
        );
        if let Some(settings) = &account.settings {
            id = id.push(ui::text(settings.address.clone()).size(12.5).color(t.dim));
        }
    }
    let placeholder = w.placeholder(account);
    let mut right = row![].spacing(6).align_y(Alignment::Center);
    // Narrow, the mockup keeps the field alone with the owl.
    let narrow = w.narrow();
    if !narrow && let Some((account, state)) = w.current_state() {
        let (dot, words) = state.pill(&sidebar::said(w.lang, account));
        // Opaque, as the field and ✕: a press on them never moves the
        // window.
        right = right.push(opaque(ui::pill(look, dot, words)));
    }
    right = right.push(opaque(ui::tool(
        look,
        Icon::X,
        28.0,
        ui::hint(window::CLOSE.get(w.lang)),
        Message::Close,
    )));
    // The account at its width (cut past 340 px), the field growing to
    // 620 px, the pill at the right end. iced gives a filling child at
    // least its share: the field's 620 px are kept inside a filling
    // container.
    let strip = row![
        container(id).max_width(340),
        container(opaque(search_field(
            look,
            placeholder,
            w.search.draft(),
            account.is_some()
        )))
        .width(Length::Fill),
        right,
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let strip = container(strip)
        .height(46)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .padding(iced::Padding {
            top: 0.0,
            right: 10.0,
            bottom: 0.0,
            left: 14.0,
        });
    column![mouse_area(strip).on_press(Message::Drag), underline(look)].into()
}

/// The header's field (`.srch-in`): `/` focuses it, Enter runs it.
fn search_field<'a>(
    look: Look,
    placeholder: String,
    value: &'a str,
    enabled: bool,
) -> Element<'a, Message> {
    let t = look.t;
    let mut input = text_input(&placeholder, value)
        .id(search::field_id())
        .size(13.5)
        .font(fonts::MANROPE)
        .padding(0)
        .width(Length::Fill)
        .style(move |_, _| text_input::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            icon: t.dim,
            placeholder: t.faint,
            value: t.text,
            selection: look.accent.bg,
        });
    if enabled {
        input = input
            .on_input(|words| Message::Search(search::Msg::Input(words)))
            .on_submit(Message::Search(search::Msg::Run));
    }
    let (background, rim) = (t.seg, t.rim);
    let field = container(
        row![ui::icon(Icon::Search, 15.0, t.dim), input]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .height(34)
    .max_width(620)
    .width(Length::Fill)
    .padding([0, 10])
    .align_y(Alignment::Center)
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border::default().rounded(10.0).color(rim).width(1.0),
        ..container::Style::default()
    });
    // Its key `/` in its tip, never drawn (opening.md, section 6.4.1).
    ui::tip::hinted_below(look, field, ui::Hint::key_only("/"))
}

/// The header's bottom: its line, and over it the account's colour fading
/// out by 70 % of the width.
fn underline<'a>(look: Look) -> Element<'a, Message> {
    let line = look.accent.line;
    let fade = iced::gradient::Linear::new(iced::Degrees(90.0))
        .add_stop(0.0, line)
        .add_stop(0.7, Color { a: 0.0, ..line });
    stack![
        column![
            Space::new().width(Length::Fill).height(1),
            ui::banner::rule(look.t.div),
        ],
        container(Space::new().width(Length::Fill).height(2)).style(move |_| container::Style {
            background: Some(Background::Gradient(fade.into())),
            ..container::Style::default()
        }),
    ]
    .into()
}
