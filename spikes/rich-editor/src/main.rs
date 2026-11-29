//! Spike for #104 (richer-writing.md 4.2): iced 0.14's `text_editor` with
//! the formats kept beside the text, drawn by its highlighter, and the
//! underline drawn by a canvas over the editor from a second layout.
//!
//! - default: a short formatted text (`SPIKE_SIZE`, `SPIKE_THEME=light`).
//!   F2: caret after "Gras"; F12: prints the first lines and their runs;
//!   Ctrl+B / Ctrl+U: bold / underline on the selection (or what is typed
//!   next); Ctrl+V: reads the clipboard's text/html with arboard, prints
//!   it, pastes its text.
//! - `SPIKE_BENCH=1`: 2,000 lines with 500 runs, then a keystroke a frame
//!   near the top, near the bottom, and Ctrl+B toggled on a word; prints one
//!   JSON line. `SPIKE_PLAIN=1`: the same without highlighter nor overlay.
//! - `SPIKE_A11Y=1`: the editor described to AT-SPI (AccessKit).
mod a11y;
mod hl;
mod model;
mod under;

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::text::Wrapping;
use iced::keyboard::{Key, key::Named};
use iced::widget::text_editor::{Action, Binding, Content, Cursor, Edit, KeyPress, Position};
use iced::widget::{canvas, column, container, scrollable, stack, text, text_editor};
use iced::{Element, Length, Point, Rectangle, Renderer, Size, Subscription, Task, Theme, mouse, window};

use model::{Formats, Kind, Marks, Pos};

const PAD: f32 = 12.0;
const SCROLL: &str = "body";

#[derive(Debug, Clone)]
enum Message {
    Edit(Action),
    Frame(Instant),
    Dump,
    Jump,
    Bold,
    Underline,
    PasteRich,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Warmup(u32),
    Top(u32),
    Bottom(u32),
    Bold(u32),
    Done,
}

struct Bench {
    phase: Phase,
    load_ms: f64,
    top: Vec<Duration>,
    bottom: Vec<Duration>,
    bold: Vec<Duration>,
    under_top: usize,
}

struct State {
    content: Content,
    formats: Arc<Formats>,
    under: RefCell<under::Under>,
    cache: canvas::Cache,
    size: f32,
    dark: bool,
    plain: bool,
    pending: Option<Marks>,
    bench: Option<Bench>,
    a11y: Option<a11y::Bridge>,
    edit_times: Vec<Duration>,
    last: Option<Instant>,
}

fn flag(k: &str) -> bool {
    std::env::var(k).is_ok_and(|v| v == "1")
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn stats(mut v: Vec<Duration>) -> String {
    if v.is_empty() {
        return "null".into();
    }
    v.sort();
    let at = |q: f64| ms(v[((v.len() as f64 - 1.0) * q).round() as usize]);
    format!("{{\"n\":{},\"p50\":{:.2},\"p99\":{:.2},\"max\":{:.2}}}", v.len(), at(0.5), at(0.99), ms(*v.last().unwrap()))
}

fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|k| k.parse::<f64>().ok())
        .map_or(0.0, |k| k / 1024.0)
}

fn mark(f: &mut Formats, lines: &[String], i: usize, needle: &str, m: Marks) {
    let at = lines[i].find(needle).expect("needle");
    let runs = &mut f.lines[i].runs;
    model::set_marks(runs, at..at + needle.len(), |old| Marks {
        bold: old.bold || m.bold,
        italic: old.italic || m.italic,
        underline: old.underline || m.underline,
        color: m.color.or(old.color),
        link: old.link || m.link,
    });
}

const B: Marks = Marks { bold: true, italic: false, underline: false, color: None, link: false };
const I: Marks = Marks { italic: true, ..Marks { bold: false, italic: false, underline: false, color: None, link: false } };
const U: Marks = Marks { underline: true, bold: false, italic: false, color: None, link: false };
const L: Marks = Marks { link: true, bold: false, italic: false, underline: false, color: None };

