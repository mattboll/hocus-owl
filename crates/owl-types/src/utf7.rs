//! Modified UTF-7 (RFC 3501, section 5.1.3): mailbox names, and Gmail's
//! labels, on a server that has not enabled UTF8=ACCEPT. Printable ASCII
//! stands for itself, `&` is `&-`, anything else is UTF-16 in base64 with
//! `,` for `/`, between `&` and `-`.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

/// A name the codec cannot read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid;

/// The wire form of `name`.
pub fn encode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut pending: Vec<u16> = Vec::new();
    for c in name.chars() {
        if (' '..='~').contains(&c) {
            flush(&mut out, &mut pending);
            if c == '&' {
                out.push_str("&-");
            } else {
                out.push(c);
            }
        } else {
            let mut units = [0u16; 2];
            pending.extend_from_slice(c.encode_utf16(&mut units));
        }
    }
    flush(&mut out, &mut pending);
    out
}

fn flush(out: &mut String, pending: &mut Vec<u16>) {
    if pending.is_empty() {
        return;
    }
    let bytes: Vec<u8> = pending.iter().flat_map(|u| u.to_be_bytes()).collect();
    out.push('&');
    for chunk in bytes.chunks(3) {
        let b = [
            *chunk.first().unwrap_or(&0),
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        let chars = chunk.len() + 1;
        for i in 0..chars {
            let six = (n >> (18 - 6 * i)) & 0x3f;
            // `six` is 6 bits, the alphabet 64 letters.
            out.extend(ALPHABET.get(six as usize).map(|&c| char::from(c)));
        }
    }
    out.push('-');
    pending.clear();
}

/// The name a wire form stands for.
pub fn decode(wire: &str) -> Result<String, Invalid> {
    let mut out = String::with_capacity(wire.len());
    let mut rest = wire;
    while let Some(c) = rest.chars().next() {
        if !(' '..='~').contains(&c) {
            return Err(Invalid);
        }
        if c != '&' {
            out.push(c);
            rest = &rest[1..];
            continue;
        }
        let end = rest.find('-').ok_or(Invalid)?;
        let encoded = &rest[1..end];
        rest = &rest[end + 1..];
        if encoded.is_empty() {
            out.push('&');
            continue;
        }
        let bytes = base64(encoded)?;
        if bytes.len() % 2 != 0 {
            return Err(Invalid);
        }
        let (pairs, _) = bytes.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|&p| u16::from_be_bytes(p)).collect();
        let text = String::from_utf16(&units).map_err(|_| Invalid)?;
        // Printable ASCII is never encoded: a second spelling of one name
        // would be two names.
        if text.chars().any(|c| (' '..='~').contains(&c)) {
            return Err(Invalid);
        }
        out.push_str(&text);
    }
    Ok(out)
}

fn base64(encoded: &str) -> Result<Vec<u8>, Invalid> {
    let mut bytes = Vec::with_capacity(encoded.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for b in encoded.bytes() {
        let six = ALPHABET.iter().position(|&a| a == b).ok_or(Invalid)? as u32;
        acc = acc << 6 | six;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // What is left are padding bits, zero in a well-formed name.
    if acc != 0 || bits >= 6 {
        return Err(Invalid);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for (name, wire) in [
            ("INBOX", "INBOX"),
            ("Projets/Été", "Projets/&AMk-t&AOk-"),
            ("[Gmail]/Messages envoyés", "[Gmail]/Messages envoy&AOk-s"),
            ("~peter/mail/台北/日本語", "~peter/mail/&U,BTFw-/&ZeVnLIqe-"),
            ("A & B", "A &- B"),
            ("Reçus 📬", "Re&AOc-us &2D3c7A-"),
        ] {
            assert_eq!(encode(name), wire, "{name}");
            assert_eq!(decode(wire).as_deref(), Ok(name), "{wire}");
        }
    }

    #[test]
    fn malformed_names_are_refused() {
        for wire in ["&AMk", "&AM!-", "&AA-", "&AEE-", "é", "&AMk="] {
            assert_eq!(decode(wire), Err(Invalid), "{wire}");
        }
    }
}
