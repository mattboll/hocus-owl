//! Spike 1 (and the list of spike 3): 50,000 conversations in iced.
//!
//! - `SPIKE_N`: how many conversations (50,000).
//! - `SPIKE_NAIVE=1`: every row in one column (no virtualisation), to show
//!   why the list must be virtualised.
//! - `SPIKE_BENCH=1`: measures by itself (first paint, memory, scrolling,
//!   j/k) and prints one JSON line, then quits.
//! - `SPIKE_A11Y=1`: describes the list and a reader to AT-SPI (spike 3).
//!
//! Frame times are the interval between redraws when the loop draws back
//! to back (`window::frames`): with no vsync (Xvfb) that is the cost of
//! update + view + layout + draw.

use std::time::{Duration, Instant};

use hocus_owl_spike_ui::{a11y, data, flag, ms, rss_mb, started, stats};
use iced::widget::{
    Space, column, container, row, scrollable, scrollable::Viewport, text, Id,
};
use iced::{
    Border, Color, Element, Font, Length, Subscription, Task, Theme, keyboard, window,
};

const ROW_H: f32 = 64.0;
const LIST_W: f32 = 560.0;
const LIST: &str = "list";

#[derive(Debug, Clone)]
enum Message {
    Frame(Instant),
    Scrolled(Viewport),
    Key(keyboard::Event),
}

#[derive(PartialEq)]
enum Phase {
    Warmup(u32),
    Scroll(u32),
    Jk(u32),
    Done,
}

struct State {
    convs: Vec<data::Conv>,
    offset: f32,
    height: f32,
    selected: usize,
    naive: bool,
    bench: bool,
    phase: Phase,
    first_frame: Option<Duration>,
    frames: u32,
    data_ms: f64,
    rss_after_load: f64,
    last_frame: Option<Instant>,
    frame_times: Vec<Duration>,
    jk_issued: Option<Instant>,
    jk: Vec<Duration>,
    bridge: Option<a11y::Bridge>,
}

fn boot() -> (State, Task<Message>) {
    let t = Instant::now();
    let n = std::env::var("SPIKE_N").ok().and_then(|s| s.parse().ok()).unwrap_or(50_000);
    let convs = data::generate(n);
    let data_ms = ms(t.elapsed());
    let mut s = State {
        convs,
        offset: 0.0,
        height: 1000.0,
        selected: 0,
        naive: flag("SPIKE_NAIVE"),
        bench: flag("SPIKE_BENCH"),
        phase: Phase::Warmup(0),
        first_frame: None,
        frames: 0,
        data_ms,
        rss_after_load: 0.0,
        last_frame: None,
        frame_times: Vec::new(),
        jk_issued: None,
        jk: Vec::new(),
        bridge: None,
    };
    if flag("SPIKE_A11Y") {
        s.bridge = Some(a11y::Bridge::new(a11y_view(&s, false)));
    }
    (s, Task::none())
}

fn visible(s: &State) -> std::ops::Range<usize> {
    let first = (s.offset / ROW_H).floor().max(0.0) as usize;
    let count = (s.height / ROW_H).ceil() as usize + 2;
    first.min(s.convs.len())..(first + count).min(s.convs.len())
}

fn a11y_view(s: &State, focus_link: bool) -> a11y::View {
    let r = visible(s);
    a11y::View {
        rows: r
            .clone()
            .map(|i| (i, a11y::row_label(&s.convs[i]), (i as f32 * ROW_H - s.offset) as f64))
            .collect(),
        selected: s.selected,
        total: s.convs.len(),
        focus_link,
        row_height: ROW_H as f64,
        list_width: LIST_W as f64,
    }
}

/// Moves the selection, scrolling so that it stays in view.
fn select(s: &mut State, to: usize) -> Task<Message> {
    s.selected = to.min(s.convs.len().saturating_sub(1));
    let top = s.selected as f32 * ROW_H;
    let task = if top < s.offset {
        iced::widget::operation::scroll_to(Id::new(LIST), iced::widget::operation::AbsoluteOffset { x: None, y: Some(top) })
    } else if top + ROW_H > s.offset + s.height {
        iced::widget::operation::scroll_to(
            Id::new(LIST),
            iced::widget::operation::AbsoluteOffset { x: None, y: Some(top + ROW_H - s.height) },
        )
    } else {
        Task::none()
    };
    if s.bridge.is_some() {
        let v = a11y_view(s, false);
        s.bridge.as_mut().unwrap().show(v);
    }
    task
}

