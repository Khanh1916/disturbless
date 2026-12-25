//! Reading and writing the hosts file without losing anything in it. The block itself is made by `hosts_text`.

/// Bytes 0x80 to 0xFF that are not UTF-8 travel as the last private characters of Unicode, which nobody uses.
const RAW: u32 = 0x10_FF00;

/// The text of a hosts file. It may hold comments in an old encoding, so whatever is not UTF-8 is carried along and
/// `encode` gives it back unchanged.
pub fn decode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(
            chunk
                .invalid()
                .iter()
                .filter_map(|b| char::from_u32(RAW + u32::from(*b))),
        );
    }
    text
}

/// The bytes to write for a text that came from `decode`.
pub fn encode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match u32::from(c).checked_sub(RAW) {
            Some(b) => out.push(b as u8),
            None => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts_text::{has_block, with_block};
    use serde_json::json;

    #[test]
    fn any_bytes_survive_reading_and_writing() {
        let all: Vec<u8> = (0..=255).collect();
        for bytes in [
            &b"127.0.0.1 localhost\r\n"[..],
            "# máy in tầng 2\n10.0.0.5 máy-in".as_bytes(),
            b"\xEF\xBB\xBF# with a byte order mark",
            b"# m\xE1y in t\xE2\xCCng 2\r\n10.0.0.5 printer", // Windows-1258
            b"cut \xE1\xBA",
            &all,
        ] {
            assert_eq!(encode(&decode(bytes)), bytes);
        }
    }

    #[test]
    fn a_block_comes_and_goes_around_an_old_encoding() {
        let mine = b"# m\xE1y in\r\n10.0.0.5 printer\r\n";
        let on = with_block(json!(decode(mine)), json!(["a.com"])).unwrap();
        let bytes = encode(on.as_str().unwrap());
        assert!(bytes.starts_with(mine));

        let again = decode(&bytes);
        assert_eq!(has_block(json!(again)).unwrap(), true);
        let off = with_block(json!(again), json!([])).unwrap();
        assert_eq!(encode(off.as_str().unwrap()), mine);
    }
}
