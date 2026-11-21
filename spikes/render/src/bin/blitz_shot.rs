//! blitz_shot PAGE.html OUT.png light|dark : one screenshot, and its timings
//! and refused fetches as one JSON line.
use hocus_owl_spike_render::blitz::{write_png, Doc};
use peniko::Color;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let html = std::fs::read_to_string(&a[1]).unwrap();
    let dark = a[3] == "dark";
    let t = std::time::Instant::now();
    let mut doc = Doc::load(&html, 656, 900, 1.0, dark);
    let bg = if dark { Color::from_rgb8(0x16, 0x1a, 0x26) } else { Color::from_rgb8(0xf4, 0xf5, 0xf8) };
    let (rgba, w, h) = doc.paint(2400, bg);
    let total = t.elapsed().as_secs_f64() * 1e3;
    write_png(std::path::Path::new(&a[2]), &rgba, w, h);
    let refused = doc.net.refused.lock().unwrap().clone();
    let times: Vec<String> = doc.times.iter().map(|(k, v)| format!("\"{k}\":{v:.1}")).collect();
    println!("{{\"engine\":\"blitz\",\"page\":\"{}\",\"height\":{},\"total_ms\":{total:.1},{},\"served\":{},\"refused\":{:?}}}",
        a[1], doc.height, times.join(","), doc.net.served.lock().unwrap(), refused);
}