fn update(s: &mut State, m: Message) -> Task<Message> {
    match m {
        Message::Scrolled(v) => {
            s.offset = v.absolute_offset().y;
            s.height = v.bounds().height;
            if s.bridge.is_some() {
                let v = a11y_view(s, false);
                s.bridge.as_mut().unwrap().show(v);
            }
            Task::none()
        }
        Message::Key(keyboard::Event::KeyPressed { key, .. }) => match key.as_ref() {
            keyboard::Key::Character("j") => select(s, s.selected + 1),
            keyboard::Key::Character("k") => select(s, s.selected.saturating_sub(1)),
            keyboard::Key::Character("l") => {
                // Spike 3: the reader's link takes the focus.
                if s.bridge.is_some() {
                    let v = a11y_view(s, true);
                    s.bridge.as_mut().unwrap().show(v);
                }
                Task::none()
            }
            keyboard::Key::Character("q") => iced::exit(),
            _ => Task::none(),
        },
        Message::Key(_) => Task::none(),
        Message::Frame(at) => frame(s, at),
    }
}

fn frame(s: &mut State, at: Instant) -> Task<Message> {
    // The first frame's event comes before it is drawn; by the third, the
    // first picture is on screen: that is "first paint".
    s.frames += 1;
    if s.frames == 3 {
        s.first_frame = Some(at.duration_since(started()));
        eprintln!("first paint after {:.0} ms", ms(s.first_frame.unwrap()));
    }
    let dt = s.last_frame.map(|l| at.duration_since(l));
    s.last_frame = Some(at);
    if !s.bench {
        return Task::none();
    }
    match s.phase {
        Phase::Warmup(n) => {
            if n == 60 {
                s.rss_after_load = rss_mb();
                s.phase = Phase::Scroll(0);
            } else {
                s.phase = Phase::Warmup(n + 1);
            }
            Task::none()
        }
        Phase::Scroll(n) => {
            if let Some(dt) = dt
                && n > 0
            {
                s.frame_times.push(dt);
            }
            let limit = if s.naive { 30 } else { 600 };
            if n >= limit {
                s.phase = Phase::Jk(0);
                return iced::widget::operation::scroll_to(
                    Id::new(LIST),
                    iced::widget::operation::AbsoluteOffset { x: None, y: Some(0.0) },
                );
            }
            s.phase = Phase::Scroll(n + 1);
            // About a fast flick: 97 px a frame, 1.5 rows.
            iced::widget::operation::scroll_to(
                Id::new(LIST),
                iced::widget::operation::AbsoluteOffset { x: None, y: Some((n + 1) as f32 * 97.0) },
            )
        }
        Phase::Jk(n) => {
            // One j per frame: the interval between frames is what a j
            // costs (frame events arrive through a channel, so "event time
            // minus key time" is not usable).
            if let Some(dt) = dt
                && n > 0
            {
                s.jk.push(dt);
            }
            let limit = if s.naive { 10 } else { 300 };
            if n >= limit {
                s.phase = Phase::Done;
                report(s);
                return iced::exit();
            }
            s.phase = Phase::Jk(n + 1);
            s.jk_issued = Some(Instant::now());
            select(s, s.selected + 1)
        }
        Phase::Done => Task::none(),
    }
}

fn report(s: &State) {
    let (f50, f99, fmax) = stats(s.frame_times.clone());
    let (j50, j99, jmax) = stats(s.jk.clone());
    println!(
        "{{\"n\":{},\"naive\":{},\"backend\":\"{}\",\"data_ms\":{:.0},\"first_paint_ms\":{:.0},\"rss_mb\":{:.0},\"frame_p50_ms\":{:.2},\"frame_p99_ms\":{:.2},\"frame_max_ms\":{:.2},\"jk_p50_ms\":{:.2},\"jk_p99_ms\":{:.2},\"jk_max_ms\":{:.2}}}",
        s.convs.len(),
        s.naive,
        std::env::var("ICED_BACKEND").unwrap_or_else(|_| "default".into()),
        s.data_ms,
        ms(s.first_frame.unwrap_or_default()),
        s.rss_after_load,
        f50,
        f99,
        fmax,
        j50,
        j99,
        jmax
    );
}

fn rgb(c: (u8, u8, u8)) -> Color {
    Color::from_rgb8(c.0, c.1, c.2)
}

