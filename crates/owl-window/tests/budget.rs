//! The list's budget (window-reading.md, section 5): a frame while
//! flinging 50,000 conversations, and a `j`, under 16 ms on Mesa's CPU
//! Vulkan. Run on purpose, never on the machine's GPU:
//!
//! ```sh
//! nogpu env OWL_BUDGET_BACKEND=wgpu cargo nextest run -p owl-window budget:: --run-ignored only --no-capture
//! ```
//!
//! (`nogpu` hides the GPUs: wgpu takes lavapipe), with `--cargo-profile
//! release` for numbers that mean something. Without `OWL_BUDGET_BACKEND`,
//! tiny-skia draws. A frame is what iced does for one: the message, the
//! view, its layout, its drawing, and the pixels rendered off screen and
//! read back; `list_*` is the list's part, before the pixels.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::renderer::{Headless, Style};
use iced::mouse::Cursor;
use iced::widget::{Space, container, row};
use iced::{Element, Length, Pixels, Size};
use iced_runtime::user_interface::{Cache, UserInterface};
use owl_store::{ConversationId, Entry, EntryKind, Fold, FoldMail, Listing, RowRead};
use owl_types::LocalId;
use owl_window::clock::Clock;
use owl_window::fonts;
use owl_window::list::{self, Key, List, Message};
use owl_window::theme::{Accent, Look, Scheme, parse};
use owl_words::Lang;

const CONVERSATIONS: usize = 50_000;
const SIZE: Size = Size::new(1280.0, 800.0);

/// 50,000 conversations, five minutes apart back from the mockup's now; a
/// fold of three mails every 97, a chip every 7th.
fn listing() -> (Listing, Vec<RowRead>) {
    let now = 1_795_679_520; // 26 November 2026, 7:52 UTC.
    let mut listing = Listing::default();
    let mut rows = Vec::new();
    let row = |n: i64, date: i64, conversation| RowRead {
        conversation,
        message: LocalId(n),
        who: [
            "Gérard Lenoir",
            "Hélène Vauquois",
            "Malik Benali",
            "Inès Caron",
        ][n as usize % 4]
            .to_owned(),
        to: None,
        automated: n % 11 == 0,
        messages: 1 + (n % 5) as u64,
        subject: format!("Re: Devis pour la refonte du portail client, lot {n}"),
        snippet: Some(
            "Merci pour la v2, elle nous convient sur le fond. Deux questions avant de signer…"
                .to_owned(),
        ),
        headers_only: false,
        date,
        unread: n % 3 == 0,
        important: n % 13 == 0,
        gone: false,
        suspect: false,
        apart: if n % 7 == 0 {
            vec![owl_store::ApartReason::Secret]
        } else {
            Vec::new()
        },
        inbox: true,
        pending: None,
        refused: None,
        unsubscribe: None,
        later: None,
        back: None,
        trashed: false,
        spam: false,
    };
    for n in 1..=CONVERSATIONS as i64 {
        let date = now - n * 300;
        if n % 97 == 0 {
            let at = listing.folds.len();
            let mails: Vec<FoldMail> = (0..3)
                .map(|m| {
                    let id = 1_000_000 + n * 3 + m;
                    rows.push(row(id, date - m, ConversationId::Message(LocalId(id))));
                    FoldMail {
                        message: LocalId(id),
                        conversation: ConversationId::Message(LocalId(id)),
                        date: date - m,
                    }
                })
                .collect();
            listing.folds.push(Fold {
                source: format!("source-{n}.example"),
                title: format!("source-{n}"),
                subject: "Pipeline #8812 passed for main".to_owned(),
                date,
                mails,
                labels: Vec::new(),
                unread: n % 2 == 0,
                unsubscribe: owl_store::UnsubscribeShown::default(),
            });
            listing.entries.push(Entry {
                date,
                kind: EntryKind::Fold(at),
            });
            continue;
        }
        let id = ConversationId::Message(LocalId(n));
        listing.entries.push(Entry {
            date,
            kind: EntryKind::Conversation {
                id,
                newest: LocalId(n),
                chips: n % 7 == 0,
                on_top: false,
            },
        });
        rows.push(row(n, date, id));
    }
    (listing, rows)
}

