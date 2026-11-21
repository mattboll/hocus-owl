//! Spike 2: the composer in iced's stock `text_editor`.
//!
//! - Ghost text: after "Bonjour" (or "Salut", "Bonsoir") at the end of the
//!   text, the recipient's first name shows in grey; Tab accepts it,
//!   Escape refuses it. Drawn as a `rich_text` laid over the editor with
//!   the same font, size, line height, padding and wrapping: the text in
//!   transparent ink, the suggestion in grey after it.
//! - F12 prints the text (for the xdotool checks).
//! - `SPIKE_BENCH=1`: a 5,000-word draft, then typing, moving and
//!   scrolling timings; one JSON line; quits.
//! - `SPIKE_TEXT=...`: start with this text (for screenshots).

use std::time::{Duration, Instant};

use hocus_owl_spike_ui::{flag, ms, rss_mb, started, stats};
use iced::widget::text_editor::{self, Action, Binding, Content, Edit, Motion};
use iced::widget::{column, container, rich_text, span, stack, text, text_editor as editor_widget};
use iced::{Color, Element, Length, Subscription, Task, Theme, keyboard, window};

const SIZE: f32 = 17.0;
const LINE: f32 = 1.5;
const PAD: f32 = 16.0;
const FIRST_NAME: &str = "Gérard";

#[derive(Debug, Clone)]
enum Message {
    Edit(Action),
    Accept,
    Refuse,
    Dump,
    Frame(Instant),
}

enum Phase {
    Warmup(u32),
    Type(u32),
    Ghost(u32),
    Move(u32),
    Scroll(u32),
    Done,
}

struct State {
    content: Content,
    ghost: String,
    refused: Option<String>,
    bench: bool,
    phase: Phase,
    first_frame: Option<Duration>,
    last_frame: Option<Instant>,
    issued: Option<Instant>,
    load_ms: f64,
    typing: Vec<Duration>,
    with_ghost: Vec<Duration>,
    moving: Vec<Duration>,
    scrolling: Vec<Duration>,
    ghost_ok: bool,
    accept_ok: bool,
}

/// The suggestion for this text, if the cursor is at its end.
fn ghost_for(content: &Content) -> String {
    let t = content.text();
    let last = t.rsplit('\n').next().unwrap_or("");
    let c = content.cursor();
    let at_end = c.selection.is_none()
        && c.position.line + 1 == content.line_count()
        && (c.position.column == last.chars().count() || c.position.column == last.len());
    if !at_end {
        return String::new();
    }
    let l = last.to_lowercase();
    if ["bonjour", "salut", "bonsoir"].contains(&l.trim_end()) && !l.ends_with(' ') {
        format!(" {FIRST_NAME},")
    } else if l.ends_with("bien à") {
        " vous,\nAlex".into()
    } else {
        String::new()
    }
}

fn refresh(s: &mut State) {
    let t = s.content.text();
    s.ghost = if s.refused.as_deref() == Some(t.as_str()) { String::new() } else { ghost_for(&s.content) };
}

fn boot() -> (State, Task<Message>) {
    let start = std::env::var("SPIKE_TEXT").unwrap_or_default();
    let mut s = State {
        content: Content::with_text(&start),
        ghost: String::new(),
        refused: None,
        bench: flag("SPIKE_BENCH"),
        phase: Phase::Warmup(0),
        first_frame: None,
        last_frame: None,
        issued: None,
        load_ms: 0.0,
        typing: vec![],
        with_ghost: vec![],
        moving: vec![],
        scrolling: vec![],
        ghost_ok: false,
        accept_ok: false,
    };
    s.content.perform(Action::Move(Motion::DocumentEnd));
    refresh(&mut s);
    (s, iced::widget::operation::focus(iced::widget::Id::new("editor")))
}