fn demo() -> (String, Formats) {
    let lines: Vec<String> = [
        "Gras puis la suite",
        "Bonjour Gérard, voici le devis souligné et une phrase soulignée assez longue pour passer à la ligne suivante dans l'éditeur, avec des accents : été, œuvre, Noël, ça.",
        "Emoji 🎉 souligné 👍🏽 ici, et un lien vers le devis signé.",
        "En rouge, en orange, en vert, en bleu, en violet, soulignés aussi.",
        "Italique souligné, gras souligné, gras italique, jgpqy souligné.",
        "• Premier point de la liste",
        "• Deuxième point",
        "1. Un élément numéroté",
        "> Une citation de l'autre mail",
        "Fin.",
    ]
    .map(String::from)
    .to_vec();
    let kinds = vec![
        Kind::Para, Kind::Para, Kind::Para, Kind::Para, Kind::Para, Kind::Bullet, Kind::Bullet, Kind::Numbered, Kind::Quote, Kind::Para,
    ];
    let mut f = Formats::new(kinds);
    mark(&mut f, &lines, 0, "Gras", B);
    mark(&mut f, &lines, 1, "le devis souligné et une phrase soulignée assez longue pour passer à la ligne suivante dans l'éditeur, avec des accents : été, œuvre, Noël", U);
    mark(&mut f, &lines, 2, "🎉 souligné 👍🏽", U);
    mark(&mut f, &lines, 2, "le devis signé", L);
    for (k, w) in ["rouge", "orange", "vert", "bleu", "violet"].iter().enumerate() {
        mark(&mut f, &lines, 3, w, Marks { underline: true, color: Some(k as u8), ..Marks::default() });
    }
    mark(&mut f, &lines, 4, "Italique souligné", Marks { italic: true, underline: true, ..Marks::default() });
    mark(&mut f, &lines, 4, "gras souligné", Marks { bold: true, underline: true, ..Marks::default() });
    mark(&mut f, &lines, 4, "gras italique", Marks { bold: true, italic: true, ..Marks::default() });
    mark(&mut f, &lines, 4, "jgpqy souligné", U);
    (lines.join("\n"), f)
}

const WORDS: &[&str] = &[
    "Merci", "pour", "votre", "retour", "nous", "revenons", "vers", "vous", "rapidement", "été", "œuvre", "déjà", "Noël", "ça", "très",
    "bientôt", "devis", "réunion", "prochaine", "semaine", "à", "propos", "du", "projet", "client", "portail",
];

/// 2,000 lines, about one in three wrapped, 500 runs (one every 4 lines).
fn bench_doc() -> (String, Formats) {
    let mut seed = 0x5eed_u64;
    let mut lines = Vec::new();
    let mut kinds = Vec::new();
    for i in 0..2000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let n = 4 + (seed >> 33) % 34;
        let (kind, prefix) = match i % 40 {
            10 | 11 => (Kind::Bullet, "• "),
            20 => (Kind::Numbered, "1. "),
            30 => (Kind::Quote, "> "),
            _ => (Kind::Para, ""),
        };
        let mut l = format!("{prefix}Ligne");
        for k in 0..n {
            l.push(' ');
            l.push_str(WORDS[((seed >> (k % 40)) as usize + k as usize) % WORDS.len()]);
        }
        if i % 50 == 7 {
            l.push_str(" 🎉");
        }
        lines.push(l);
        kinds.push(kind);
    }
    let mut f = Formats::new(kinds);
    for i in (0..2000).step_by(4) {
        let spaces: Vec<usize> = lines[i].match_indices(' ').map(|(p, _)| p).collect();
        let (a, b) = (spaces[1] + 1, spaces[3]);
        let m = match (i / 4) % 5 {
            0 => B,
            1 => I,
            2 => U,
            3 => Marks { color: Some((i % 5) as u8), ..Marks::default() },
            _ => L,
        };
        model::set_marks(&mut f.lines[i].runs, a..b, |_| m);
    }
    (lines.join("\n"), f)
}

