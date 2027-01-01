//! A search as the window draws it, in the list's place (the mockup's
//! `searchListHTML`): the head and its counts, the chips, the scope, then
//! the results under their day and year headers; or "Pas lancée" with the
//! query, its fault underlined, and the parser's words; under an error or
//! no result, the operators' list.

use iced::widget::{
    Space, column, container, rich_text, row, scrollable, sensor, span, stack, text as wrapped,
};
use iced::{Alignment, Border, Element, Length, Padding};
use owl_words::{Lang, search as words, triage, when};

use super::{Group, Hit, Item, Msg, Scope, Search, Shown};
use crate::fonts;
use crate::later::{self, From};
use crate::list;
use crate::theme::{Accent, Look};
use crate::ui::{self, Icon, day_header};

/// What the search's view reads besides the search.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub look: Look,
    pub lang: Lang,
    /// The window is narrow: the results fill it (section 4).
    pub fill: bool,
    /// The Plus tard picker, when open: hung under its result or the
    /// batch bar's button.
    pub picker: Option<&'a crate::later::Picker>,
    /// The desktop's reduced motion: no carry after a flick.
    pub still: bool,
}

impl Search {
    /// The search in the list's place; nothing when none is shown.
    pub fn view<'a>(&'a self, cx: Context<'a>) -> Element<'a, Msg> {
        let Some(shown) = &self.shown else {
            return Space::new().into();
        };
        let look = cx.look;
        let t = look.t;
        let mut parts: Vec<Element<'_, Msg>> = vec![head(cx, shown)];
        let body: Element<'_, Msg> = match &shown.query {
            Err(error) => {
                parts.push(fault(cx, &shown.text, error));
                parts.push(scope(cx, shown));
                help(cx)
            }
            Ok(query) => {
                if shown.done() || !shown.hits.is_empty() {
                    parts.push(
                        container(
                            ui::text(words::messages(cx.lang, shown.messages))
                                .size(12.0)
                                .font(fonts::MANROPE_BOLD)
                                .color(t.text2),
                        )
                        .padding(Padding::default().left(14.0).right(14.0).bottom(6.0))
                        .into(),
                    );
                }
                // Between the chips, "ou" and a group's brackets, in the
                // label's ink: words, not chips.
                let between = |said: String, font| -> Element<'_, Msg> {
                    ui::text(said).size(12.0).font(font).color(t.faint).into()
                };
                let chips = super::pieces(cx.lang, query)
                    .into_iter()
                    .map(|piece| match piece {
                        super::Piece::Chip(chip) => {
                            let remove = owl_words::composer::remove(cx.lang, &chip.value);
                            ui::part(
                                look,
                                chip.label,
                                chip.value,
                                chip.negated,
                                remove,
                                Msg::Remove(chip.span),
                            )
                        }
                        super::Piece::Or => between(
                            owl_words::search::chip::OR.get(cx.lang).to_owned(),
                            fonts::MANROPE_SEMIBOLD,
                        ),
                        super::Piece::Except => between(
                            owl_words::search::chip::EXCEPT.get(cx.lang).to_owned(),
                            fonts::MANROPE_SEMIBOLD,
                        ),
                        super::Piece::Open => between("(".to_owned(), fonts::MANROPE),
                        super::Piece::Close => between(")".to_owned(), fonts::MANROPE),
                    });
                parts.push(
                    container(row(chips).spacing(6).wrap().vertical_spacing(6))
                        .padding(Padding::default().left(14.0).right(14.0).bottom(8.0))
                        .into(),
                );
                parts.push(scope(cx, shown));
                if let Some(batch) = shown.batch() {
                    let picker = cx
                        .picker
                        .filter(|p| p.from == From::Batch)
                        .map(|p| p.view(look, cx.lang, &self.clock, Msg::Later));
                    parts.push(list::batch_bar(look, cx.lang, batch, picker));
                }
                if shown.hits.is_empty() && shown.done() {
                    nothing(cx, &shown.text)
                } else {
                    self.results(cx, shown)
                }
            }
        };
        parts.push(body);
        list::pane(cx.look, cx.fill, self.opened().is_some(), column(parts))
    }

    /// The results, virtualised, the group on screen kept at the top.
    fn results<'a>(&'a self, cx: Context<'a>, shown: &'a Shown) -> Element<'a, Msg> {
        let range = shown.heights.range(
            shown.offset - ui::row::HEIGHT,
            shown.height + 2.0 * ui::row::HEIGHT,
        );
        let body = ui::virtual_list(
            cx.look,
            super::scrollable_id(),
            &shown.heights,
            range,
            |i| self.item(cx, shown, i),
            |viewport| Msg::Scrolled {
                offset: viewport.absolute_offset().y,
                height: viewport.bounds().height,
            },
            cx.still,
        );
        let body = sensor(body).on_show(Msg::Resized).on_resize(Msg::Resized);
        let mut results = stack![body];
        if let Some(sticky) = self.sticky(cx, shown) {
            results = results.push(sticky);
        }
        results.into()
    }

    fn group_words(
        &self,
        cx: Context<'_>,
        shown: &Shown,
        group: Group,
    ) -> (String, Option<String>) {
        match group {
            Group::Days(days) => {
                let (title, aside) = days.words(cx.lang, self.clock.today(), None);
                (title.to_owned(), aside)
            }
            Group::Year(year) => (
                year.to_string(),
                Some(words::conversations(
                    cx.lang,
                    shown.years.get(&year).copied().unwrap_or(0),
                )),
            ),
        }
    }

    /// The group of the first item on screen, over the results' top;
    /// pushed up by the next header as it comes.
    fn sticky<'a>(&'a self, cx: Context<'_>, shown: &'a Shown) -> Option<Element<'a, Msg>> {
        if shown.offset <= 0.0 {
            return None;
        }
        let (item, room) = day_header::sticky_at(&shown.heights, &shown.groups, shown.offset)?;
        let Item::Group(group) = shown.items[item] else {
            return None;
        };
        let (title, aside) = self.group_words(cx, shown, group);
        Some(day_header::sticky(cx.look, title, aside, room))
    }

    fn item<'a>(&'a self, cx: Context<'a>, shown: &'a Shown, i: usize) -> Element<'a, Msg> {
        let height = shown.heights.height(i);
        let hit = match shown.items[i] {
            Item::Group(group) => {
                let (title, aside) = self.group_words(cx, shown, group);
                return day_header::in_list(cx.look, title, aside);
            }
            Item::Row(n) => shown.hits.get(n),
        };
        let content = match hit.and_then(|h| Some((h, shown.row(h)?))) {
            Some((hit, row)) => self.row(cx, shown, hit, row),
            None => Space::new().width(Length::Fill).height(height).into(),
        };
        // The entry said its height: the row keeps to it.
        container(content).height(height).clip(true).into()
    }

    fn row<'a>(
        &'a self,
        cx: Context<'a>,
        shown: &'a Shown,
        hit: &Hit,
        row: &'a owl_store::RowRead,
    ) -> Element<'a, Msg> {
        let lang = cx.lang;
        let time = when::short(lang, self.clock.local(row.date), self.clock.today());
        let target = shown.account(hit);
        let mut r = list::conversation_row(
            cx.look,
            lang,
            row,
            time,
            list::Shown {
                gmail: target.is_some_and(|t| t.gmail),
                ..list::Shown::default()
            },
            &self.clock,
        );
        if shown.scope == Scope::All
            && let Some(target) = target
        {
            let colour = Accent::of_colour(&target.colour, cx.look.scheme).text;
            r = r.account(target.name.clone(), colour);
        }
        if let Some(found) = shown.found(hit) {
            let name = found.name.as_deref().unwrap_or(found.mime_type.as_str());
            r = r.found(Some(words::found_in(lang, name)));
        }
        let id = hit.id();
        let open = shown.opened.as_ref().is_some_and(|(account, o)| {
            o.conversation == hit.conversation && target.is_some_and(|t| &t.id == account)
        });
        let r = r.open(open).cursor(shown.cursor == Some(id)).check(
            shown.is_checked(id),
            !shown.checked.is_empty(),
            list::check_hint(lang),
            Msg::Check {
                hit: id,
                range: false,
            },
        );
        let r = list::with_actions(
            lang,
            r,
            row,
            |act| Msg::Act(act, Some(id)),
            Msg::Later(later::Msg::Open(From::Hit(id))),
            target.map_or(crate::triage::Offers::ALL, |t| t.offers),
        )
        .on_press(Msg::Press(id));
        match cx.picker.filter(|p| p.from == From::Hit(id)) {
            Some(picker) => ui::anchored(
                r,
                Some(picker.view(cx.look, lang, &self.clock, Msg::Later)),
                Msg::Later(later::Msg::Close),
            )
            .into(),
            None => r.into(),
        }
    }
}

