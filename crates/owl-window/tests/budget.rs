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
        later: None,
        back: None,
        trashed: false,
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
