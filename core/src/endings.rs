//! Domain endings made of two parts, like ".com.vn" or ".co.uk": the site's name is the part right before them.
//! Port of `core-esm/endings.js`, shared by `tabs` and `hosts_text`.

#![forbid(unsafe_code)]

const SECOND_LEVEL: [&str; 14] = [
    "ac", "ai", "biz", "co", "com", "edu", "gov", "id", "info", "io", "name", "net", "org", "pro",
];

/// The parts of a domain, where an ending made of two parts counts as one: "24h.com.vn" is "24h" and "com.vn".
pub fn domain_parts(domain: &str) -> Vec<String> {
    let mut parts: Vec<String> = domain
        .split('.')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    if let [_, .., name, country] = parts.as_slice()
        && country.encode_utf16().count() == 2
        && SECOND_LEVEL.contains(&name.as_str())
    {
        let ending = format!("{name}.{country}");
        parts.truncate(parts.len() - 2);
        parts.push(ending);
    }
    parts
}