fn words(n: usize) -> String {
    const W: &[&str] = &[
        "le", "projet", "avance", "bien", "cette", "semaine", "nous", "avons", "livré", "l'export",
        "des", "devis", "et", "la", "recette", "commence", "lundi", "été", "réunion", "œuvre",
    ];
    let mut out = String::new();
    for i in 0..n {
        out.push_str(W[(i * 7 + i / 3) % W.len()]);
        out.push(if i % 120 == 119 { '\n' } else { ' ' });
    }
    out
}

fn update(s: &mut State, m: Message) -> Task<Message> {
    match m {
        Message::Edit(a) => {
            s.content.perform(a);
            refresh(s);
        }
        Message::Accept => {
            let g = std::mem::take(&mut s.ghost);
            s.content.perform(Action::Edit(Edit::Paste(g.into())));
            refresh(s);
        }
        Message::Refuse => {
            s.refused = Some(s.content.text());
            s.ghost.clear();
        }
        Message::Dump => println!("TEXT: {:?}", s.content.text()),
        Message::Frame(at) => return frame(s, at),
    }
    Task::none()
}

fn frame(s: &mut State, at: Instant) -> Task<Message> {
    if s.first_frame.is_none() {
        s.first_frame = Some(at.duration_since(started()));
    }
    let dt = s.last_frame.map(|l| at.duration_since(l));
    s.last_frame = Some(at);
    // Each frame of these phases carries one change (a keystroke, a move,
    // a scroll): the interval between frames drawn back to back is what one
    // change costs (update + view + layout + draw). Frame events reach the
    // program through a channel, so "event time minus key time" is not a
    // usable latency here.
    let lat = dt;
    s.issued = None;
    if !s.bench {
        return Task::none();
    }
    match s.phase {
        Phase::Warmup(n) if n < 30 => s.phase = Phase::Warmup(n + 1),
        Phase::Warmup(_) => {
            let t = Instant::now();
            s.content = Content::with_text(&words(5_000));
            s.content.perform(Action::Move(Motion::DocumentEnd));
            s.content.perform(Action::Edit(Edit::Enter));
            s.load_ms = ms(t.elapsed());
            refresh(s);
            s.phase = Phase::Type(0);
        }
        Phase::Type(n) => {
            if let Some(l) = lat {
                s.typing.push(l);
            }
            if n >= 300 {
                // Then the ghost: "Bonjour" on a new line.
                for c in "\nBonjour".chars() {
                    s.content.perform(Action::Edit(if c == '\n' { Edit::Enter } else { Edit::Insert(c) }));
                }
                refresh(s);
                s.ghost_ok = s.ghost == format!(" {FIRST_NAME},");
                s.phase = Phase::Ghost(0);
            } else {
                s.phase = Phase::Type(n + 1);
                let c = "Merci pour votre retour, nous revenons vers vous ".chars().nth(n as usize % 49).unwrap();
                s.content.perform(Action::Edit(Edit::Insert(c)));
                refresh(s);
                s.issued = Some(Instant::now());
            }
        }
        Phase::Ghost(n) => {
            // Frames while the grey suggestion shows over 5,000 words.
            if let Some(dt) = dt
                && n > 0
            {
                s.with_ghost.push(dt);
            }
            if n >= 60 {
                let g = std::mem::take(&mut s.ghost);
                s.content.perform(Action::Edit(Edit::Paste(g.into())));
                refresh(s);
                s.accept_ok = s.content.text().ends_with(&format!("Bonjour {FIRST_NAME},"));
                s.phase = Phase::Move(0);
            } else {
                s.phase = Phase::Ghost(n + 1);
            }
        }
        Phase::Move(n) => {
            if let Some(l) = lat {
                s.moving.push(l);
            }
            if n >= 60 {
                s.phase = Phase::Scroll(0);
            } else {
                s.phase = Phase::Move(n + 1);
                s.content.perform(Action::Move(if n % 2 == 0 { Motion::DocumentStart } else { Motion::DocumentEnd }));
                refresh(s);
                s.issued = Some(Instant::now());
            }
        }
        Phase::Scroll(n) => {
            if let Some(l) = lat {
                s.scrolling.push(l);
            }
            if n >= 200 {
                s.phase = Phase::Done;
                report(s);
                return iced::exit();
            }
            s.phase = Phase::Scroll(n + 1);
            s.content.perform(Action::Scroll { lines: if n < 100 { -3 } else { 3 } });
            s.issued = Some(Instant::now());
        }
        Phase::Done => {}
    }
    Task::none()
}

