//! A `normal` line as tall as a browser draws it (#225). Parley rounds a
//! face's ascent, descent and line gap each to a pixel and adds them:
//! Liberation Sans at 16 px gives 14 + 3 + 1 = 18 px. Firefox on Linux
//! takes FreeType's ascent and descent, each rounded up to a pixel (15 +
//! 4), or the OS/2 table's typographic ones, rounded, when the face asks
//! for them (`USE_TYPO_METRICS`), and the typographic line spacing when it
//! is taller: 19 px. Each element whose line height is `normal` is given,
//! after a layout, the height Firefox gives its face at the size drawn
//! (scale included), in CSS pixels; its lines are then as many as in a
//! browser, at the same places. Its face is the one most of its text is
//! drawn in.
//!
//! No upstream report: not a gap. Parley rounds as Chromium does, on
//! purpose (`LineHeight::MetricsRelative`'s documentation), and Chrome on
//! Linux draws that line 18 px tall too (measured 2026-12-19). Firefox's
//! height is the reader's choice.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, LocalName, Node};
use blitz_traits::node_id::NodeId;
use parley::{FontData, PositionedLayoutItem};
use read_fonts::{FontRef, TableProvider as _};
use style::values::computed::font::LineHeight;

use super::fold;

/// The attribute holding the line height given (CSS pixels): the element
/// had `normal`, and gets it again at another scale. The height given is
/// in its `style`: a mail's `@media` rule giving the element a line height
/// at another width would lose to it.
const GIVEN: &str = "owl-normal";

/// Gives each element on `normal` lines its browser's height, after a
/// `resolve`, and lays the document out again. True when one changed.
pub fn settle(doc: &mut BaseDocument) -> bool {
    let mut fixes = Vec::new();
    for (id, (font, size, scale)) in faces(doc) {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        let given = node.attr(local(GIVEN));
        if given.is_none() && !on_normal(node) {
            continue;
        }
        let Some(height) = height(&font, size) else {
            continue;
        };
        let css = format!("{}", height / scale);
        if given == Some(css.as_str()) {
            continue;
        }
        let style = node.attr(local("style")).unwrap_or("");
        let style = match given {
            Some(old) => style.replacen(&declaration(old), "", 1),
            None => style.to_owned(),
        };
        fixes.push((id, format!("{style}{}", declaration(&css)), css));
    }
    if fixes.is_empty() {
        return false;
    }
    let mut m = doc.mutate();
    for (id, style, css) in fixes {
        m.set_attribute(id, fold::attr_name("style"), &style);
        m.set_attribute(id, fold::attr_name(GIVEN), &css);
    }
    drop(m);
    // Incremental: the same pages as a whole layout, at no measurable
    // cost on a 300 KB newsletter (a whole one adds a third).
    doc.resolve(0.0);
    true
}

fn local(name: &str) -> LocalName {
    LocalName::from(name)
}

fn declaration(css: &str) -> String {
    format!(";line-height:{css}px")
}

fn on_normal(node: &Node) -> bool {
    node.primary_styles()
        .is_some_and(|s| s.get_font().line_height == LineHeight::Normal)
}

/// A face drawing an element's text: at a size (device pixels), so many
/// bytes of it.
struct Drawn {
    font: FontData,
    size: f32,
    bytes: usize,
}

/// Each element drawing text, with the face most of it is drawn in, its
/// size in device pixels and the layout's scale. Text in an anonymous box
/// is its parent's.
fn faces(doc: &BaseDocument) -> HashMap<NodeId, (FontData, f32, f32)> {
    let mut drawn: HashMap<NodeId, (Vec<Drawn>, f32)> = HashMap::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        // Anonymous boxes are among the layout's children only.
        match &*node.layout_children.borrow() {
            Some(children) => stack.extend(children.iter().copied()),
            None => stack.extend(node.children.iter().copied()),
        }
        let Some(lines) = node
            .element_data()
            .and_then(|e| e.inline_layout_data.as_ref())
        else {
            continue;
        };
        let scale = lines.layout.scale();
        for line in lines.layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                    continue;
                };
                let Some(owner) = owner(doc, glyphs.style().brush.id) else {
                    continue;
                };
                let run = glyphs.run();
                let (font, size) = (run.font(), run.font_size());
                let bytes = run.text_range().len();
                let (faces, at) = drawn.entry(owner).or_default();
                *at = scale;
                match faces
                    .iter_mut()
                    .find(|d| same(&d.font, font) && d.size == size)
                {
                    Some(face) => face.bytes += bytes,
                    None => faces.push(Drawn {
                        font: font.clone(),
                        size,
                        bytes,
                    }),
                }
            }
        }
    }
    drawn
        .into_iter()
        .filter_map(|(id, (faces, scale))| {
            let most = faces.into_iter().max_by_key(|d| d.bytes)?;
            Some((id, (most.font, most.size, scale)))
        })
        .collect()
}

fn same(a: &FontData, b: &FontData) -> bool {
    a.data.id() == b.data.id() && a.index == b.index
}

/// The element whose style a text span takes: itself, or the parent of an
/// anonymous box.
fn owner(doc: &BaseDocument, id: NodeId) -> Option<NodeId> {
    let mut node = doc.get_node(id)?;
    while node.is_anonymous() || node.element_data().is_none() {
        node = doc.get_node(node.parent?)?;
    }
    Some(node.id)
}

