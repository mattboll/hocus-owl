//! Spike 10, hostile attachments (CONT-56): the mail is indexed first; its
//! attachment's text comes from the `extract` worker under rlimits and a
//! timeout. Whatever the worker does, the mail stays found and the
//! attachment gets a status.
//!
//! bombs <scratch dir>

use rusqlite::{Connection, params};
use std::io::Write;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const AS_LIMIT: u64 = 1 << 30;
const CPU_SECS: u64 = 10;
const WALL: Duration = Duration::from_secs(15);

/// A PDF from its objects, with a correct cross-reference table.
fn pdf(objs: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn stream(dict: &str, body: &[u8]) -> String {
    format!("<< {dict} /Length {} >>\nstream\n{}\nendstream", body.len(), String::from_utf8_lossy(body))
}

fn make_files(d: &Path) -> Vec<(PathBuf, &'static str)> {
    std::fs::create_dir_all(d).unwrap();
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    // A plain PDF with French text (WinAnsi: \351 is é).
    let normal = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        font.into(),
        stream("", b"BT /F1 14 Tf 72 760 Td (Diagnostic de performance \\351nerg\\351tique, maison) Tj ET"),
    ]);
    std::fs::write(d.join("diagnostic.pdf"), normal).unwrap();
    // A form XObject that draws itself: endless recursion.
    let rec = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /XObject << /Fm0 5 0 R >> /Font << /F1 4 0 R >> >> /Contents 6 0 R >>".into(),
        font.into(),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 595 842] /Resources << /XObject << /Fm0 5 0 R >> /Font << /F1 4 0 R >> >>", b"BT /F1 9 Tf 10 10 Td (loop) Tj ET /Fm0 Do"),
        stream("", b"/Fm0 Do"),
    ]);
    std::fs::write(d.join("recursive.pdf"), rec).unwrap();
    // A docx whose document.xml is 1 GiB once unpacked.
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("bomb.docx")).unwrap());
        z.start_file("word/document.xml", opts).unwrap();
        z.write_all(b"<w:document><w:body><w:p><w:r><w:t>").unwrap();
        let chunk = vec![b'a'; 1 << 20];
        for _ in 0..1024 {
            z.write_all(&chunk).unwrap();
        }
        z.write_all(b"</w:t></w:r></w:p></w:body></w:document>").unwrap();
        z.finish().unwrap();
    }
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("rapport.docx")).unwrap());
        z.start_file("word/document.xml", opts).unwrap();
        z.write_all("<w:document><w:body><w:p><w:r><w:t>Rapport annuel de l’association, été 2025</w:t></w:r></w:p></w:body></w:document>".as_bytes()).unwrap();
        z.finish().unwrap();
    }
    // A PNG whose header claims 100,000 × 100,000 pixels.
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend(100_000u32.to_be_bytes());
    png.extend(100_000u32.to_be_bytes());
    png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(d.join("huge.png"), png).unwrap();
    vec![
        (d.join("diagnostic.pdf"), ""),
        (d.join("rapport.docx"), ""),
        (d.join("recursive.pdf"), ""),
        (d.join("bomb.docx"), ""),
        (d.join("bomb.docx"), "--no-checks"),
        (d.join("huge.png"), ""),
        (d.join("huge.png"), "--no-checks"),
    ]
}

fn extract(worker: &Path, file: &Path, flag: &str) -> (String, Option<String>, u128) {
    let mut c = Command::new(worker);
    c.arg(file);
    if !flag.is_empty() {
        c.arg(flag);
    }
    // SAFETY: setrlimit is async-signal-safe; runs between fork and exec.
    unsafe {
        c.pre_exec(|| {
            let mem = libc::rlimit { rlim_cur: AS_LIMIT, rlim_max: AS_LIMIT };
            libc::setrlimit(libc::RLIMIT_AS, &mem);
            let cpu = libc::rlimit { rlim_cur: CPU_SECS, rlim_max: CPU_SECS };
            libc::setrlimit(libc::RLIMIT_CPU, &cpu);
            Ok(())
        });
    }
    let t = Instant::now();
    let mut ch = c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let out = std::thread::spawn({
        let mut so = ch.stdout.take().unwrap();
        move || {
            let mut v = Vec::new();
            let _ = std::io::Read::read_to_end(&mut so, &mut v);
            v
        }
    });
    let status = loop {
        if let Some(s) = ch.try_wait().unwrap() {
            break Some(s);
        }
        if t.elapsed() > WALL {
            let _ = ch.kill();
            let _ = ch.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let ms = t.elapsed().as_millis();
    let out = String::from_utf8_lossy(&out.join().unwrap()).into_owned();
    match status {
        None => ("killed after the wall-clock timeout".into(), None, ms),
        Some(s) if s.signal().is_some() => (format!("worker died (signal {})", s.signal().unwrap()), None, ms),
        Some(_) => {
            let (head, text) = out.split_once('\n').unwrap_or((&out, ""));
            if let Some(n) = head.strip_prefix("ok ") {
                (format!("text extracted ({n} bytes)"), Some(text.to_owned()), ms)
            } else {
                (head.trim_start_matches("marked ").to_owned(), None, ms)
            }
        }
    }
}

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("bombs <dir>"));
    let files = make_files(&root.join("files"));
    let worker = std::env::current_exe().unwrap().with_file_name("extract");
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE mails(id INTEGER PRIMARY KEY, subject TEXT);
         CREATE TABLE attachments(mail INTEGER, name TEXT, status TEXT);
         CREATE VIRTUAL TABLE fts USING fts5(subject, att_text, tokenize='unicode61 remove_diacritics 2');",
    )
    .unwrap();
    println!("| attachment | our checks | worker | time | mail found by its subject | attachment's status |");
    for (i, (f, flag)) in files.iter().enumerate() {
        let id = i as i64 + 1;
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let subject = format!("Votre dossier {id}, pièce jointe {name}");
        // The mail first: indexed whatever the attachment does.
        db.execute("INSERT INTO mails VALUES (?1, ?2)", params![id, subject]).unwrap();
        db.execute("INSERT INTO fts(rowid, subject, att_text) VALUES (?1, ?2, '')", params![id, owl_spike_store::text::fold(&subject)]).unwrap();
        let (status, text, ms) = extract(&worker, f, flag);
        db.execute("INSERT INTO attachments VALUES (?1, ?2, ?3)", params![id, name, status]).unwrap();
        if let Some(t) = &text {
            db.execute("UPDATE fts SET att_text = ?2 WHERE rowid = ?1", params![id, owl_spike_store::text::fold(t)]).unwrap();
        }
        let found: i64 = db.query_row("SELECT count(*) FROM fts WHERE fts MATCH ?1 AND rowid = ?2", params![format!("dossier AND \"{id}\""), id], |r| r.get(0)).unwrap();
        let st: String = db.query_row("SELECT status FROM attachments WHERE mail = ?1", params![id], |r| r.get(0)).unwrap();
        println!("| {name} | {} | {status} | {ms} ms | {} | {st} |", if flag.is_empty() { "on" } else { "off" }, if found == 1 { "yes" } else { "NO" });
    }
    let energie: i64 = db.query_row("SELECT count(*) FROM fts WHERE fts MATCH 'energetique'", [], |r| r.get(0)).unwrap();
    let ete: i64 = db.query_row("SELECT count(*) FROM fts WHERE fts MATCH 'ete AND association'", [], |r| r.get(0)).unwrap();
    println!("\nsearch in attachments' text: `energetique` finds {energie} mail(s); `ete association` finds {ete}");
    println!("this process survived every case.");
}