fn report(s: &State) {
    let f = |v: &Vec<Duration>| {
        let (a, b, c) = stats(v.clone());
        format!("{{\"p50\":{a:.2},\"p99\":{b:.2},\"max\":{c:.2}}}")
    };
    println!(
        "{{\"backend\":\"{}\",\"first_frame_ms\":{:.0},\"load_5000_words_ms\":{:.1},\"rss_mb\":{:.0},\"typing_ms\":{},\"frames_with_ghost_ms\":{},\"move_start_end_ms\":{},\"scroll_ms\":{},\"ghost_shown\":{},\"tab_accepts\":{},\"undo\":\"none in iced 0.14 text_editor\"}}",
        std::env::var("ICED_BACKEND").unwrap_or_else(|_| "default".into()),
        ms(s.first_frame.unwrap_or_default()),
        s.load_ms,
        rss_mb(),
        f(&s.typing),
        f(&s.with_ghost),
        f(&s.moving),
        f(&s.scrolling),
        s.ghost_ok,
        s.accept_ok
    );
}

fn view(s: &State) -> Element<'_, Message> {
    let has_ghost = !s.ghost.is_empty();
    let editor = editor_widget(&s.content)
        .id(iced::widget::Id::new("editor"))
        .size(SIZE)
        .line_height(LINE)
        .padding(PAD)
        .height(Length::Fill)
        .on_action(Message::Edit)
        .key_binding(move |kp: text_editor::KeyPress| {
            use keyboard::key::Named;
            match kp.key.as_ref() {
                keyboard::Key::Named(Named::Tab) if has_ghost => Some(Binding::Custom(Message::Accept)),
                keyboard::Key::Named(Named::Escape) if has_ghost => Some(Binding::Custom(Message::Refuse)),
                keyboard::Key::Named(Named::F12) => Some(Binding::Custom(Message::Dump)),
                _ => Binding::from_key_press(kp),
            }
        });
    // The overlay is always there, empty without a suggestion: changing
    // the tree's shape (editor alone, editor in a stack) would drop the
    // editor's state, its focus with it (seen in this spike).
    let ghost_text = if has_ghost { s.content.text() } else { String::new() };
    let overlay = container(
        rich_text![
            span::<(), _>(ghost_text).color(Color::TRANSPARENT),
            span::<(), _>(s.ghost.as_str()).color(Color::from_rgb(0.5, 0.54, 0.62)),
        ]
        .size(SIZE)
        .line_height(LINE)
        .width(Length::Fill),
    )
    .padding(PAD)
    .width(Length::Fill);
    let body: Element<'_, Message> = stack![editor, overlay].into();
    container(
        column![
            text("Nouveau message · Travail").size(20),
            text("À : Gérard Lenoir    Objet : Re: Devis pour la refonte du portail client").size(13),
            body,
            text(if has_ghost { "Tab : accepter · Échap : refuser" } else { "Écris « Bonjour », puis Tab" }).size(12),
        ]
        .spacing(10),
    )
    .padding(24)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn subscription(s: &State) -> Subscription<Message> {
    if s.bench || s.first_frame.is_none() {
        window::frames().map(Message::Frame)
    } else {
        Subscription::none()
    }
}

fn main() -> iced::Result {
    started();
    iced::application(boot, update, view)
        .title("hocus-owl spike 2")
        .subscription(subscription)
        .theme(|_: &State| Theme::Dark)
        .window_size((1200.0, 900.0))
        .run()
}
