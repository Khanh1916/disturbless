//! Reading, comparing and writing the hosts file without losing anything in it. The block itself is made by the
//! verified text functions in `hosts_text`.

use serde_json::{Value, json};

use crate::hosts_text::{self, BEGIN};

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

/// Every name to block for a list of sites.
pub fn domains(sites: Value) -> Vec<String> {
    let all = hosts_text::expand_domains(sites).unwrap_or_default();
    all.as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d.as_str().map(str::to_string))
        .collect()
}

/// The hosts file `text`, blocking exactly `domains` (none: without our block).
pub fn blocking(text: &str, domains: &[String]) -> String {
    match hosts_text::with_block(json!(text), json!(domains)) {
        Ok(Value::String(new)) => new,
        _ => text.to_string(),
    }
}

/// Whether `text` already blocks exactly `domains`. A block left over from another session does not count.
pub fn blocks_exactly(text: &str, domains: &[String]) -> bool {
    match text.matches(BEGIN).count() {
        0 => domains.is_empty(),
        1 => !domains.is_empty() && text.contains(blocking("", domains).trim()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|d| (*d).to_string()).collect()
    }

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
        let bytes = encode(&blocking(&decode(mine), &names(&["a.com"])));
        assert!(bytes.starts_with(mine));

        let again = decode(&bytes);
        assert!(blocks_exactly(&again, &names(&["a.com"])));
        assert_eq!(encode(&blocking(&again, &[])), mine);
    }

    #[test]
    fn only_the_wanted_block_counts_as_done() {
        let mine = "127.0.0.1 my-dev.local\r\n";
        let (a, b) = (names(&["a.com", "www.a.com"]), names(&["b.com"]));
        assert!(blocks_exactly(mine, &[]));
        assert!(!blocks_exactly(mine, &a));

        let on = blocking(mine, &a);
        assert!(blocks_exactly(&on, &a));
        assert!(!blocks_exactly(&on, &a[..1]), "one name too many");
        assert!(!blocks_exactly(&on, &b), "left over from another session");
        assert!(!blocks_exactly(&on, &[]));

        // the user's own edits around the block do not matter, a second block does
        assert!(blocks_exactly(&format!("{on}\n\n\n10.0.0.5 printer"), &a));
        assert!(!blocks_exactly(&format!("{on}{}", blocking("", &b)), &a));
    }

    #[test]
    fn domains_adds_the_usual_prefixes_and_drops_nonsense() {
        assert_eq!(
            domains(json!(["https://www.A.com/x", "rác"])),
            ["a.com", "www.a.com", "m.a.com"]
        );
        assert!(domains(Value::Null).is_empty());
    }
}