fn frame<'a>(list: &'a List, look: Look) -> Element<'a, Message> {
    let cx = list::Context {
        look,
        lang: Lang::French,
        account: "Travail",
        gmail: true,
        fill: false,
        picker: None,
        offers: owl_window::triage::Offers::ALL,
        drafts: None,
        filling: false,
        unsubscribe: None,
    };
    let paper = look.t.paper;
    row![
        list.view(cx),
        container(Space::new().width(Length::Fill).height(Length::Fill)).style(move |_| {
            container::Style {
                background: Some(paper.into()),
                ..container::Style::default()
            }
        }),
    ]
    .into()
}

/// p50, p99 and the worst, in milliseconds.
fn stats(mut times: Vec<Duration>) -> (f64, f64, f64) {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let at = |q: f64| ms(times[((times.len() - 1) as f64 * q).round() as usize]);
    (at(0.5), at(0.99), ms(*times.last().unwrap()))
}

#[tokio::test]
#[ignore = "the list's budget, run on purpose: see the module's comment"]
async fn a_frame_and_a_j_over_fifty_thousand_conversations() {
    let backend = std::env::var("OWL_BUDGET_BACKEND").unwrap_or_else(|_| "tiny-skia".to_owned());
    // The fonts, loaded as the window does (a simulator loads them).
    let settings = iced::Settings {
        fonts: fonts::all(),
        default_font: fonts::MANROPE,
        ..iced::Settings::default()
    };
    drop(iced_test::Simulator::<()>::with_settings(
        settings,
        Space::new(),
    ));
    let mut renderer = iced::Renderer::new(fonts::MANROPE, Pixels(14.0), Some(&backend))
        .await
        .expect("a headless renderer");
    let look = Look::new(
        Scheme::Dark,
        Accent::of(parse("#8FB3FF").unwrap(), Scheme::Dark),
    );
    let theme = look.theme();
    let style = Style {
        text_color: look.t.text,
    };

    let (listing, rows) = listing();
    let mut list = List::new(Clock::mockup());
    let _ = list.update(Message::Loaded {
        generation: 0,
        listing: Ok(Arc::new(listing)),
    });
    let _ = list.update(Message::Rows {
        generation: 0,
        rows: Ok(rows),
    });
    let height = SIZE.height - 41.0 - 47.0;
    let _ = list.update(Message::Resized(Size::new(400.0, height)));

    let mut cache = Cache::default();
    // The list's part (the view, its layout, its drawing commands), then
    // the renderer's (the pixels).
    let draw = |list: &List, cache: Cache, renderer: &mut iced::Renderer, started: Instant| {
        let mut ui = UserInterface::build(frame(list, look), SIZE, cache, renderer);
        ui.draw(renderer, &theme, &style, Cursor::Unavailable);
        let cache = ui.into_cache();
        let ours = started.elapsed();
        let _pixels = renderer.screenshot(
            Size::new(SIZE.width as u32, SIZE.height as u32),
            1.0,
            look.t.win,
        );
        (cache, ours)
    };
    for _ in 0..30 {
        cache = draw(&list, cache, &mut renderer, Instant::now()).0;
    }

    // A fling: 97 px a frame (spike 1's), 600 frames, deep into the list.
    let (mut frames, mut frames_ours) = (Vec::new(), Vec::new());
    for n in 1..=600 {
        let start = Instant::now();
        let _ = list.update(Message::Scrolled {
            offset: n as f32 * 97.0 + 40_000.0,
            height,
        });
        let ours;
        (cache, ours) = draw(&list, cache, &mut renderer, start);
        frames.push(start.elapsed());
        frames_ours.push(ours);
    }
    // `j` 300 times from the top.
    let _ = list.update(Message::Scrolled {
        offset: 0.0,
        height,
    });
    let (mut keys, mut keys_ours) = (Vec::new(), Vec::new());
    for _ in 0..300 {
        let start = Instant::now();
        let _ = list.update(Message::Key(Key::Next));
        let ours;
        (cache, ours) = draw(&list, cache, &mut renderer, start);
        keys.push(start.elapsed());
        keys_ours.push(ours);
    }
    let (f50, f99, fmax) = stats(frames);
    // The first `j` opens a line, whose notch (ui/marks.rs) is the list's
    // one mesh: that frame pays the renderer's first mesh draw (lavapipe
    // builds a shader's variant at its first draw; iced creates the
    // pipelines at start, when a GPU's driver compiles them), about 25 ms
    // more idle, far more under load. Not the list's, so the worst is said
    // with where it fell, and not bounded.
    let j_max_at = keys
        .iter()
        .enumerate()
        .max_by_key(|(_, d)| **d)
        .map_or(0, |(i, _)| i);
    let (j50, j99, jmax) = stats(keys);
    let (o50, o99, _) = stats(frames_ours);
    let (k50, k99, _) = stats(keys_ours);
    println!(
        "{{\"backend\":\"{backend}\",\"conversations\":{CONVERSATIONS},\"frame_p50_ms\":{f50:.2},\"frame_p99_ms\":{f99:.2},\"frame_max_ms\":{fmax:.2},\"j_p50_ms\":{j50:.2},\"j_p99_ms\":{j99:.2},\"j_max_ms\":{jmax:.2},\"j_max_at\":{j_max_at},\"list_frame_p50_ms\":{o50:.2},\"list_frame_p99_ms\":{o99:.2},\"list_j_p50_ms\":{k50:.2},\"list_j_p99_ms\":{k99:.2}}}"
    );
    if backend == "wgpu" {
        assert!(f99 < 16.0, "a frame's p99: {f99:.2} ms");
        assert!(j99 < 16.0, "a j's p99: {j99:.2} ms");
    }
}

