//! Spike 10, the text-extraction worker (CONT-56). Runs as its own process
//! under rlimits set by its parent; prints one status line, then the text,
//! capped at 2 MB. `--no-checks` drops our own checks, to show what the
//! rlimits alone catch.

use std::io::{Read, Write};

const CAP: usize = 2 << 20;
/// Archive limits: total declared size, ratio, entries.
const MAX_TOTAL: u64 = 200 << 20;
const MAX_RATIO: u64 = 100;
const MAX_ENTRIES: usize = 10_000;
const MAX_PIXELS: u64 = 40_000_000;

fn docx(path: &str, checks: bool) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("not a zip: {e}"))?;
    if checks {
        if z.len() > MAX_ENTRIES {
            return Err(format!("refused: {} entries", z.len()));
        }
        let mut total = 0u64;
        for i in 0..z.len() {
            let e = z.by_index_raw(i).map_err(|e| e.to_string())?;
            total += e.size();
            if e.compressed_size() > 0 && e.size() / e.compressed_size().max(1) > MAX_RATIO {
                return Err(format!("refused: zip bomb ({} → {} bytes, ratio {})", e.compressed_size(), e.size(), e.size() / e.compressed_size().max(1)));
            }
        }
        if total > MAX_TOTAL {
            return Err(format!("refused: {total} bytes once unpacked"));
        }
    }
    let mut xml = String::new();
    let e = z.by_name("word/document.xml").map_err(|e| e.to_string())?;
    if checks {
        // Declared sizes can lie: read at most the cap plus one byte.
        e.take(MAX_TOTAL + 1).read_to_string(&mut xml).map_err(|e| e.to_string())?;
    } else {
        let mut e = e;
        e.read_to_string(&mut xml).map_err(|e| e.to_string())?;
    }
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut out = String::new();
    loop {
        match r.read_event() {
            Ok(quick_xml::events::Event::Text(t)) => {
                out.push_str(&t.into_inner());
                out.push(' ');
                if out.len() > CAP {
                    break;
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    Ok(out)
}

fn image(path: &str, checks: bool) -> Result<String, String> {
    let d = imagesize::size(path).map_err(|e| format!("not an image: {e:?}"))?;
    let px = d.width as u64 * d.height as u64;
    if checks && px > MAX_PIXELS {
        return Err(format!("refused: image {}×{} not decoded", d.width, d.height));
    }
    // What a careless decoder does: allocate the pixels.
    let v = vec![0u8; (px * 4) as usize];
    std::hint::black_box(&v);
    Err("image only: no text without OCR".into())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = &a[1];
    let checks = !a.iter().any(|x| x == "--no-checks");
    let r = if path.ends_with(".pdf") {
        std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| pdf_extract::extract_text_from_mem(&b).map_err(|e| format!("pdf: {e}")))
    } else if path.ends_with(".docx") {
        docx(path, checks)
    } else {
        image(path, checks)
    };
    let mut o = std::io::stdout().lock();
    match r {
        Ok(t) => {
            let t: String = t.chars().take(CAP).collect();
            let _ = writeln!(o, "ok {}", t.len());
            let _ = o.write_all(t.as_bytes());
        }
        Err(e) => {
            let _ = writeln!(o, "marked {e}");
        }
    }
}
