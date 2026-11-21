//! Spike 5's reader process: Blitz, no network, driven over stdin/stdout.
//! It runs inside its own network namespace (the viewer starts it with
//! `unshare -r -n`). Commands, one per line:
//!   load PATH WIDTH light|dark  → "frame W H PARSE LAYOUT PAINT\n" + W*H*4 bytes RGBA
//!   click X Y                   → "link HREF\n" or "none\n"
//!   select X0 Y0 X1 Y1          → "text JSON\n" then a frame
//!   linkbox                     → "box X Y W H\n" (the first link, for the test)
use blitz_dom::local_name;
use hocus_owl_spike_render::blitz::Doc;
use peniko::Color;
use std::io::{BufRead, Write};

fn frame(doc: &mut Doc, dark: bool, out: &mut impl Write) {
    let bg = if dark { Color::from_rgb8(0x16, 0x1a, 0x26) } else { Color::from_rgb8(0xf4, 0xf5, 0xf8) };
    let (rgba, w, h) = doc.paint(4000, bg);
    let t = |k: &str| doc.times.iter().rev().find(|(n, _)| *n == k).map(|(_, v)| *v).unwrap_or(0.0);
    writeln!(out, "frame {w} {h} {:.1} {:.1} {:.1}", t("parse_ms"), t("style_layout_ms"), t("paint_ms")).unwrap();
    out.write_all(&rgba).unwrap();
    out.flush().unwrap();
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut doc: Option<Doc> = None;
    let mut dark = false;
    for line in stdin.lock().lines() {
        let line = line.unwrap();
        let a: Vec<&str> = line.split_whitespace().collect();
        match a.first().copied() {
            Some("load") => {
                let html = std::fs::read_to_string(a[1]).unwrap();
                dark = a[3] == "dark";
                let mut d = Doc::load(&html, a[2].parse().unwrap(), 900, 1.0, dark);
                frame(&mut d, dark, &mut out);
                doc = Some(d);
            }
            Some("click") => {
                let d = doc.as_ref().unwrap();
                let (x, y): (f32, f32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
                let base = d.doc.as_ref();
                let mut href = None;
                let mut id = base.hit(x, y).map(|h| h.node_id);
                while let Some(n) = id.and_then(|i| base.get_node(i)) {
                    if n.element_data().is_some_and(|e| e.name.local == local_name!("a")) {
                        href = n.attr(local_name!("href")).map(str::to_string);
                        break;
                    }
                    id = n.parent;
                }
                match href {
                    Some(h) => writeln!(out, "link {h}").unwrap(),
                    None => writeln!(out, "none").unwrap(),
                }
                out.flush().unwrap();
            }
            Some("select") => {
                let d = doc.as_mut().unwrap();
                let p: Vec<f32> = a[1..5].iter().map(|v| v.parse().unwrap()).collect();
                let text = {
                    let base = d.doc.as_mut();
                    match (base.find_text_position(p[0], p[1]), base.find_text_position(p[2], p[3])) {
                        (Some((an, ao)), Some((fnode, fo))) => {
                            base.set_text_selection(an, ao, fnode, fo);
                            base.get_selected_text().unwrap_or_default()
                        }
                        _ => String::new(),
                    }
                };
                writeln!(out, "text {}", text.replace('\\', "\\\\").replace('\n', "\\n")).unwrap();
                frame(d, dark, &mut out);
            }
            Some("linkbox") => {
                let d = doc.as_ref().unwrap();
                let base = d.doc.as_ref();
                let found = base.query_selector("a").ok().flatten().and_then(|i| base.get_node(i));
                match found {
                    Some(n) => {
                        let p = n.absolute_position(0.0, 0.0);
                        let s = n.final_layout().size;
                        writeln!(out, "box {} {} {} {}", p.x, p.y, s.width, s.height).unwrap();
                    }
                    None => writeln!(out, "none").unwrap(),
                }
                out.flush().unwrap();
            }
            _ => {}
        }
    }
}
