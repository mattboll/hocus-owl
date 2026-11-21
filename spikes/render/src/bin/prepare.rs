//! corpus/build/*.html → out/pages/<slug>.<engine view>.<theme>.html, the
//! pages every engine draws, and out/dropped/<slug>.txt.
use hocus_owl_spike_render::{clean, readview};
use std::collections::HashMap;
use std::path::Path;

const WIDTH: u32 = 656;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = root.join("corpus/build");
    let pages = root.join("out/pages");
    let dropped = root.join("out/dropped");
    std::fs::create_dir_all(&pages).unwrap();
    std::fs::create_dir_all(&dropped).unwrap();
    let mut entries: Vec<_> = std::fs::read_dir(&build).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "html")).collect();
    entries.sort();
    for p in entries {
        let slug = p.file_stem().unwrap().to_string_lossy().to_string();
        let raw = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).to_string();
        let mut parts = HashMap::new();
        let pdir = build.join(format!("{slug}.parts"));
        if pdir.is_dir() {
            for e in std::fs::read_dir(&pdir).unwrap().flatten() {
                parts.insert(e.file_name().to_string_lossy().to_string(), std::fs::read(e.path()).unwrap());
            }
        }
        let c = clean::clean(&raw, &parts);
        for (theme, t) in [("light", clean::Theme::Light), ("dark", clean::Theme::Dark)] {
            std::fs::write(pages.join(format!("{slug}.mail.{theme}.html")), clean::page(&c, t, WIDTH)).unwrap();
            std::fs::write(pages.join(format!("{slug}.read.{theme}.html")), readview::page(&c.body, theme == "dark", WIDTH)).unwrap();
        }
        let mut d = c.dropped.clone();
        d.sort();
        d.dedup();
        std::fs::write(dropped.join(format!("{slug}.txt")), d.join("\n")).unwrap();
        println!("{slug}: {} bytes raw, {} cleaned, {} kinds dropped{}", raw.len(), c.body.len(), d.len(), if c.declares_dark { ", declares dark" } else { "" });
    }
}
