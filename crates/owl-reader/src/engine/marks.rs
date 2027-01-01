//! The find in the open mail (gmail-misses.md, section 3.3): where the
//! words are in the page's visible text, and their marks, painted as a
//! selection is (behind the glyphs: the glyphs are drawn again over the
//! mark, in its ink).
//!
//! Each box of lines is searched on its own: a word split by inline
//! elements (`fac<b>ture</b>`) is found, words in two blocks are not.
//! Hidden text (CONT-10, CONT-18: what the inspection found hidden) and
//! our own history line are never a hit.

use std::collections::HashSet;

use anyrender::{AntiAliasing, PaintScene};
use blitz_dom::util::ToColorColor as _;
use blitz_dom::{BaseDocument, CopyStyleGetters as _, node::TextBrush};
use blitz_traits::node_id::NodeId;
use parley::{Affinity, Cursor, Layout, PositionedLayoutItem, Selection};
use peniko::kurbo::{Affine, Rect};
use peniko::{Color, Fill};

use crate::protocol::Theme;

/// A place the find found: its box of lines, and its boxes on the page
/// (CSS pixels, a box a line).
pub struct Hit {
    pub root: NodeId,
    pub rects: Vec<Rect>,
}

impl Hit {
    /// Its vertical extent, CSS pixels.
    pub fn extent(&self) -> Option<(f32, f32)> {
        self.rects
            .iter()
            .map(|r| (r.y0 as f32, r.y1 as f32))
            .reduce(|(a0, a1), (b0, b1)| (a0.min(b0), a1.max(b1)))
    }

    /// The box around its boxes, CSS pixels.
    pub fn bounds(&self) -> Option<Rect> {
        self.rects.iter().copied().reduce(|a, b| a.union(b))
    }
}

/// What is found in a mail: its text as typed, the places, the current.
pub struct Finding {
    pub text: String,
    pub hits: Vec<Hit>,
    pub current: Option<usize>,
}

/// A mark's colours on a paper: every place, the current one. The ink
/// is the glyphs' over it; none keeps the text's own (the dark paper's
/// marks are translucent).
struct Look {
    fill: Color,
    ink: Option<Color>,
}

fn look(paper: Theme, current: bool) -> Look {
    match (paper, current) {
        (Theme::Light, false) => Look {
            fill: Color::from_rgb8(0xff, 0xe0, 0x66),
            ink: Some(Color::from_rgb8(0x1f, 0x24, 0x30)),
        },
        (Theme::Dark, false) => Look {
            fill: Color::from_rgba8(0xff, 0xd6, 0x0a, 0x66),
            ink: None,
        },
        (Theme::Light, true) => Look {
            fill: Color::from_rgb8(0xff, 0x8a, 0x1f),
            ink: Some(Color::from_rgb8(0x14, 0x19, 0x26)),
        },
        (Theme::Dark, true) => Look {
            fill: Color::from_rgb8(0xff, 0xb0, 0x20),
            ink: Some(Color::from_rgb8(0x14, 0x19, 0x26)),
        },
    }
}

/// A box of lines: its layout, and where its lines start on the page,
/// CSS pixels.
pub(super) fn lines(
    doc: &BaseDocument,
    root: NodeId,
    border_box: Rect,
) -> Option<(&Layout<TextBrush>, f64, f64, &str)> {
    let node = doc.get_node(root)?;
    let data = node.element_data()?.inline_layout_data.as_ref()?;
    let layout = node.final_layout();
    let x = border_box.x0 + f64::from(layout.border.left + layout.padding.left);
    let y = border_box.y0
        + f64::from(layout.border.top + layout.padding.top)
        + f64::from(data.block_offset);
    Some((&data.layout, x, y, data.text.as_str()))
}

/// Whether `id` is `ancestor` or under it.
fn under(doc: &BaseDocument, mut id: Option<NodeId>, ancestor: NodeId) -> bool {
    while let Some(node) = id.and_then(|i| doc.get_node(i)) {
        if node.id == ancestor {
            return true;
        }
        id = node.parent;
    }
    false
}