fn boot() -> (State, Task<Message>) {
    let (text, formats) = demo();
    let size = std::env::var("SPIKE_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(15.0);
    let mut s = State {
        content: Content::with_text(&text),
        formats: Arc::new(formats),
        under: RefCell::default(),
        cache: canvas::Cache::new(),
        size,
        dark: std::env::var("SPIKE_THEME").map_or(true, |t| t != "light"),
        plain: flag("SPIKE_PLAIN"),
        pending: None,
        bench: flag("SPIKE_BENCH").then(|| Bench {
            phase: Phase::Warmup(0),
            load_ms: 0.0,
            top: Vec::new(),
            bottom: Vec::new(),
            bold: Vec::new(),
            under_top: 0,
        }),
        a11y: None,
        edit_times: Vec::new(),
        last: None,
    };
    if flag("SPIKE_A11Y") {
        s.a11y = Some(a11y::Bridge::new(view_of(&s)));
    }
    (s, Task::none())
}

fn view_of(s: &State) -> a11y::View {
    let c = s.content.cursor().position;
    a11y::View {
        lines: s.content.lines().map(|l| l.text.into_owned()).collect(),
        formats: (*s.formats).clone(),
        caret: (c.line, c.column),
    }
}

fn line_len(c: &Content, i: usize) -> usize {
    c.line(i).map_or(0, |l| l.text.len())
}

fn selection(s: &State) -> (Pos, Pos, bool) {
    let cur = s.content.cursor();
    let p = Pos { line: cur.position.line, col: cur.position.column };
    let sel = cur.selection.map(|q| Pos { line: q.line, col: q.column }).filter(|q| *q != p);
    match sel {
        Some(q) => (p.min(q), p.max(q), true),
        None => (p, p, false),
    }
}

/// The editor's action, then the same edit on the formats.
fn edit(s: &mut State, action: Action) {
    let Action::Edit(e) = &action else {
        if matches!(action, Action::Move(_) | Action::Click(_) | Action::Select(_)) {
            s.pending = None;
        }
        s.content.perform(action);
        publish(s);
        return;
    };
    let e = e.clone();
    let (a, b, has_sel) = selection(s);
    let p = s.content.cursor().position;
    let p = Pos { line: p.line, col: p.column };
    let old_count = s.content.line_count();
    let old_len = line_len(&s.content, p.line);
    s.content.perform(action);
    let t = Instant::now();
    let f = Arc::make_mut(&mut s.formats);
    match e {
        Edit::Insert(c) => {
            f.delete(a, b);
            let mut buf = [0u8; 4];
            f.insert(a, c.encode_utf8(&mut buf), s.pending.take());
        }
        Edit::Paste(text) => {
            f.delete(a, b);
            f.insert(a, &text, None);
        }
        Edit::Enter => {
            f.delete(a, b);
            f.insert(a, "\n", None);
        }
        Edit::Backspace if has_sel => f.delete(a, b),
        Edit::Backspace => {
            let np = s.content.cursor().position;
            f.delete(Pos { line: np.line, col: np.column }, p);
        }
        Edit::Delete if has_sel => f.delete(a, b),
        Edit::Delete if s.content.line_count() < old_count => f.delete(p, Pos { line: p.line + 1, col: 0 }),
        Edit::Delete => {
            let removed = old_len - line_len(&s.content, p.line);
            f.delete(p, Pos { line: p.line, col: p.col + removed });
        }
        // Tab / Shift+Tab will be a list's depth in the product.
        Edit::Indent | Edit::Unindent => {}
    }
    s.edit_times.push(t.elapsed());
    publish(s);
}

fn publish(s: &mut State) {
    if s.a11y.is_some() {
        let v = view_of(s);
        if let Some(br) = &mut s.a11y {
            br.show(v);
        }
    }
}

fn toggle(s: &mut State, get: fn(&Marks) -> bool, set: fn(&mut Marks, bool)) {
    let (a, b, has_sel) = selection(s);
    let f = Arc::make_mut(&mut s.formats);
    if has_sel {
        let on = !get(&f.marks_at(Pos { line: a.line, col: a.col + 1 }));
        let ends: Vec<usize> = (0..s.content.line_count()).map(|i| line_len(&s.content, i)).collect();
        f.apply(a, b, &ends, |mut m| {
            set(&mut m, on);
            m
        });
    } else {
        let mut m = s.pending.unwrap_or_else(|| f.marks_at(a));
        let was = get(&m);
        set(&mut m, !was);
        s.pending = Some(m);
    }
    publish(s);
}

fn update(s: &mut State, m: Message) -> Task<Message> {
    match m {
        Message::Edit(a) => edit(s, a),
        Message::Frame(at) => return frame(s, at),
        Message::Dump => {
            for i in 0..s.content.line_count().min(10) {
                println!("{i}: {:?} {:?}", s.content.line(i).map(|l| l.text.into_owned()), s.formats.lines[i].runs);
            }
        }
        Message::Jump => {
            s.content.move_to(Cursor { position: Position { line: 0, column: 4 }, selection: None });
            publish(s);
        }
        Message::Bold => toggle(s, |m| m.bold, |m, v| m.bold = v),
        Message::Underline => toggle(s, |m| m.underline, |m, v| m.underline = v),
        Message::PasteRich => {
            let clip = arboard::Clipboard::new();
            let (html, plain) = match clip {
                Ok(mut c) => (c.get().html(), c.get_text()),
                Err(e) => (Err(e), Err(arboard::Error::ContentNotAvailable)),
            };
            match &html {
                Ok(h) => println!("clipboard text/html, {} bytes: {:?}", h.len(), h.chars().take(120).collect::<String>()),
                Err(e) => println!("clipboard text/html: none ({e})"),
            }
            if let Ok(t) = plain {
                edit(s, Action::Edit(Edit::Paste(Arc::new(t))));
            }
        }
    }
    Task::none()
}

fn frame(s: &mut State, at: Instant) -> Task<Message> {
    let dt = s.last.map(|l| at.duration_since(l));
    s.last = Some(at);
    let Some(b) = &mut s.bench else { return Task::none() };
    let ch = |n: u32| "Merci pour votre retour, à très bientôt ".chars().nth(n as usize % 40).unwrap();
    match b.phase {
        Phase::Warmup(n) if n < 30 => b.phase = Phase::Warmup(n + 1),
        Phase::Warmup(_) => {
            let t = Instant::now();
            let (text, f) = bench_doc();
            s.content = Content::with_text(&text);
            s.formats = Arc::new(f);
            b.load_ms = ms(t.elapsed());
            b.phase = Phase::Top(0);
            s.content.move_to(Cursor { position: Position { line: 3, column: 12 }, selection: None });
        }
        Phase::Top(n) => {
            if n > 5 {
                b.top.extend(dt);
            }
            if n == 5 {
                s.under.borrow_mut().times.clear();
                s.edit_times.clear();
            }
            if n >= 305 {
                b.under_top = s.under.borrow().times.len();
                b.phase = Phase::Bottom(0);
                s.content.move_to(Cursor { position: Position { line: 1990, column: 12 }, selection: None });
                return iced::widget::operation::snap_to_end(SCROLL);
            }
            b.phase = Phase::Top(n + 1);
            edit(s, Action::Edit(Edit::Insert(ch(n))));
        }
        Phase::Bottom(n) => {
            if n > 5 {
                b.bottom.extend(dt);
            }
            if n >= 305 {
                b.phase = Phase::Bold(0);
                s.content.move_to(Cursor { position: Position { line: 5, column: 9 }, selection: Some(Position { line: 5, column: 0 }) });
                return iced::widget::operation::snap_to(SCROLL, scrollable::RelativeOffset::START);
            }
            b.phase = Phase::Bottom(n + 1);
            edit(s, Action::Edit(Edit::Insert(ch(n))));
        }
        Phase::Bold(n) => {
            if n > 5 {
                b.bold.extend(dt);
            }
            if n >= 125 {
                b.phase = Phase::Done;
                return report(s);
            }
            b.phase = Phase::Bold(n + 1);
            toggle(s, |m| m.bold, |m, v| m.bold = v);
        }
        Phase::Done => {}
    }
    Task::none()
}

fn report(s: &mut State) -> Task<Message> {

    let under = std::mem::take(&mut s.under.borrow_mut().times);
    let runs: usize = s.formats.lines.iter().map(|l| l.runs.len()).sum();
    let mut tree = Vec::new();
    for _ in 0..20 {
        let v = view_of(s);
        let t = Instant::now();
        let u = a11y::tree(&v);
        tree.push(t.elapsed());
        std::hint::black_box(u);
    }
    let b = s.bench.as_mut().unwrap();
    println!(
        "{{\"backend\":\"{}\",\"plain\":{},\"lines\":{},\"runs\":{},\"load_ms\":{:.1},\"rss_mb\":{:.0},\"keystroke_top_ms\":{},\"keystroke_bottom_ms\":{},\"ctrl_b_ms\":{},\"model_edit_ms\":{},\"second_layout_typing_ms\":{},\"second_layout_all_ms\":{},\"a11y_tree_2000_lines_ms\":{}}}",
        std::env::var("ICED_BACKEND").unwrap_or_default(),
        s.plain,
        s.content.line_count(),
        runs,
        b.load_ms,
        rss_mb(),
        stats(std::mem::take(&mut b.top)),
        stats(std::mem::take(&mut b.bottom)),
        stats(std::mem::take(&mut b.bold)),
        stats(std::mem::take(&mut s.edit_times)),
        stats(under[..b.under_top.min(under.len())].to_vec()),
        stats(under),
        stats(tree),
    );
    iced::exit()
}

fn binding(kp: KeyPress) -> Option<Binding<Message>> {
    let cmd = kp.modifiers.command();
    match kp.key.as_ref() {
        Key::Named(Named::F12) => Some(Binding::Custom(Message::Dump)),
        Key::Named(Named::F2) => Some(Binding::Custom(Message::Jump)),
        Key::Character("b") if cmd => Some(Binding::Custom(Message::Bold)),
        Key::Character("u") if cmd => Some(Binding::Custom(Message::Underline)),
        Key::Character("v") if cmd => Some(Binding::Custom(Message::PasteRich)),
        _ => Binding::from_key_press(kp),
    }
}

struct Overlay<'a>(&'a State);

