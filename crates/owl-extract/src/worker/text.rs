//! Plain text and HTML attachments: decoded by their bytes (UTF-8, a
//! byte-order mark, else chardetng's guess), HTML reduced to what a reader
//! sees, as the mail's own HTML is (owl-mime, CONT-18).

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;

/// What chardetng reads to guess.
const GUESS_PREFIX: usize = 64 << 10;

pub fn plain(part: &[u8]) -> String {
    decode(part)
}

pub fn html(part: &[u8]) -> String {
    owl_mime::visible_text(&decode(part)).visible
}

fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, bom)) = Encoding::for_bom(bytes) {
        return encoding
            .decode_without_bom_handling(bytes.get(bom..).unwrap_or_default())
            .0
            .into_owned();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let prefix = bytes.get(..GUESS_PREFIX).unwrap_or(bytes);
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    detector.feed(prefix, prefix.len() == bytes.len());
    detector
        .guess(None, Utf8Detection::Allow)
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}
