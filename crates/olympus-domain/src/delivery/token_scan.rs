//! Finds the attempt token of a run in content that is about to leave the control plane. It
//! needs no key: every token of an attempt starts with `v1.<attempt id>.`.

use base64::{
    Engine,
    engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD},
};

use crate::ids::AttemptId;

/// What stays of the needle inside base64 text at each of the three alignments, in both
/// alphabets.
fn encoded_forms(needle: &[u8]) -> Vec<Vec<u8>> {
    let mut forms = Vec::new();
    for (offset, first) in [(0, 0), (1, 2), (2, 3)] {
        let shifted = [&[0; 2][..offset], needle].concat();
        // Characters past this one also depend on the bytes after the needle.
        let end = shifted.len() * 8 / 6;
        for engine in [STANDARD_NO_PAD, URL_SAFE_NO_PAD] {
            forms.push(engine.encode(&shifted).as_bytes()[first..end].to_vec());
        }
    }
    forms.sort();
    forms.dedup();
    forms
}

fn found(content: &[u8], forms: &[Vec<u8>]) -> bool {
    let mut first = [false; 256];
    for form in forms {
        first[usize::from(form[0])] = true;
    }
    (0..content.len()).any(|at| {
        first[usize::from(content[at])] && forms.iter().any(|form| content[at..].starts_with(form))
    })
}

/// Whether the content without the skipped bytes holds one of the forms. Content that has
/// none of them was searched as it is.
fn found_without(content: &[u8], skipped: fn(&u8) -> bool, forms: &[Vec<u8>]) -> bool {
    content.iter().any(skipped) && {
        let joined: Vec<u8> = content
            .iter()
            .copied()
            .filter(|byte| !skipped(byte))
            .collect();
        found(&joined, forms)
    }
}

fn is_line_break(byte: &u8) -> bool {
    matches!(byte, b'\r' | b'\n')
}

/// Whether the content holds a token of one of the attempts, as text or base64 encoded. The
/// text may be wrapped into lines, and the encoding also indented.
///
/// It does not see compressed content inside a blob (zip, gzip, image), UTF-16 or other
/// charsets, hex, double or otherwise transformed encodings, encrypted content, or a token split
/// across objects. The scan is defense in depth; the boundary on what a Job may do is the
/// control.
pub fn holds_attempt_token(content: &[u8], attempts: &[AttemptId]) -> bool {
    let text: Vec<Vec<u8>> = attempts
        .iter()
        .map(|attempt| format!("v1.{attempt}.").into_bytes())
        .collect();
    let encoded: Vec<Vec<u8>> = text
        .iter()
        .flat_map(|needle| encoded_forms(needle))
        .collect();
    found(content, &text)
        || found(content, &encoded)
        || found_without(content, is_line_break, &text)
        || found_without(content, u8::is_ascii_whitespace, &encoded)
}

#[cfg(test)]
mod tests {
    use base64::engine::general_purpose::{STANDARD, URL_SAFE};
    use uuid::Uuid;

    use super::*;

    #[test]
    fn a_token_is_found_in_every_encoding_and_alignment() {
        let attempt = AttemptId::from_uuid(Uuid::now_v7());
        let token = format!("v1.{attempt}.7.1800000000.c2lnbmF0dXJl");
        let attempts = [AttemptId::from_uuid(Uuid::now_v7()), attempt];
        assert!(holds_attempt_token(
            format!("t = {token}").as_bytes(),
            &attempts
        ));
        for prefix in ["", "a", "ab", "abc?>~"] {
            let plain = format!("{prefix}{token} and more");
            for encoded in [STANDARD.encode(&plain), URL_SAFE.encode(&plain)] {
                assert!(
                    holds_attempt_token(encoded.as_bytes(), &attempts),
                    "{prefix}"
                );
                let wrapped: Vec<u8> = encoded
                    .as_bytes()
                    .chunks(16)
                    .flat_map(|line| [line, b"\n"].concat())
                    .collect();
                assert!(holds_attempt_token(&wrapped, &attempts), "{prefix} wrapped");
            }
        }
    }

    #[test]
    fn other_content_holds_no_token() {
        let attempt = AttemptId::from_uuid(Uuid::now_v7());
        let other = format!("v1.{}.1.2.x", Uuid::now_v7());
        for content in [other.clone(), STANDARD.encode(&other), attempt.to_string()] {
            assert!(
                !holds_attempt_token(content.as_bytes(), &[attempt]),
                "{content}"
            );
        }
        assert!(!holds_attempt_token(other.as_bytes(), &[]));
    }
}