/// Spike 13's draft: 2,000 lines of 4 to 37 words, a few list items and
/// quotes, and 500 runs, every fourth line's second to fourth word, in
/// turn bold, italic, underlined, coloured and a link; 500 misspelt words,
/// one at the end of every fourth line (gmail-misses.md 5.3).
fn long_draft() -> (String, owl_compose::rich::Formats) {
    use owl_compose::rich::{Colour, Formats, Kind, Marks, Pos, set_kind};
    const WORDS: [&str; 12] = [
        "la",
        "réunion",
        "de",
        "jeudi",
        "été",
        "déplacée",
        "à",
        "vendredi",
        "matin",
        "pour",
        "l'équipe",
        "café",
    ];
    let mut seed = 0x5eed_u64;
    let mut lines = Vec::new();
    for i in 0..2000 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let n = 4 + (seed >> 33) % 34;
        let mut l = "Ligne".to_owned();
        for k in 0..n {
            l.push(' ');
            l.push_str(WORDS[((seed >> (k % 40)) as usize + k as usize) % WORDS.len()]);
        }
        if i % 50 == 7 {
            l.push_str(" 🎉");
        }
        if i % 4 == 2 {
            l.push_str(" recieve");
        }
        lines.push(l);
    }
    let mut f = Formats::plain(lines.len());
    for i in (0..2000).step_by(40) {
        set_kind(&mut lines, &mut f, i + 10, i + 11, Kind::Bullet(0));
        set_kind(&mut lines, &mut f, i + 20, i + 20, Kind::Numbered(0));
        set_kind(&mut lines, &mut f, i + 30, i + 30, Kind::Quote);
    }
    let ends: Vec<usize> = lines.iter().map(String::len).collect();
    for i in (0..2000).step_by(4) {
        let spaces: Vec<usize> = lines[i].match_indices(' ').map(|(p, _)| p).collect();
        let from = Pos {
            line: i,
            col: spaces[1] + 1,
        };
        let to = Pos {
            line: i,
            col: spaces[3],
        };
        let mut m = Marks::default();
        match (i / 4) % 5 {
            0 => m.bold = true,
            1 => m.italic = true,
            2 => m.underline = true,
            3 => m.colour = Some(Colour::ALL[i % 5]),
            _ => m.link = Some("https://example.com/".to_owned()),
        }
        f.apply(from, to, &ends, |_| m.clone());
    }
    (lines.join("\n"), f)
}

/// The resident memory, in bytes.
fn resident() -> u64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: u64 = statm.split_whitespace().nth(1).unwrap().parse().unwrap();
    pages * 4096
}

