//! The print (gmail-misses.md section 4.3): the first page's top, then
//! each mail's head and its body as the reader lays it out, in the light
//! theme, at the paper's printable width; cut into pages between lines,
//! and written as a vector PDF through krilla from Blitz's paint commands.
//!
//! Each part is a page of its own to Blitz (ours, generated; the mail's,
//! cleaned as for reading): a mail's styles never reach another's. The
//! parts are stacked in one column, which the pages cut.

use std::collections::HashMap;
use std::sync::Arc;

use anyrender::recording::{FillCommand, GlyphRunCommand, RenderCommand, StrokeCommand};
use anyrender::{Paint, Scene};
use blitz_dom::FontContext;
use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{Path, PathBuilder, Point, Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{FillRule, LineCap, LineJoin, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph, Tag};
#[cfg(test)]
use peniko::kurbo::Shape as _;
use peniko::kurbo::{self, Affine, BezPath, PathEl};
use peniko::{Color, FontData, ImageAlphaType, ImageData, ImageFormat};
use read_fonts::{FontRef, TableProvider as _};

use super::doc::{Doc, Page, Pane, Source};
use super::quirks::Mode;
use crate::protocol::{ErrorCode, Load, MAX_PDF, Print, PrintMail, Theme};

/// Points per CSS pixel: 96 pixels to the inch, 72 points.
const PT: f32 = 0.75;

/// The band under each page's content holding its number, pixels.
const FOOTER: f32 = 22.0;

/// A part no narrower: paper so small is a mistake, drawn at this width
/// and scaled down.
const MIN_WIDTH: f32 = 240.0;

/// A head kept on the page of its body's first lines, pixels: never a
/// head alone at a page's foot.
const WITH_HEAD: f32 = 48.0;

/// The print's PDF, or why there is none.
pub fn print(print: Print, fonts: &FontContext) -> Result<Vec<u8>, ErrorCode> {
    let Print {
        job,
        paper,
        account,
        subject,
        count,
        mails,
    } = print;
    let [top, right, bottom, left] = paper.margins;
    let width = ((paper.width - left - right) / PT).max(MIN_WIDTH);
    let height = ((paper.height - top - bottom) / PT - FOOTER).max(FOOTER * 4.0);
    let pane = Pane {
        fonts,
        width: width.floor() as u32,
        scale: 1.0,
    };
    let top_page = top_page(&account, &subject, &count);
    let mut column = stack(job, &top_page, mails, &pane, width);
    let cuts = cut(column.height, height, &column.whole);
    let pages = cuts.len().saturating_sub(1).max(1);
    let mut writer = Writer::default();
    let mut document = Document::new();
    let page_size =
        PageSettings::from_wh(paper.width, paper.height).ok_or(ErrorCode::BadRequest)?;
    for (n, pair) in cuts.windows(2).enumerate() {
        let (start, end) = (pair[0], pair[1]);
        let mut page = document.start_page_with(page_size.clone());
        let mut surface = page.surface();
        surface.push_transform(&Transform::from_row(PT, 0.0, 0.0, PT, left, top));
        for part in &mut column.parts {
            let (from, to) = (part.top.max(start), (part.top + part.height).min(end));
            if to <= from {
                continue;
            }
            // The part's own pixels: scaled down where it is wider than
            // the paper.
            let local = (from - part.top) / part.fit;
            let scene = part.doc.record(local, (to - from) / part.fit + 1.0);
            if let Some(clip) = rect_path(0.0, from - start, width, to - start) {
                surface.push_clip_path(&clip, &FillRule::NonZero);
                let place = Affine::translate((0.0, f64::from(from - start)))
                    * Affine::scale(f64::from(part.fit));
                surface.push_transform(&transform(place));
                writer.replay(&mut surface, &scene, Some((to - from) / part.fit));
                surface.pop();
                surface.pop();
            }
        }
        let mut number = generated(job, &number_page(n + 1, pages), &pane);
        let (_, h) = number.size();
        let scene = number.record(0.0, h);
        surface.push_transform(&transform(Affine::translate((
            0.0,
            f64::from(height + 4.0),
        ))));
        writer.replay(&mut surface, &scene, None);
        surface.pop();
        surface.pop();
        surface.finish();
        page.finish();
    }
    let pdf = document.finish().map_err(|_| ErrorCode::Render)?;
    if pdf.len() > MAX_PDF {
        return Err(ErrorCode::TooLarge);
    }
    Ok(pdf)
}

/// The first page's top, then each mail's head and body, stacked for
/// paper `width` wide.
fn stack(job: u64, top_page: &str, mails: Vec<PrintMail>, pane: &Pane, width: f32) -> Column {
    let mut column = Column::default();
    column.push(generated(job, top_page, pane), width, true);
    for (i, mail) in mails.into_iter().enumerate() {
        let PrintMail {
            from,
            address,
            date,
            lines,
            body,
            parts,
            images,
        } = mail;
        let head = generated(job, &head_page(i > 0, &from, &address, &date, &lines), pane);
        let head_top = column.height;
        column.push(head, width, true);
        let head_end = column.height;
        let load = Load {
            doc: job,
            body,
            parts,
            images,
            width: pane.width,
            scale: 1.0,
            theme: Theme::Light,
            plain: false,
            text_says: String::new(),
            history: None,
        };
        let (doc, _) = super::lay_out(load, pane.fonts);
        column.push(doc, width, false);
        column
            .whole
            .push((head_top, (head_end + WITH_HEAD).min(column.height)));
    }
    column
}

/// A laid-out part of the column.
struct Part {
    doc: Doc,
    /// Where it starts in the column, and how tall it is there.
    top: f32,
    height: f32,
    /// How much it is scaled down to fit the paper: 1 unless a mail is
    /// wider than it even fitted.
    fit: f32,
}

/// The parts stacked, and what no page may cut through.
#[derive(Default)]
struct Column {
    parts: Vec<Part>,
    height: f32,
    whole: Vec<(f32, f32)>,
}

impl Column {
    /// Stacks `doc`, laid out for paper `width` wide; a `whole` one is
    /// never cut (a head, the top).
    fn push(&mut self, doc: Doc, width: f32, whole: bool) {
        let (w, h) = doc.size();
        let fit = if w > width + 0.5 { width / w } else { 1.0 };
        let top = self.height;
        let height = h * fit;
        if whole {
            self.whole.push((top, top + height));
        } else {
            self.whole.extend(
                doc.keep_whole()
                    .into_iter()
                    .map(|(a, b)| (top + a * fit, top + b * fit)),
            );
        }
        self.parts.push(Part {
            doc,
            top,
            height,
            fit,
        });
        self.height = top + height;
    }
}

/// Where the pages cut a column `total` tall, pages `page` tall: from 0
/// to `total`, each cut at the lowest place that cuts through nothing in
/// `whole`, else (a line or an image taller than a page) at the page's
/// foot.
pub(crate) fn cut(total: f32, page: f32, whole: &[(f32, f32)]) -> Vec<f32> {
    let mut cuts = vec![0.0];
    let mut start = 0.0_f32;
    while total - start > page {
        let mut at = start + page;
        // Moved up above whatever it crosses, until nothing is crossed.
        loop {
            let crossed = whole
                .iter()
                .filter(|(a, b)| *a < at - 0.01 && *b > at + 0.01 && b - a <= page)
                .map(|(a, _)| *a)
                .fold(f32::INFINITY, f32::min);
            if crossed.is_infinite() {
                break;
            }
            at = crossed;
        }
        if at <= start + 1.0 {
            at = start + page;
        }
        cuts.push(at);
        start = at;
    }
    cuts.push(total.max(start + 1.0));
    cuts
}

fn generated(job: u64, html: &str, pane: &Pane) -> Doc {
    Doc::new(
        job,
        Page {
            html,
            source: Source::Generated,
            mode: Mode::Standards,
        },
        pane,
        Theme::Light,
        Color::WHITE,
        None,
    )
    .0
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Our pages' look: the window's type, on white (the mockup's S59).
fn ours(body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>\
         html,body{{margin:0;padding:0;background:#ffffff}}\
         body{{font-family:Manrope,sans-serif;color:#1f2430;overflow-wrap:anywhere}}\
         .top{{padding:0 20px 10px;border-bottom:2px solid #1f2430}}\
         .top b{{display:block;font-size:20px;font-weight:800;line-height:1.25;margin-bottom:4px}}\
         .row{{display:flex;justify-content:space-between;gap:12px;font-size:13px;color:#4a5466;font-weight:600}}\
         .head{{padding:14px 20px 0;font-size:13px;color:#4a5466}}\
         .head.next{{border-top:1px solid #dadde3}}\
         .l1{{display:flex;gap:8px;align-items:baseline}}\
         .l1 b{{font-size:15px;color:#141926}}\
         .l1 .d{{margin-left:auto;white-space:nowrap}}\
         .l2{{display:flex;gap:8px;margin-top:2px}}\
         .l2 i{{font-style:normal;font-weight:800;color:#5c6678;min-width:24px}}\
         .n{{font-size:12px;font-weight:700;color:#5c6678;white-space:nowrap}}\
         </style></head><body>{body}</body></html>"
    )
}

fn top_page(account: &str, subject: &str, count: &str) -> String {
    ours(&format!(
        "<div class=\"top\"><b>{}</b><div class=\"row\"><span>{}</span><span>{}</span></div></div>",
        escape(subject),
        escape(account),
        escape(count)
    ))
}

fn head_page(
    next: bool,
    from: &str,
    address: &str,
    date: &str,
    lines: &[(String, String)],
) -> String {
    let address = if address.is_empty() {
        String::new()
    } else {
        format!("<span>&lt;{}&gt;</span>", escape(address))
    };
    let lines: String = lines
        .iter()
        .map(|(word, value)| {
            format!(
                "<div class=\"l2\"><i>{}</i><span>{}</span></div>",
                escape(word),
                escape(value)
            )
        })
        .collect();
    ours(&format!(
        "<div class=\"head{}\"><div class=\"l1\"><b>{}</b>{address}<span class=\"d\">{}</span></div>{lines}</div>",
        if next { " next" } else { "" },
        escape(from),
        escape(date)
    ))
}

fn number_page(n: usize, of: usize) -> String {
    format!(
        "<!doctype html><html><head><style>html,body{{margin:0;padding:0;background:#ffffff}}\
         body{{text-align:right;font-family:Manrope,sans-serif;font-size:12px;font-weight:700;\
         color:#5c6678;padding-right:20px}}</style></head><body>{n} / {of}</body></html>"
    )
}

fn transform(a: Affine) -> Transform {
    let [sx, ky, kx, sy, tx, ty] = a.as_coeffs().map(|c| c as f32);
    Transform::from_row(sx, ky, kx, sy, tx, ty)
}

fn rect_path(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Path> {
    let mut b = PathBuilder::new();
    b.move_to(x0, y0);
    b.line_to(x1, y0);
    b.line_to(x1, y1);
    b.line_to(x0, y1);
    b.close();
    b.finish()
}

/// A kurbo path as krilla's, through `by`.
fn path(shape: &BezPath, by: Affine) -> Option<Path> {
    let mut b = PathBuilder::new();
    let p = |p: kurbo::Point| {
        let p = by * p;
        (p.x as f32, p.y as f32)
    };
    for el in shape.elements() {
        match *el {
            PathEl::MoveTo(a) => {
                let (x, y) = p(a);
                b.move_to(x, y);
            }
            PathEl::LineTo(a) => {
                let (x, y) = p(a);
                b.line_to(x, y);
            }
            PathEl::QuadTo(a, c) => {
                let ((x1, y1), (x, y)) = (p(a), p(c));
                b.quad_to(x1, y1, x, y);
            }
            PathEl::CurveTo(a, c, d) => {
                let ((x1, y1), (x2, y2), (x, y)) = (p(a), p(c), p(d));
                b.cubic_to(x1, y1, x2, y2, x, y);
            }
            PathEl::ClosePath => b.close(),
        }
    }
    b.finish()
}

fn rule(fill: peniko::Fill) -> FillRule {
    match fill {
        peniko::Fill::NonZero => FillRule::NonZero,
        peniko::Fill::EvenOdd => FillRule::EvenOdd,
    }
}

fn opacity(a: f32) -> NormalizedF32 {
    NormalizedF32::new(a.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
}

/// A brush's one colour and its alpha: a gradient's middle stop, which
/// is what paper shows of a button's shading.
fn solid(brush: &Paint) -> Option<(rgb::Color, f32)> {
    let colour = match brush {
        Paint::Solid(c) => *c,
        Paint::Gradient(g) => {
            let stops = &g.stops.0;
            stops
                .get(stops.len() / 2)?
                .color
                .to_alpha_color::<peniko::color::Srgb>()
        }
        _ => return None,
    };
    let [r, g, b, a] = colour.to_rgba8().to_u8_array();
    Some((rgb::Color::new(r, g, b), f32::from(a) / 255.0))
}

/// A font as krilla draws it, and the text each glyph stands for (its
/// `cmap` read backwards): what a PDF reader copies and searches.
struct Face {
    font: Font,
    text: HashMap<u32, char>,
}

/// krilla's fonts and images, made once a print.
#[derive(Default)]
struct Writer {
    faces: HashMap<(u64, u32, Vec<i16>), Option<Face>>,
    images: HashMap<u64, Option<Image>>,
}

impl Writer {
    /// Draws `scene` on `surface`; a layer's clip and opacity are undone
    /// at its pop, a mask layer's content is left out (it is no ink).
    /// Blitz paints a box the page's edge crosses whole: only the glyphs
    /// whose baseline is in `0..visible` are written, else a line the clip
    /// hides would still be copied and found in the PDF.
    fn replay(&mut self, surface: &mut Surface, scene: &Scene, visible: Option<f32>) {
        let mut pushed: Vec<usize> = Vec::new();
        let mut masked = 0usize;
        for command in &scene.commands {
            if masked > 0 {
                match command {
                    RenderCommand::PushLayer(_)
                    | RenderCommand::PushClipLayer(_)
                    | RenderCommand::PushMaskLayer(_) => masked += 1,
                    RenderCommand::PopLayer => masked -= 1,
                    _ => {}
                }
                continue;
            }
            match command {
                RenderCommand::PushLayer(layer) => {
                    let mut n = 0;
                    if let Some(clip) = path(&layer.clip, layer.transform) {
                        surface.push_clip_path(&clip, &rule(layer.fill));
                        n += 1;
                    }
                    if layer.alpha < 1.0 {
                        surface.push_opacity(opacity(layer.alpha));
                        n += 1;
                    }
                    pushed.push(n);
                }
                RenderCommand::PushClipLayer(clip) => {
                    let n = match path(&clip.clip, clip.transform) {
                        Some(p) => {
                            surface.push_clip_path(&p, &rule(clip.fill));
                            1
                        }
                        None => 0,
                    };
                    pushed.push(n);
                }
                RenderCommand::PushMaskLayer(_) => masked = 1,
                RenderCommand::PopLayer => {
                    for _ in 0..pushed.pop().unwrap_or(0) {
                        surface.pop();
                    }
                }
                RenderCommand::Fill(fill) => self.fill(surface, fill),
                RenderCommand::Stroke(stroke) => stroke_(surface, stroke),
                RenderCommand::GlyphRun(run) => self.glyphs(surface, run, visible),
                // A blurred shadow is no ink on paper.
                RenderCommand::BoxShadow(_) => {}
            }
        }
        for n in pushed.into_iter().rev() {
            for _ in 0..n {
                surface.pop();
            }
        }
    }

    fn fill(&mut self, surface: &mut Surface, fill: &FillCommand) {
        if let Paint::Image(brush) = &fill.brush {
            let Some(image) = self.image(&brush.image) else {
                return;
            };
            let Some(clip) = path(&fill.shape, fill.transform) else {
                return;
            };
            let Some(size) = Size::from_wh(brush.image.width as f32, brush.image.height as f32)
            else {
                return;
            };
            surface.push_clip_path(&clip, &rule(fill.fill));
            surface.push_transform(&transform(
                fill.transform * fill.brush_transform.unwrap_or(Affine::IDENTITY),
            ));
            surface.draw_image(image, size);
            surface.pop();
            surface.pop();
            return;
        }
        let Some((colour, alpha)) = solid(&fill.brush) else {
            return;
        };
        if alpha <= 0.0 {
            return;
        }
        let Some(shape) = path(&fill.shape, Affine::IDENTITY) else {
            return;
        };
        surface.push_transform(&transform(fill.transform));
        surface.set_fill(Some(krilla::paint::Fill {
            paint: colour.into(),
            opacity: opacity(alpha),
            rule: rule(fill.fill),
        }));
        surface.set_stroke(None);
        surface.draw_path(&shape);
        surface.pop();
    }

    fn image(&mut self, image: &ImageData) -> Option<Image> {
        self.images
            .entry(image.data.id())
            .or_insert_with(|| {
                let (w, h) = (image.width, image.height);
                let mut rgba = image.data.data().get(..(w * h * 4) as usize)?.to_vec();
                for px in rgba.as_chunks_mut::<4>().0 {
                    if image.format == ImageFormat::Bgra8 {
                        px.swap(0, 2);
                    }
                    if image.alpha_type == ImageAlphaType::AlphaPremultiplied && px[3] > 0 {
                        let a = u32::from(px[3]);
                        for c in &mut px[..3] {
                            *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                        }
                    }
                }
                Some(Image::from_rgba8(rgba, w, h))
            })
            .clone()
    }

    fn face(&mut self, font: &FontData, coords: &[i16]) -> Option<&Face> {
        self.faces
            .entry((font.data.id(), font.index, coords.to_vec()))
            .or_insert_with(|| {
                let bytes = font.data.data();
                let parsed = FontRef::from_index(bytes, font.index).ok()?;
                let text = reverse_cmap(&parsed);
                let axes = user_coords(&parsed, coords);
                let data: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(font.data.clone());
                let font = Font::new_variable(data.into(), font.index, &axes)?;
                Some(Face { font, text })
            })
            .as_ref()
    }

    fn glyphs(&mut self, surface: &mut Surface, run: &GlyphRunCommand, visible: Option<f32>) {
        let Some((colour, alpha)) = solid(&run.brush) else {
            return;
        };
        let alpha = alpha * run.brush_alpha;
        let size = run.font_size;
        if alpha <= 0.0 || size <= 0.0 || run.glyphs.is_empty() {
            return;
        }
        let Some(face) = self.face(&run.font_data, &run.normalized_coords) else {
            return;
        };
        let (font, map) = (face.font.clone(), &face.text);
        surface.set_fill(Some(krilla::paint::Fill {
            paint: colour.into(),
            opacity: opacity(alpha),
            rule: FillRule::NonZero,
        }));
        surface.set_stroke(None);
        // One draw a baseline: krilla places glyphs by their advances.
        for line in run.glyphs.chunk_by(|a, b| a.y == b.y) {
            let (x0, y0) = (line[0].x, line[0].y);
            let at = run.transform * kurbo::Point::new(f64::from(x0), f64::from(y0));
            if visible.is_some_and(|h| at.y < 0.0 || at.y >= f64::from(h)) {
                continue;
            }
            let mut text = String::new();
            let glyphs: Vec<KrillaGlyph> = line
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    let next = line.get(i + 1).map_or(g.x, |n| n.x);
                    let start = text.len();
                    if let Some(c) = map.get(&g.id) {
                        text.push(*c);
                    }
                    KrillaGlyph::new(
                        GlyphId::new(g.id),
                        (next - g.x) / size,
                        0.0,
                        0.0,
                        0.0,
                        start..text.len(),
                        None,
                    )
                })
                .collect();
            // A slanted face made up (`glyph_transform`) slants about the
            // baseline.
            let slant = run.glyph_transform.map_or(Affine::IDENTITY, |t| {
                let t = Affine::new({
                    let [a, b, c, d, _, _] = t.as_coeffs();
                    [a, b, c, d, 0.0, 0.0]
                });
                Affine::translate((f64::from(x0), f64::from(y0)))
                    * t
                    * Affine::translate((-f64::from(x0), -f64::from(y0)))
            });
            surface.push_transform(&transform(run.transform * slant));
            surface.draw_glyphs(
                Point::from_xy(x0, y0),
                &glyphs,
                font.clone(),
                &text,
                size,
                false,
            );
            surface.pop();
        }
    }
}

fn stroke_(surface: &mut Surface, stroke: &StrokeCommand) {
    let Some((colour, alpha)) = solid(&stroke.brush) else {
        return;
    };
    let Some(shape) = path(&stroke.shape, Affine::IDENTITY) else {
        return;
    };
    let style = &stroke.style;
    let dash = (!style.dash_pattern.is_empty()).then(|| StrokeDash {
        array: style.dash_pattern.iter().map(|d| *d as f32).collect(),
        offset: style.dash_offset as f32,
    });
    surface.push_transform(&transform(stroke.transform));
    surface.set_fill(None);
    surface.set_stroke(Some(krilla::paint::Stroke {
        paint: colour.into(),
        width: style.width as f32,
        miter_limit: style.miter_limit as f32,
        line_cap: match style.start_cap {
            kurbo::Cap::Butt => LineCap::Butt,
            kurbo::Cap::Round => LineCap::Round,
            kurbo::Cap::Square => LineCap::Square,
        },
        line_join: match style.join {
            kurbo::Join::Bevel => LineJoin::Bevel,
            kurbo::Join::Miter => LineJoin::Miter,
            kurbo::Join::Round => LineJoin::Round,
        },
        opacity: opacity(alpha),
        dash,
    }));
    surface.draw_path(&shape);
    surface.set_stroke(None);
    surface.pop();
}

/// The character each glyph of `font` is mapped from; the lowest where
/// several are.
fn reverse_cmap(font: &FontRef) -> HashMap<u32, char> {
    let mut text: HashMap<u32, char> = HashMap::new();
    let Ok(cmap) = font.cmap() else {
        return text;
    };
    let glyphs = font
        .maxp()
        .map_or(u32::from(u16::MAX), |m| u32::from(m.num_glyphs()));
    let limits = read_fonts::tables::cmap::CmapIterLimits {
        max_char: 0x10_FFFF,
        glyph_count: glyphs,
    };
    for record in cmap.encoding_records() {
        let Ok(subtable) = record.subtable(cmap.offset_data()) else {
            continue;
        };
        for (c, glyph) in subtable.iter_with_limits(limits) {
            let Some(c) = char::from_u32(c) else { continue };
            text.entry(glyph.to_u32())
                .and_modify(|had| *had = (*had).min(c))
                .or_insert(c);
        }
    }
    text
}

/// A variable face's normalised coordinates as its axes' values, which
/// krilla takes (its `avar` left aside: the instance drawn is near).
fn user_coords(font: &FontRef, coords: &[i16]) -> Vec<(Tag, f32)> {
    let Ok(fvar) = font.fvar() else {
        return Vec::new();
    };
    let Ok(axes) = fvar.axes() else {
        return Vec::new();
    };
    axes.iter()
        .zip(coords)
        .map(|(axis, n)| {
            let n = f32::from(*n) / 16384.0;
            let (min, default, max) = (
                axis.min_value().to_f32(),
                axis.default_value().to_f32(),
                axis.max_value().to_f32(),
            );
            let value = if n >= 0.0 {
                default + n * (max - default)
            } else {
                default + n * (default - min)
            };
            (Tag::new(&axis.axis_tag().to_be_bytes()), value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Body;

    /// A4's printable height at GTK's margins, pixels.
    fn a4_page() -> f32 {
        (841.89 - 36.0) / PT - FOOTER
    }

    fn mail(body: Body, images: Vec<(String, Vec<u8>)>) -> PrintMail {
        PrintMail {
            from: "Claire Dumas".into(),
            address: "claire@exemple.example".into(),
            date: "3 décembre 2026, 14:00".into(),
            lines: vec![("À".into(), "Alex Martin".into())],
            body,
            parts: Vec::new(),
            images,
        }
    }

    fn column_of(mails: Vec<PrintMail>, fonts: &FontContext) -> Column {
        let width = (595.28 - 36.0) / PT;
        let pane = Pane {
            fonts,
            width: width.floor() as u32,
            scale: 1.0,
        };
        stack(
            1,
            &top_page("alex@exemple.example", "Plan", "2 mails"),
            mails,
            &pane,
            width,
        )
    }

    /// Every scene of the column, whole.
    fn scenes(column: &mut Column) -> Vec<Scene> {
        column
            .parts
            .iter_mut()
            .map(|p| {
                let (_, h) = p.doc.size();
                p.doc.record(0.0, h)
            })
            .collect()
    }

    #[test]
    fn two_mails_at_a4_never_cut_through_a_line() {
        let fonts = super::super::fonts::context();
        let long: String = (1..=80)
            .map(|i| {
                format!(
                    "<p style=\"font-size:{}px\">Ligne {i} du plan de lancement.</p>",
                    12 + i % 9
                )
            })
            .collect();
        let column = column_of(
            vec![
                mail(Body::Html(long), Vec::new()),
                mail(Body::Text("Merci.\n\nÀ demain.".into()), Vec::new()),
            ],
            &fonts,
        );
        let cuts = cut(column.height, a4_page(), &column.whole);
        assert!(cuts.len() >= 4, "three pages or more: {cuts:?}");
        let lines: Vec<&(f32, f32)> = column.whole.iter().filter(|(a, b)| b - a < 60.0).collect();
        assert!(lines.len() > 80, "the lines are known: {}", lines.len());
        for at in &cuts {
            for (a, b) in &lines {
                assert!(
                    !(a + 0.01 < *at && *at < b - 0.01),
                    "a cut at {at} crosses {a}..{b}"
                );
            }
        }
        for pair in cuts.windows(2) {
            assert!(
                pair[1] - pair[0] <= a4_page() + 0.01,
                "a page's height: {pair:?}"
            );
        }
    }

    #[test]
    fn the_print_is_light_and_draws_the_images_shown_only() {
        let fonts = super::super::fonts::context();
        // Its own dark styles are for a dark window, not for paper.
        let dark = "<style>@media (prefers-color-scheme: dark){body{background:#000;color:#fff}}</style>\
            <p>Texte</p><img src=\"https://cdn.exemple.example/shown.png\" width=\"40\" height=\"40\">\
            <img src=\"https://cdn.exemple.example/blocked.png\" width=\"40\" height=\"40\">";
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let shown = vec![("https://cdn.exemple.example/shown.png".to_owned(), png)];
        let mut column = column_of(vec![mail(Body::Html(dark.into()), shown)], &fonts);
        let mut images = Vec::new();
        for scene in scenes(&mut column) {
            for command in &scene.commands {
                match command {
                    RenderCommand::GlyphRun(run) => {
                        let (c, _) = solid(&run.brush).expect("solid ink");
                        let [r, g, b] = [c.red(), c.green(), c.blue()];
                        assert!(
                            r < 0x80 && g < 0x80 && b < 0x80,
                            "dark ink on paper: {r} {g} {b}"
                        );
                    }
                    RenderCommand::Fill(fill) => match &fill.brush {
                        Paint::Image(brush) => images.push(brush.image.data.data()[..3].to_vec()),
                        brush => {
                            let (c, a) =
                                solid(brush).unwrap_or((rgb::Color::new(255, 255, 255), 0.0));
                            let area = fill.shape.bounding_box().area();
                            let dark = c.red() < 0x40 && c.green() < 0x40 && c.blue() < 0x40;
                            assert!(!(dark && a > 0.5 && area > 10_000.0), "no dark page");
                        }
                    },
                    _ => {}
                }
            }
        }
        // The image shown, drawn; the blocked one, its grey placeholder.
        images.sort();
        assert_eq!(images, vec![vec![200, 30, 30], vec![0xe3, 0xe6, 0xee]]);
    }

    #[test]
    fn a_cut_falls_between_lines_never_through_one() {
        // Lines of 20 from 0; a page of 50 cuts at 40, then 80.
        let lines: Vec<(f32, f32)> = (0..10)
            .map(|i| (i as f32 * 20.0, i as f32 * 20.0 + 20.0))
            .collect();
        assert_eq!(
            cut(200.0, 50.0, &lines),
            vec![0.0, 40.0, 80.0, 120.0, 160.0, 200.0]
        );
        // An image taller than a page is cut where it must.
        assert_eq!(
            cut(120.0, 50.0, &[(0.0, 120.0)]),
            vec![0.0, 50.0, 100.0, 120.0]
        );
    }
}
