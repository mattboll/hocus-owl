//! Blitz, with no network: our provider answers `data:` URLs from the bytes
//! the cleaning step put there and refuses everything else, writing each
//! refused URL down (the "request attempts" of spike 5).

use anyrender::{render_to_buffer, PaintScene as _};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use base64::Engine as _;
use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_paint::paint_scene;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use peniko::kurbo::Rect;
use peniko::{Color, Fill};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Default)]
pub struct LocalOnly {
    pub refused: Mutex<Vec<String>>,
    pub served: Mutex<usize>,
}

fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    if meta.ends_with(";base64") {
        base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()
    } else {
        Some(data.as_bytes().to_vec())
    }
}

impl NetProvider for LocalOnly {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        if request.url.scheme() == "data" {
            if let Some(bytes) = decode_data_url(&url) {
                *self.served.lock().unwrap() += 1;
                handler.bytes(url, Bytes::from(bytes));
                return;
            }
        }
        // Refused: answered with nothing at once. A dropped handler leaves a
        // stylesheet "pending" and the document is never laid out.
        self.refused.lock().unwrap().push(url.clone());
        handler.bytes(url, Bytes::new());
    }
}

pub struct Doc {
    pub doc: HtmlDocument,
    pub net: Arc<LocalOnly>,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub times: Vec<(&'static str, f64)>,
}

impl Doc {
    pub fn load(html: &str, width: u32, view_height: u32, scale: f32, dark: bool) -> Doc {
        let t0 = Instant::now();
        let net = Arc::new(LocalOnly::default());
        let mut doc = HtmlDocument::from_html(
            html,
            DocumentConfig {
                // Without a base that can resolve relative URLs, Blitz panics on
                // them (found on the raw attack mail): give it one that leads
                // nowhere; our provider refuses it like any other.
                base_url: Some("hocus-owl://mail/".to_string()),
                net_provider: Some(Arc::clone(&net) as _),
                viewport: Some(Viewport::new(
                    (width as f32 * scale) as u32,
                    (view_height as f32 * scale) as u32,
                    scale,
                    if dark { ColorScheme::Dark } else { ColorScheme::Light },
                )),
                ..Default::default()
            },
        );
        let parsed = t0.elapsed().as_secs_f64() * 1e3;
        doc.as_mut().resolve(0.0);
        doc.as_mut().resolve(0.0);
        let laid = t0.elapsed().as_secs_f64() * 1e3;
        let h = doc.as_ref().root_element().final_layout().size.height.ceil() as u32;
        Doc { doc, net, width, height: h.max(1), scale, times: vec![("parse_ms", parsed), ("style_layout_ms", laid - parsed)] }
    }

    /// RGBA pixels of the top `max_h` CSS pixels.
    pub fn paint(&mut self, max_h: u32, bg: Color) -> (Vec<u8>, u32, u32) {
        let t = Instant::now();
        let w = (self.width as f32 * self.scale) as u32;
        let h = (self.height.min(max_h) as f32 * self.scale) as u32;
        let scale = self.scale as f64;
        let doc = self.doc.as_mut();
        let buf = render_to_buffer::<VelloCpuImageRenderer, _>(
            |scene| {
                scene.fill(Fill::NonZero, Default::default(), bg, Default::default(), &Rect::new(0.0, 0.0, w as f64, h as f64));
                paint_scene(scene, doc, scale, w, h, 0, 0);
            },
            w,
            h,
        );
        self.times.push(("paint_ms", t.elapsed().as_secs_f64() * 1e3));
        (buf, w, h)
    }
}

pub fn write_png(path: &std::path::Path, rgba: &[u8], w: u32, h: u32) {
    let f = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}