const BG: Color = Color::from_rgb(0.086, 0.106, 0.176);
const CARD: Color = Color::from_rgb(0.118, 0.141, 0.220);
const TEXT: Color = Color::from_rgb(0.914, 0.925, 0.961);
const DIM: Color = Color::from_rgb(0.62, 0.66, 0.76);
const RED: Color = Color::from_rgb(0.937, 0.333, 0.333);
const BLUE: Color = Color::from_rgb(0.561, 0.702, 1.0);

fn dot(c: Color, size: f32) -> Element<'static, Message> {
    container(Space::new().width(size).height(size))
        .style(move |_| container::Style {
            background: Some(c.into()),
            border: Border { radius: (size / 2.0).into(), ..Border::default() },
            ..container::Style::default()
        })
        .into()
}

fn row_view(c: &data::Conv, selected: bool) -> Element<'_, Message> {
    let bold = Font { weight: iced::font::Weight::Bold, ..Font::DEFAULT };
    let avatar = container(text(c.initials.as_str()).size(12).color(Color::from_rgb8(0x0B, 0x0F, 0x17)))
        .center(34)
        .style({
            let bg = rgb(c.color);
            let radius = if c.fold.is_some() { 8.0 } else { 17.0 };
            move |_| container::Style {
                background: Some(bg.into()),
                border: Border { radius: radius.into(), ..Border::default() },
                ..container::Style::default()
            }
        });
    let mut top = row![text(c.sender.as_str()).size(14).font(bold).color(TEXT)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    if let Some(n) = c.fold {
        top = top.push(text(n.to_string()).size(12).color(DIM));
    } else if c.count > 1 {
        top = top.push(text(c.count.to_string()).size(12).color(DIM));
    }
    top = top.push(Space::new().width(Length::Fill));
    if c.important {
        top = top.push(dot(RED, 8.0));
    }
    top = top.push(text(c.time.as_str()).size(12).color(DIM));
    let line = if c.snippet.is_empty() {
        format!("{}", c.subject)
    } else {
        format!("{} — {}", c.subject, c.snippet)
    };
    let second = text(line)
        .size(13)
        .color(if c.unread { TEXT } else { DIM })
        .wrapping(iced::widget::text::Wrapping::None);
    let unread: Element<'_, Message> = if c.unread { dot(BLUE, 7.0) } else { Space::new().width(7).into() };
    container(
        row![unread, avatar, column![top, container(second).clip(true)].spacing(3)]
            .spacing(10)
            .align_y(iced::Alignment::Center),
    )
    .padding([8, 12])
    .height(ROW_H)
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: selected.then(|| CARD.into()),
        border: Border { radius: 10.0.into(), ..Border::default() },
        ..container::Style::default()
    })
    .into()
}

fn view(s: &State) -> Element<'_, Message> {
    let list: Element<'_, Message> = if s.naive {
        column(s.convs.iter().enumerate().map(|(i, c)| row_view(c, i == s.selected))).into()
    } else {
        let r = visible(s);
        let above = r.start as f32 * ROW_H;
        let below = (s.convs.len() - r.end) as f32 * ROW_H;
        column![
            Space::new().height(above),
            column(r.map(|i| row_view(&s.convs[i], i == s.selected))),
            Space::new().height(below)
        ]
        .into()
    };
    let list = scrollable(list).id(Id::new(LIST)).on_scroll(Message::Scrolled).height(Length::Fill);
    let reader = container(
        column![
            text("Re: Devis pour la refonte du portail client").size(26).color(TEXT),
            text("Gérard Lenoir · à toi · 8:31").size(13).color(DIM),
            text("Merci pour la v2, elle nous convient sur le fond. Deux questions avant de signer : le délai de huit semaines tient-il si nous validons les maquettes avant le 15 décembre ?").size(16).color(TEXT),
        ]
        .spacing(12)
        .max_width(680),
    )
    .padding(32)
    .width(Length::Fill)
    .height(Length::Fill);
    container(row![container(list).width(LIST_W).padding(8), reader])
        .style(|_| container::Style { background: Some(BG.into()), ..container::Style::default() })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn subscription(s: &State) -> Subscription<Message> {
    let keys = keyboard::listen().map(Message::Key);
    // Frames: always while measuring; otherwise only until the first one.
    if s.bench || s.first_frame.is_none() {
        Subscription::batch([keys, window::frames().map(Message::Frame)])
    } else {
        keys
    }
}

fn main() -> iced::Result {
    started();
    iced::application(boot, update, view)
        .title("hocus-owl spike 1")
        .subscription(subscription)
        .theme(|_: &State| Theme::Dark)
        .window_size((1600.0, 1000.0))
        .run()
}