/// The head (`.lhead`): the count and where, or "Pas lancée"; "Effacer".
fn head<'a>(cx: Context<'_>, shown: &Shown) -> Element<'a, Msg> {
    let lang = cx.lang;
    let t = cx.look.t;
    let title = match &shown.query {
        Err(_) => words::NOT_RUN.get(lang).to_owned(),
        Ok(_) if shown.done() || !shown.hits.is_empty() => {
            words::conversations(lang, shown.hits.len() as u64)
        }
        Ok(_) => String::new(),
    };
    let place = match &shown.scope {
        Scope::All => words::EVERYWHERE.get(lang).to_owned(),
        Scope::Account(id) => shown
            .options
            .iter()
            .find(|(o, _)| o == id)
            .map(|(_, name)| name.clone())
            .unwrap_or_default(),
    };
    let line = row![
        ui::text(title)
            .size(16.0)
            .font(fonts::MANROPE_EXTRABOLD)
            .color(t.text),
        ui::text(place)
            .size(12.0)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(t.faint),
        Space::new().width(Length::Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut line = line;
    if !shown.hits.is_empty() {
        let all = shown.all_checked();
        if all && shown.over_most() {
            line = line.push(ui::text(triage::NEWEST.get(lang)).size(12.0).color(t.faint));
        }
        let said = if all {
            triage::UNCHECK_ALL
        } else {
            triage::CHECK_ALL
        };
        line = line.push(ui::check_all(cx.look, said.get(lang), all, Msg::CheckAll));
    }
    let line = line.push(
        ui::button(cx.look, words::CLEAR.get(lang))
            .ghost()
            .small()
            .icon(Icon::X)
            .tip_key(crate::shortcut::escape(lang))
            .on_press(Msg::Clear),
    );
    container(line)
        .padding(Padding {
            top: 10.0,
            right: 12.0,
            bottom: 8.0,
            left: 12.0,
        })
        .into()
}

/// The scope (`Seg`): the accounts, the one shown first, and "Tous les
/// comptes".
fn scope<'a>(cx: Context<'_>, shown: &Shown) -> Element<'a, Msg> {
    let mut options: Vec<(String, Scope)> = shown
        .options
        .iter()
        .map(|(id, name)| (name.clone(), Scope::Account(id.clone())))
        .collect();
    options.push((words::ALL_ACCOUNTS.get(cx.lang).to_owned(), Scope::All));
    container(ui::seg(cx.look, options, &shown.scope, Msg::Scope))
        .padding(Padding::default().left(14.0).right(14.0).bottom(8.0))
        .into()
}