/// A `normal` line's height in device pixels for `font` at `size` device
/// pixels, as Firefox on Linux computes it (FreeType's size metrics and
/// `gfxFT2FontBase::InitMetrics`). None for a face without outlines.
pub fn height(font: &FontData, size: f32) -> Option<f32> {
    let face = FontRef::from_index(font.data.data(), font.index).ok()?;
    if face.glyf().is_err() && face.cff().is_err() && face.cff2().is_err() {
        return None;
    }
    let upem = i64::from(face.head().ok()?.units_per_em());
    if upem == 0 || size <= 0.0 {
        return None;
    }
    let hhea = face.hhea().ok()?;
    let os2 = face.os2().ok();

    // FreeType's scale (16.16), from the size in 26.6, and its products
    // (26.6), rounded as FreeType rounds them.
    let size64 = (f64::from(size) * 64.0).round() as i64;
    let y_scale = (size64 * 65536 + upem / 2) / upem;
    let mul = |v: i64| {
        let product = (v.abs() * y_scale + 0x8000) >> 16;
        if v < 0 { -product } else { product }
    };
    let pixels = |v26: i64| v26 as f64 / 64.0;
    let per_unit = y_scale as f64 / 65536.0 / 64.0;

    // FreeType's ascender and descender: the `hhea` table's, else the
    // typographic ones, else the Windows ones.
    let (mut ascender, mut descender) = (
        i64::from(hhea.ascender().to_i16()),
        i64::from(hhea.descender().to_i16()),
    );
    let mut height = ascender - descender + i64::from(hhea.line_gap().to_i16());
    if let Some(os2) = os2.as_ref().filter(|_| ascender == 0 && descender == 0) {
        let (typo_a, typo_d) = (
            i64::from(os2.s_typo_ascender()),
            i64::from(os2.s_typo_descender()),
        );
        if typo_a != 0 || typo_d != 0 {
            (ascender, descender) = (typo_a, typo_d);
            height = typo_a - typo_d + i64::from(os2.s_typo_line_gap());
        } else {
            ascender = i64::from(os2.us_win_ascent());
            descender = -i64::from(os2.us_win_descent());
            height = ascender - descender;
        }
    }
    // Grid-fitted: the ascent rounded up, the descent down, the height to
    // the nearest pixel.
    let mut max_ascent = pixels((mul(ascender) + 63) & !63);
    let mut max_descent = -pixels(mul(descender) & !63);
    let mut line = pixels((mul(height) + 32) & !63);
    if max_descent < 0.0 {
        max_descent = -max_descent;
    }

    if let Some(os2) = os2.filter(|o| o.s_typo_ascender() != 0) {
        let (typo_a, typo_d, typo_gap) = (
            f64::from(os2.s_typo_ascender()),
            f64::from(os2.s_typo_descender()),
            f64::from(os2.s_typo_line_gap()),
        );
        line = (typo_a - typo_d + typo_gap) * per_unit;
        let use_typo = os2.fs_selection().bits() & (1 << 7) != 0;
        if use_typo || (max_ascent == 0.0 && max_descent == 0.0) {
            max_ascent = (typo_a * per_unit + 0.5).floor();
            max_descent = (-typo_d * per_unit + 0.5).floor();
        }
    }
    Some((line.max(max_ascent + max_descent) + 0.5).floor() as f32)
}

#[cfg(test)]
mod tests {
    use parley::fontique::Blob;
    use std::sync::Arc;

    use super::*;
    use crate::fonts::{LITERATA_REGULAR, MANROPE_REGULAR};

    fn face(bytes: &'static [u8]) -> FontData {
        FontData::new(Blob::new(Arc::new(bytes)), 0)
    }

    /// Firefox 160's heights (headless, Linux), in device pixels, at
    /// scales 1 and 1.25.
    #[test]
    fn our_faces_get_firefox_s_heights() {
        let literata = face(LITERATA_REGULAR);
        let manrope = face(MANROPE_REGULAR);
        for (font, css, scale, firefox) in [
            (&literata, 13.0, 1.0, 19.0),
            (&literata, 14.0, 1.0, 21.0),
            (&literata, 16.0, 1.0, 24.0),
            (&literata, 16.5, 1.0, 25.0),
            (&literata, 16.5, 1.25, 31.0),
            (&literata, 20.0, 1.25, 37.0),
            (&manrope, 14.5, 1.0, 20.0),
            (&manrope, 14.5, 1.25, 25.0),
            (&manrope, 15.0, 1.0, 20.0),
            (&manrope, 16.0, 1.25, 27.0),
            (&manrope, 20.0, 1.25, 35.0),
        ] {
            assert_eq!(
                height(font, css * scale),
                Some(firefox),
                "{css} px at {scale}"
            );
        }
    }

    /// A face without `USE_TYPO_METRICS`, as most system faces (Liberation
    /// Sans, DejaVu Sans): Manrope with that bit cleared, which Firefox 160
    /// was given as a web font.
    #[test]
    fn a_face_on_its_hhea_metrics_gets_firefox_s_heights() {
        let mut bytes = MANROPE_REGULAR.to_vec();
        let font = FontRef::new(MANROPE_REGULAR).expect("Manrope");
        let os2 = font
            .table_directory
            .table_records()
            .iter()
            .find(|r| r.tag() == read_fonts::types::Tag::new(b"OS/2"))
            .expect("an OS/2 table")
            .offset() as usize;
        // fsSelection, bit 7.
        bytes[os2 + 63] &= !0x80;
        let font = FontData::new(Blob::new(Arc::new(bytes)), 0);
        for (css, scale, firefox) in [
            (14.5, 1.0, 21.0),
            (16.0, 1.0, 23.0),
            (20.0, 1.0, 28.0),
            (14.5, 1.25, 26.0),
            (16.0, 1.25, 28.0),
            (20.0, 1.25, 35.0),
        ] {
            assert_eq!(
                height(&font, css * scale),
                Some(firefox),
                "{css} px at {scale}"
            );
        }
    }
}