/// Every place `needle` (folded, `crate::find::needle`) is in the boxes
/// of lines `roots` (in reading order, their border boxes), but in hidden
/// text or under `skip`.
pub fn hits(
    doc: &BaseDocument,
    roots: &[(NodeId, Rect)],
    hidden_in: &HashSet<NodeId>,
    skip: Option<NodeId>,
    needle: &str,
) -> Vec<Hit> {
    let mut out = Vec::new();
    for (root, border_box) in roots {
        if skip.is_some_and(|s| under(doc, Some(*root), s)) {
            continue;
        }
        let Some((layout, x, y, text)) = lines(doc, *root, *border_box) else {
            continue;
        };
        let scale = f64::from(layout.scale());
        for range in crate::find::hits(text, needle) {
            let seen = text[range.clone()].char_indices().all(|(at, _)| {
                parley::Cluster::from_byte_index(layout, range.start + at)
                    .is_none_or(|c| !hidden_in.contains(&c.style().brush.id))
            });
            if !seen {
                continue;
            }
            let anchor = Cursor::from_byte_index(layout, range.start, Affinity::Downstream);
            let focus = Cursor::from_byte_index(layout, range.end, Affinity::Downstream);
            let mut rects = Vec::new();
            Selection::new(anchor, focus).geometry_with(layout, |b, _| {
                rects.push(Rect::new(
                    x + b.x0 / scale,
                    y + b.y0 / scale,
                    x + b.x1 / scale,
                    y + b.y1 / scale,
                ));
            });
            if !rects.is_empty() {
                out.push(Hit { root: *root, rects });
            }
        }
    }
    out
}

/// A tile: its top (CSS pixels), device pixels a CSS pixel, its height
/// (device pixels).
#[derive(Clone, Copy)]
pub struct TileAt {
    pub css_top: f64,
    pub dpr: f64,
    pub height: f64,
}

/// The marks of `finding` on a tile: each box filled, then the glyphs in
/// it drawn again over it.
pub fn paint(
    scene: &mut impl PaintScene,
    doc: &BaseDocument,
    roots: &[(NodeId, Rect)],
    finding: &Finding,
    paper: Theme,
    tile: &TileAt,
) {
    let TileAt {
        css_top,
        dpr,
        height: tile_height,
    } = *tile;
    let css_bottom = css_top + tile_height / dpr;
    for (n, hit) in finding.hits.iter().enumerate() {
        if !hit
            .rects
            .iter()
            .any(|r| r.y1 > css_top && r.y0 < css_bottom)
        {
            continue;
        }
        let Some((_, border_box)) = roots.iter().find(|(id, _)| *id == hit.root) else {
            continue;
        };
        let Some((layout, x, y, _)) = lines(doc, hit.root, *border_box) else {
            continue;
        };
        let Look { fill, ink } = look(paper, finding.current == Some(n));
        let scale = f64::from(layout.scale());
        // The layout's units to the tile's device pixels.
        let to_tile =
            Affine::translate((x * dpr, (y - css_top) * dpr)) * Affine::scale(dpr / scale);
        for r in &hit.rects {
            let device =
                Rect::new(r.x0, r.y0 - css_top, r.x1, r.y1 - css_top).scale_from_origin(dpr);
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                fill,
                None,
                &device,
                AntiAliasing::Enabled,
            );
            // The mark's box in the layout's units: the runs it crosses.
            let local = Rect::new(
                (r.x0 - x) * scale,
                (r.y0 - y) * scale,
                (r.x1 - x) * scale,
                (r.y1 - y) * scale,
            );
            scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &device);
            for line in layout.lines() {
                for item in line.items() {
                    let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                        continue;
                    };
                    let run = glyph_run.run();
                    let metrics = run.font_metrics();
                    let baseline = f64::from(glyph_run.baseline());
                    let x0 = f64::from(glyph_run.offset());
                    let box_ = Rect::new(
                        x0,
                        baseline - f64::from(metrics.ascent),
                        x0 + f64::from(glyph_run.advance()),
                        baseline + f64::from(metrics.descent),
                    );
                    if box_.intersect(local).is_zero_area() {
                        continue;
                    }
                    let colour = ink.unwrap_or_else(|| {
                        doc.get_node(glyph_run.style().brush.id)
                            .and_then(|n| n.primary_styles())
                            .map_or(Color::BLACK, |s| s.clone_color().as_color_color())
                    });
                    let font_size = run.font_size();
                    if font_size <= 0.0 {
                        continue;
                    }
                    let coords: Vec<i16> = run
                        .normalized_coords()
                        .iter()
                        .map(|c| c.to_bits())
                        .collect();
                    let skew = run
                        .synthesis()
                        .skew()
                        .map(|angle| Affine::skew(-f64::from(angle.to_radians().tan()), 0.0));
                    scene.draw_glyphs(
                        run.font(),
                        font_size,
                        true,
                        &coords,
                        peniko::kurbo::Vec2::default(),
                        Fill::NonZero,
                        &anyrender::Paint::from(colour),
                        1.0,
                        to_tile,
                        skew,
                        glyph_run.positioned_glyphs().map(|g| anyrender::Glyph {
                            id: g.id,
                            x: g.x,
                            y: g.y,
                        }),
                        AntiAliasing::Enabled,
                    );
                }
            }
            scene.pop_layer();
        }
    }
}