/// A refused query (`.qerr`): the query, its faulty span underlined in the
/// warning's colour, and the parser's words.
fn fault<'a>(cx: Context<'_>, text: &str, error: &owl_query::Error) -> Element<'a, Msg> {
    let t = cx.look.t;
    let start = floor(text, error.span.start);
    let end = floor(text, error.span.end).max(start);
    // An empty span (nothing typed after `before:`) underlines a space.
    let faulty = match &text[start..end] {
        "" => " ".to_owned(),
        s => s.to_owned(),
    };
    let query = rich_text::<(), _, _, _>([
        span(text[..start].to_owned()),
        span(faulty)
            .underline(true)
            .color(t.stuck_t)
            .font(fonts::MANROPE_EXTRABOLD),
        span(text[end..].to_owned()),
    ])
    .size(13.0)
    .font(fonts::MANROPE_SEMIBOLD)
    .color(t.text2);
    let soft = t.soft;
    let code = container(query)
        .padding([2, 6])
        .style(move |_| container::Style {
            background: Some(soft.into()),
            border: Border::default().rounded(5.0),
            ..container::Style::default()
        });
    let said = wrapped(error.problem.words(cx.lang))
        .size(13.0)
        .line_height(1.45)
        .color(t.text);
    let background = t.stuck_bg;
    container(
        container(column![code, said].spacing(6))
            .padding([10, 12])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(background.into()),
                border: Border::default().rounded(10.0),
                ..container::Style::default()
            }),
    )
    .padding(Padding {
        top: 6.0,
        right: 14.0,
        bottom: 10.0,
        left: 14.0,
    })
    .into()
}

/// The byte at or before `at` that starts a character.
fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// No result (`.empty`), then the operators' list.
fn nothing<'a>(cx: Context<'_>, text: &str) -> Element<'a, Msg> {
    let said = ui::empty(cx.look, words::nothing(cx.lang, text));
    scrollable(column![said, operators(cx)])
        .height(Length::Fill)
        .into()
}

/// The operators' list alone, under an error.
fn help<'a>(cx: Context<'_>) -> Element<'a, Msg> {
    scrollable(operators(cx)).height(Length::Fill).into()
}

/// The operators' list (`.qhelp`): how filters and dates are written, what
/// each form does, where the trash and spam are.
fn operators<'a>(cx: Context<'_>) -> Element<'a, Msg> {
    use words::operators as op;
    let lang = cx.lang;
    let t = cx.look.t;
    let line = |words: &'static str| wrapped(words).size(12.5).line_height(1.7).color(t.faint);
    let forms = [
        (op::PHRASE, op::PHRASE_DOES),
        (op::PREFIX, op::PREFIX_DOES),
        (op::EXCEPT, op::EXCEPT_DOES),
        (op::EITHER, op::EITHER_DOES),
        (op::GROUP, op::GROUP_DOES),
        (op::PEOPLE, op::PEOPLE_DOES),
        (op::ATTACHMENT, op::ATTACHMENT_DOES),
        (op::UNREAD, op::UNREAD_DOES),
        (op::PLACE, op::PLACE_DOES),
        (op::DATES, op::DATES_DOES),
        (op::AGES, op::AGES_DOES),
    ]
    .into_iter()
    .map(|(form, does)| {
        row![
            container(
                ui::text(form.get(lang))
                    .size(12.5)
                    .line_height(1.55)
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text2),
            )
            .width(OPERATOR),
            wrapped(does.get(lang))
                .size(12.5)
                .line_height(1.55)
                .color(t.faint),
        ]
        .spacing(12)
        .into()
    });
    container(
        column![
            line(words::FILTERS.get(lang)),
            container(column(forms).spacing(2)).padding([6, 0]),
            line(words::BINS.get(lang)),
        ]
        .width(Length::Fill),
    )
    .padding([10, 16])
    .into()
}

/// The operators' column: the widest form, bold, at 12.5 px.
const OPERATOR: f32 = 182.0;