/// The composer's budget (richer-writing.md 4.2, spike 13): the
/// underlines' second layout's memory on 2,000 lines with 500 runs, and a
/// frame with a keystroke at line 3, at line 1990 (scrolled there) or a
/// Ctrl+B on a word at line 5, the editor grown inside its scrollable as
/// the composer has it, in a 900×700 window; 500 misspelt words
/// underlined (`OWL_BUDGET_SPELL=0`: none). Run as the list's (see the
/// module's comment), with `budget::the_composer`.
#[tokio::test]
#[ignore = "the composer's budget, run on purpose: see the module's comment"]
async fn the_composer_over_two_thousand_lines() {
    use std::cell::RefCell;

    use iced::advanced::widget::operation::scrollable::scroll_to;
    use iced::widget::scrollable::AbsoluteOffset;
    use iced::widget::text_editor::{Action, Edit, Motion};
    use iced::widget::{Id, scrollable};
    use owl_compose::rich::Mark;
    use owl_window::composer::{self, rich};
    use owl_window::ui::grown::Content;
    use owl_window::ui::history::History;

    const WINDOW: Size = Size::new(900.0, 700.0);
    let backend = std::env::var("OWL_BUDGET_BACKEND").unwrap_or_else(|_| "tiny-skia".to_owned());
    let settings = iced::Settings {
        fonts: fonts::all(),
        default_font: fonts::MANROPE,
        ..iced::Settings::default()
    };
    drop(iced_test::Simulator::<()>::with_settings(
        settings,
        Space::new(),
    ));
    let mut renderer = iced::Renderer::new(fonts::MANROPE, Pixels(14.0), Some(&backend))
        .await
        .expect("a headless renderer");
    let look = Look::new(
        Scheme::Dark,
        Accent::of(parse("#8FB3FF").unwrap(), Scheme::Dark),
    );
    let theme = look.theme();
    let style = Style {
        text_color: look.t.text,
    };

    let (text, formats) = long_draft();
    let mut content = Content::with_text(&text);
    let mut rich = rich::Rich {
        formats: Arc::new(formats),
        ..rich::Rich::default()
    };
    let mut history: History<rich::Beside> = History::default();
    let mut spell = composer::spell::Spell::default();
    if std::env::var("OWL_BUDGET_SPELL").as_deref() != Ok("0") {
        let mut verdicts = std::collections::HashMap::new();
        for line in text.lines() {
            for r in owl_spell::words(line) {
                verdicts.insert(line[r.clone()].to_owned(), &line[r] != "recieve");
            }
        }
        spell.verdicts = Arc::new(verdicts);
        spell.version = 1;
        spell.any = true;
    }
    // What the composer does of a keystroke for the spell-check: counted,
    // the caret's word left alone until idle.
    let typed = |spell: &mut composer::spell::Spell, content: &Content| {
        spell.edits += 1;
        let at = content.cursor().position;
        spell.typing = Some((at.line, at.column));
    };

    // The second layout alone, as the canvas syncs it, at the editor's
    // width: what it keeps in memory.
    let (size, line_height) = (16.0, 16.0 * 1.65);
    let width = WINDOW.width - 2.0 * 16.0;
    let mut kept = 0;
    for _ in 0..3 {
        let before = resident();
        let under = RefCell::new(rich::under::Under::default());
        under.borrow_mut().sync(
            &content,
            &rich.formats,
            spell.spelt().as_ref(),
            width,
            size,
            line_height,
        );
        kept = kept.max(resident().saturating_sub(before));
        drop(under);
    }

    let mut cache = Cache::default();
    // `to`: the scrollable's offset, set before the frame is drawn.
    let draw = |content: &Content,
                rich: &rich::Rich,
                spell: &composer::spell::Spell,
                cache: Cache,
                renderer: &mut iced::Renderer,
                to: Option<f32>| {
        let view: Element<'_, composer::Msg> =
            scrollable(composer::editor(content, rich, spell, look, Lang::French))
                .id("composer")
                .height(Length::Fill)
                .into();
        let mut ui = UserInterface::build(view, WINDOW, cache, renderer);
        if let Some(y) = to {
            let to = AbsoluteOffset {
                x: None,
                y: Some(y),
            };
            ui.operate(renderer, &mut scroll_to::<()>(Id::new("composer"), to));
        }
        ui.draw(renderer, &theme, &style, Cursor::Unavailable);
        let cache = ui.into_cache();
        let _pixels = renderer.screenshot(
            Size::new(WINDOW.width as u32, WINDOW.height as u32),
            1.0,
            look.t.win,
        );
        cache
    };
    for _ in 0..30 {
        cache = draw(&content, &rich, &spell, cache, &mut renderer, None);
    }

    // 300 keystrokes at line 3.
    content.perform(Action::Move(Motion::DocumentStart));
    for _ in 0..3 {
        content.perform(Action::Move(Motion::Down));
    }
    // The second layout's own sync after each keystroke, on a layout of its
    // own at the editor's width.
    let mut shadow = rich::under::Under::default();
    shadow.sync(
        &content,
        &rich.formats,
        spell.spelt().as_ref(),
        width,
        size,
        line_height,
    );
    let (mut keys, mut syncs) = (Vec::new(), Vec::new());
    for n in 0..300 {
        let start = Instant::now();
        rich::Ed {
            content: &mut content,
            history: &mut history,
            rich: &mut rich,
        }
        .edit(Action::Edit(Edit::Insert(if n % 6 == 5 {
            ' '
        } else {
            'e'
        })));
        typed(&mut spell, &content);
        cache = draw(&content, &rich, &spell, cache, &mut renderer, None);
        keys.push(start.elapsed());
        let start = Instant::now();
        shadow.sync(
            &content,
            &rich.formats,
            spell.spelt().as_ref(),
            width,
            size,
            line_height,
        );
        syncs.push(start.elapsed());
    }

    // 300 keystrokes at line 1990, scrolled to the end.
    content.perform(Action::Move(Motion::DocumentEnd));
    for _ in 0..10 {
        content.perform(Action::Move(Motion::Up));
    }
    cache = draw(
        &content,
        &rich,
        &spell,
        cache,
        &mut renderer,
        Some(f32::MAX),
    );
    let mut ends = Vec::new();
    for n in 0..300 {
        let start = Instant::now();
        rich::Ed {
            content: &mut content,
            history: &mut history,
            rich: &mut rich,
        }
        .edit(Action::Edit(Edit::Insert(if n % 6 == 5 {
            ' '
        } else {
            'e'
        })));
        typed(&mut spell, &content);
        cache = draw(&content, &rich, &spell, cache, &mut renderer, None);
        ends.push(start.elapsed());
    }

    // 120 Ctrl+B on a word at line 5, scrolled back to the top.
    cache = draw(&content, &rich, &spell, cache, &mut renderer, Some(0.0));
    content.perform(Action::Move(Motion::DocumentStart));
    for _ in 0..5 {
        content.perform(Action::Move(Motion::Down));
    }
    for _ in 0..8 {
        content.perform(Action::Move(Motion::Right));
    }
    content.perform(Action::SelectWord);
    let mut toggles = Vec::new();
    for _ in 0..120 {
        let start = Instant::now();
        rich::Ed {
            content: &mut content,
            history: &mut history,
            rich: &mut rich,
        }
        .format(rich::Format::Mark(Mark::Bold));
        cache = draw(&content, &rich, &spell, cache, &mut renderer, None);
        toggles.push(start.elapsed());
    }
    let (k50, k99, kmax) = stats(keys);
    let (e50, e99, emax) = stats(ends);
    let (b50, b99, bmax) = stats(toggles);
    let (s50, s99, _) = stats(syncs);
    println!(
        "{{\"backend\":\"{backend}\",\"lines\":2000,\"misspelt\":{},\"under_kept_mb\":{:.1},\"sync_p50_ms\":{s50:.2},\"sync_p99_ms\":{s99:.2},\"rss_mb\":{:.0},\"key_p50_ms\":{k50:.2},\"key_p99_ms\":{k99:.2},\"key_max_ms\":{kmax:.2},\"key_end_p50_ms\":{e50:.2},\"key_end_p99_ms\":{e99:.2},\"key_end_max_ms\":{emax:.2},\"ctrl_b_p50_ms\":{b50:.2},\"ctrl_b_p99_ms\":{b99:.2},\"ctrl_b_max_ms\":{bmax:.2}}}",
        if spell.any { 500 } else { 0 },
        kept as f64 / 1e6,
        resident() as f64 / 1e6,
    );
}
