//! Attachments for the text worker's tests (CONT-56, spike 10), made here
//! byte by byte: spike 10's files (a French PDF, a DOCX, a PDF whose form
//! draws itself, a DOCX that unpacks to 1 GiB, a PNG that claims 100,000 ×
//! 100,000 pixels), the other formats the worker reads, and a mail that
//! carries one. Zips are written by hand: deflate's stored blocks for
//! ordinary entries, and for the bomb a fixed-Huffman stream of 258-byte
//! matches, cheap to make, which no compressor would need to run.

use crate::gmail_layer::base64_encode;

/// spike 10's `diagnostic.pdf`: French text, WinAnsi (`\351` is é).
pub fn diagnostic_pdf() -> Vec<u8> {
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        FONT.into(),
        stream("", b"BT /F1 14 Tf 72 760 Td (Diagnostic de performance \\351nerg\\351tique, maison) Tj ET"),
    ])
}

/// spike 10's `recursive.pdf`: a form XObject that draws itself.
pub fn recursive_pdf() -> Vec<u8> {
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /XObject << /Fm0 5 0 R >> /Font << /F1 4 0 R >> >> /Contents 6 0 R >>".into(),
        FONT.into(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 595 842] /Resources << /XObject << /Fm0 5 0 R >> /Font << /F1 4 0 R >> >>",
            b"BT /F1 9 Tf 10 10 Td (loop) Tj ET /Fm0 Do",
        ),
        stream("", b"/Fm0 Do"),
    ])
}

const FONT: &str =
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";

/// A PDF from its objects, with a right cross-reference table.
fn pdf(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn stream(dict: &str, body: &[u8]) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{}\nendstream",
        body.len(),
        String::from_utf8_lossy(body)
    )
}

/// spike 10's `rapport.docx`.
pub fn rapport_docx() -> Vec<u8> {
    docx("Rapport annuel de l’association, été 2025")
}

/// A DOCX whose one paragraph is `text`, split across two runs mid-word.
pub fn docx(text: &str) -> Vec<u8> {
    let cut = text.char_indices().nth(3).map_or(text.len(), |(i, _)| i);
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body><w:p><w:r><w:t>{}</w:t></w:r><w:r><w:t>{}</w:t></w:r></w:p></w:body></w:document>",
        xml_escape(&text[..cut]),
        xml_escape(&text[cut..])
    );
    zip(&[
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes()),
        ("word/document.xml", body.as_bytes()),
    ])
}

/// A PPTX, one slide a text.
pub fn pptx(slides: &[&str]) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), CONTENT_TYPES.into()),
        (
            "ppt/presentation.xml".into(),
            b"<p:presentation xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"/>"
                .to_vec(),
        ),
    ];
    for (i, text) in slides.iter().enumerate() {
        entries.push((
            format!("ppt/slides/slide{}.xml", i + 1),
            format!(
                "<p:sld xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" \
                 xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><p:cSld>\
                 <p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{}</a:t></a:r></a:p></p:txBody>\
                 </p:sp></p:spTree></p:cSld></p:sld>",
                xml_escape(text)
            )
            .into_bytes(),
        ));
    }
    let refs: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    zip(&refs)
}

/// An ODT whose one paragraph is `text`.
pub fn odt(text: &str) -> Vec<u8> {
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\">\
         <office:body><office:text><text:p>{}</text:p></office:text></office:body>\
         </office:document-content>",
        xml_escape(text)
    );
    zip(&[
        ("mimetype", b"application/vnd.oasis.opendocument.text"),
        ("content.xml", content.as_bytes()),
        ("META-INF/manifest.xml", MANIFEST.as_bytes()),
    ])
}

/// An XLSX with one sheet, one row of these cells, as inline strings.
pub fn xlsx(cells: &[&str]) -> Vec<u8> {
    let row: String = cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "<c r=\"{}1\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                char::from(b'A' + i as u8),
                xml_escape(c)
            )
        })
        .collect();
    let sheet = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
         <sheetData><row r=\"1\">{row}</row></sheetData></worksheet>"
    );
    zip(&[
        (
            "[Content_Types].xml",
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
              <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
              <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
              <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
              <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
              <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
              </Types>",
        ),
        (
            "_rels/.rels",
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
              <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
              <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
              </Relationships>",
        ),
        (
            "xl/workbook.xml",
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
              <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
              xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
              <sheets><sheet name=\"Feuille1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
        ),
        (
            "xl/_rels/workbook.xml.rels",
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
              <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
              <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
              </Relationships>",
        ),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ])
}

/// An ODS with one sheet, one row of these cells.
pub fn ods(cells: &[&str]) -> Vec<u8> {
    let row: String = cells
        .iter()
        .map(|c| {
            format!(
                "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
                xml_escape(c)
            )
        })
        .collect();
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\">\
         <office:body><office:spreadsheet><table:table table:name=\"Feuille1\">\
         <table:table-row>{row}</table:table-row></table:table></office:spreadsheet></office:body>\
         </office:document-content>"
    );
    zip(&[
        (
            "mimetype",
            b"application/vnd.oasis.opendocument.spreadsheet",
        ),
        ("content.xml", content.as_bytes()),
        ("META-INF/manifest.xml", MANIFEST.as_bytes()),
    ])
}

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
    <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>";