impl canvas::Program<Message> for Overlay<'_> {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, theme: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let s = self.0;
        if s.plain {
            return Vec::new();
        }
        let mut u = s.under.borrow_mut();
        // iced's default line height: 1.3 times the size.
        if u.sync(&s.content, &s.formats, bounds.width - 2.0 * PAD, s.size, (s.size * 1.3).round()) {
            s.cache.clear();
        }
        let text = theme.palette().text;
        let geo = s.cache.draw(renderer, bounds.size(), |frame| {
            let thick = (s.size / 14.0).round().max(1.0);
            let below = (s.size * 0.1).round().max(1.0);
            for g in &u.segs {
                frame.fill_rectangle(
                    Point::new((PAD + g.x).round(), (PAD + g.y).round() + below),
                    Size::new(g.w.round(), thick),
                    g.color.unwrap_or(text),
                );
            }
        });
        vec![geo]
    }
}

fn view(s: &State) -> Element<'_, Message> {
    let ed = text_editor(&s.content)
        .on_action(Message::Edit)
        .size(s.size)
        .line_height(iced::widget::text::LineHeight::Absolute((s.size * 1.3).round().into()))
        .padding(PAD)
        .wrapping(Wrapping::Word)
        .key_binding(binding);
    let ed: Element<'_, Message> = if s.plain {
        ed.into()
    } else {
        ed.highlight_with::<hl::Hl>(hl::Settings { formats: s.formats.clone() }, hl::to_format).into()
    };
    let over = canvas(Overlay(s)).width(Length::Fill).height(Length::Fill);
    let body = scrollable(stack![ed, over]).id(SCROLL).height(Length::Fill);
    container(column![text(format!("Spike #104 · taille {} · {}", s.size, if s.dark { "sombre" } else { "clair" })).size(13), body].spacing(8).max_width(760))
        .padding(20)
        .into()
}

fn subscription(s: &State) -> Subscription<Message> {
    if s.bench.is_some() { window::frames().map(Message::Frame) } else { Subscription::none() }
}

fn main() -> iced::Result {
    iced::application(boot, update, view)
        .title("hocus-owl spike 104")
        .subscription(subscription)
        .theme(|s: &State| if s.dark { Theme::Dark } else { Theme::Light })
        .window_size((900.0, 700.0))
        .run()
}
