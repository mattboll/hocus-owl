//! PDF through pdf-extract (MIT). A recursive form overflows its stack
//! (spike 10): only this process dies, which is why it is one.

use super::Found;

pub fn text(part: &[u8]) -> Found {
    match pdf_extract::extract_text_from_mem(part) {
        Ok(text) => Found::Text(text),
        // Encrypted, damaged, or a kind of PDF it does not read.
        Err(_) => Found::NoText("pdf not read".to_owned()),
    }
}