const MANIFEST: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
    <manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" \
    manifest:version=\"1.2\"><manifest:file-entry manifest:full-path=\"/\" \
    manifest:media-type=\"application/vnd.oasis.opendocument.text\"/></manifest:manifest>";

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// spike 10's `bomb.docx`: `word/document.xml` unpacks to 1 GiB of `a`
/// from about 6.7 MB, a ratio of 158.
pub fn bomb_docx() -> Vec<u8> {
    let matches: u64 = (1 << 30) / 258;
    let size = 1 + 258 * matches;
    let mut bits = Bits::default();
    // One fixed-Huffman block, the last: `a`, then `matches` times
    // "258 bytes back 1".
    bits.put(1, 1);
    bits.put(1, 2);
    bits.code(0x30 + u32::from(b'a'), 8);
    for _ in 0..matches {
        // Length 258 is code 285, distance 1 is code 0.
        bits.code(0xC5, 8);
        bits.code(0, 5);
    }
    bits.code(0, 7);
    // Its CRC is never checked: the archive is refused before any entry
    // is read, and nothing reads 1 GiB to find it wrong.
    zip_entries(&[Entry {
        name: "word/document.xml",
        data: bits.finish(),
        size,
        crc: 0,
    }])
}

/// spike 10's `huge.png`: a header claiming 100,000 × 100,000 pixels.
pub fn huge_png() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend(100_000u32.to_be_bytes());
    png.extend(100_000u32.to_be_bytes());
    png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    png
}

/// A mail from `from` with a line of text and one attachment, base64.
pub fn mail_with(subject: &str, from: &str, name: &str, mime_type: &str, part: &[u8]) -> Vec<u8> {
    let encoded = base64_encode(part);
    let mut lines = String::new();
    for chunk in encoded.as_bytes().chunks(76) {
        lines.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        lines.push_str("\r\n");
    }
    format!(
        "From: {from}\r\nTo: moi@example.com\r\nSubject: {subject}\r\n\
         Date: Sat, 21 Nov 2026 09:00:00 +0000\r\nMessage-ID: <{name}@example.com>\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n\
         --b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nVoici la pièce jointe.\r\n\
         --b1\r\nContent-Type: {mime_type}; name=\"{name}\"\r\n\
         Content-Disposition: attachment; filename=\"{name}\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{lines}--b1--\r\n"
    )
    .into_bytes()
}

/// A zip of these entries, each deflated in stored blocks.
pub fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let entries: Vec<Entry<'_>> = entries
        .iter()
        .map(|(name, data)| Entry {
            name,
            data: stored_deflate(data),
            size: data.len() as u64,
            crc: crc32(data),
        })
        .collect();
    zip_entries(&entries)
}

struct Entry<'a> {
    name: &'a str,
    /// Deflated.
    data: Vec<u8>,
    size: u64,
    crc: u32,
}

fn zip_entries(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let u16le = |v: usize| (v as u16).to_le_bytes();
    let u32le = |v: u64| (v as u32).to_le_bytes();
    for e in entries {
        let offset = out.len();
        // Version 2.0, no flag, deflate, 1980-01-01 00:00.
        let common = [
            &u16le(20)[..],
            &u16le(0),
            &u16le(8),
            &u16le(0),
            &u16le(0x21),
            &e.crc.to_le_bytes(),
            &u32le(e.data.len() as u64),
            &u32le(e.size),
            &u16le(e.name.len()),
            &u16le(0),
        ]
        .concat();
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(e.name.as_bytes());
        out.extend(&e.data);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(u16le(20));
        central.extend(&common);
        // Comment's length, disk, attributes, then where the entry starts.
        central.extend([0; 10]);
        central.extend(u32le(offset as u64));
        central.extend(e.name.as_bytes());
    }
    let at = out.len();
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend(u16le(entries.len()));
    out.extend(u16le(entries.len()));
    out.extend(u32le(central.len() as u64));
    out.extend(u32le(at as u64));
    out.extend([0; 2]);
    out
}

/// Deflate's stored blocks: the bytes as they are.
fn stored_deflate(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunks = data.chunks(0xFFFF).peekable();
    if chunks.peek().is_none() {
        out.extend([1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(chunk) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none()));
        let len = chunk.len() as u16;
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(chunk);
    }
    out
}

/// Deflate's bits: values least significant bit first, Huffman codes most
/// significant first.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    pending: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, n: u32) {
        self.pending |= u64::from(value) << self.count;
        self.count += n;
        while self.count >= 8 {
            self.bytes.push(self.pending as u8);
            self.pending >>= 8;
            self.count -= 8;
        }
    }

    fn code(&mut self, code: u32, n: u32) {
        self.put(code.reverse_bits() >> (32 - n), n);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.bytes.push(self.pending as u8);
        }
        self.bytes
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                crc >> 1 ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
