//! jsmime's tables as data (CONT-22, CONT-44): RFC 2047 encoded words and
//! RFC 2231 parameters, decoded as owl-mime decodes subjects and
//! attachments' names. The tables are under jsmime's MIT licence, kept
//! beside them.

use serde_json::Value;

fn tables() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/jsmime/tables.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A header value as a field holds it, after its colon.
fn field(value: &str) -> Vec<u8> {
    format!(" {}\r\n", value.replace('\n', "\r\n")).into_bytes()
}

#[test]
fn rfc_2047_words_decode_as_jsmime_says() {
    let mut wrong = Vec::new();
    for case in tables()["rfc2047_words"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let expected = case["expected"].as_str().unwrap();
        let got = owl_mime::decode_words(&field(input));
        if got != expected {
            wrong.push(format!("{input:?}: {got:?}, not {expected:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn rfc_2231_parameters_decode_as_jsmime_says() {
    let mut wrong = Vec::new();
    for case in tables()["parameters"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let bytes = field(input);
        let expected = case["params"].as_object().unwrap();
        // Absent where the table has none, too.
        for name in ["filename", "extension"] {
            let got = owl_mime::parameter(&bytes, name);
            let expected = expected.get(name).and_then(|v| v.as_str());
            if got.as_deref() != expected {
                wrong.push(format!("{input:?} {name}: {got:?}, not {expected:?}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
