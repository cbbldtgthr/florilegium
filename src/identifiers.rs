//! What tells two records of one source apart from two sources: an ISBN, a
//! YouTube video's ID or a web address, in the many ways each gets written.

use std::collections::{BTreeMap, BTreeSet};

pub const ISBN: &str = "isbn";
pub const YOUTUBE: &str = "youtube";
pub const URL: &str = "url";

/// An ISBN as 13 digits, from either length and with any separators; none if
/// its check digit is wrong.
pub fn isbn(raw: &str) -> Option<String> {
    let chars: Vec<char> = raw
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\u{2010}'..='\u{2013}'))
        .collect();
    let digit = |c: &char| c.to_digit(10);
    match chars.len() {
        13 => {
            let digits: Option<Vec<u32>> = chars.iter().map(digit).collect();
            let digits = digits?;
            (check_digit(&digits[..12]) == digits[12]).then(|| chars.iter().collect())
        }
        10 => {
            let first: Option<Vec<u32>> = chars[..9].iter().map(digit).collect();
            let first = first?;
            let last = match chars[9] {
                'x' | 'X' => 10,
                c => c.to_digit(10)?,
            };
            let sum: u32 = first.iter().zip((2..=10).rev()).map(|(d, w)| d * w).sum();
            if !(sum + last).is_multiple_of(11) {
                return None;
            }
            let mut digits = vec![9, 7, 8];
            digits.extend(first);
            digits.push(check_digit(&digits));
            Some(digits.iter().map(u32::to_string).collect())
        }
        _ => None,
    }
}

fn check_digit(twelve: &[u32]) -> u32 {
    let sum: u32 = twelve
        .iter()
        .zip([1, 3].iter().cycle())
        .map(|(d, w)| d * w)
        .sum();
    (10 - sum % 10) % 10
}

/// A YouTube video's ID, from the ID itself or any address of the video.
pub fn youtube(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if is_video_id(raw) {
        return Some(raw.to_string());
    }
    let (host, rest) = split_url(raw)?;
    let id = match host.as_str() {
        "youtu.be" => rest.split(['?', '/', '#']).next()?,
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => {
            let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
            match path.trim_end_matches('/').split_once('/') {
                Some(("shorts" | "live" | "embed" | "v", id)) => id,
                None if path.starts_with("watch") => {
                    query.split(['&', '#']).find_map(|p| p.strip_prefix("v="))?
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    is_video_id(id).then(|| id.to_string())
}

fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

/// Host in lower case without `www.`, and everything after the slash.
fn split_url(url: &str) -> Option<(String, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    let (host, rest) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], rest[i..].trim_start_matches('/')),
        None => (rest, ""),
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    (!host.is_empty() && !host.contains(char::is_whitespace)).then_some((host, rest))
}

pub fn is_web_address(url: &str) -> bool {
    split_url(url).is_some() && !url.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// What a web address is compared by: not the scheme, the place on the page or
/// what a newsletter added to count clicks.
fn url_key(url: &str) -> Option<String> {
    let (host, rest) = split_url(url.trim())?;
    let rest = rest.split('#').next().unwrap_or("");
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let query: Vec<&str> = query
        .split('&')
        .filter(|p| !p.is_empty() && !p.starts_with("utm_"))
        .collect();
    let mut key = format!("{host}/{}", path.trim_end_matches('/'));
    if !query.is_empty() {
        key.push('?');
        key.push_str(&query.join("&"));
    }
    Some(key)
}

/// What to compare a source's identifiers by, e.g. `isbn:9780306406157`. Types
/// that say nothing here (a shop's number) are left out, and so are values that
/// can't be right.
pub fn keys(identifiers: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (name, value) in identifiers {
        let key = match name.as_str() {
            ISBN => isbn(value).map(|v| format!("{ISBN}:{v}")),
            YOUTUBE => youtube(value).map(|v| format!("{YOUTUBE}:{v}")),
            // calibre has both names for a web address.
            URL | "uri" => youtube(value)
                .map(|v| format!("{YOUTUBE}:{v}"))
                .or_else(|| url_key(value).map(|v| format!("{URL}:{v}"))),
            _ => None,
        };
        out.extend(key);
    }
    out
}

/// Where to read or watch it on the web, if its identifiers say so.
pub fn web_address(identifiers: &BTreeMap<String, String>) -> Option<String> {
    let given = [URL, "uri"].iter().find_map(|n| identifiers.get(*n));
    given.filter(|u| is_web_address(u)).cloned().or_else(|| {
        let id = youtube(identifiers.get(YOUTUBE)?)?;
        Some(format!("https://www.youtube.com/watch?v={id}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_lengths_of_an_isbn_are_one() {
        let long = Some("9780306406157".to_string());
        assert_eq!(isbn("978-0-306-40615-7"), long);
        assert_eq!(isbn("0-306-40615-2"), long);
        assert_eq!(isbn("080442957X").as_deref(), Some("9780804429573"));
        for wrong in ["9780306406158", "0306406153", "12345", "", "978030640615X"] {
            assert_eq!(isbn(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn every_address_of_a_video_gives_its_id() {
        for url in [
            "abcDEF_-123",
            "https://youtu.be/abcDEF_-123?t=42",
            "https://www.youtube.com/watch?v=abcDEF_-123",
            "http://m.youtube.com/watch?list=x&v=abcDEF_-123#t=1",
            "https://youtube.com/shorts/abcDEF_-123/",
        ] {
            assert_eq!(youtube(url).as_deref(), Some("abcDEF_-123"), "{url}");
        }
        for other in [
            "https://www.youtube.com/@channel",
            "https://example.org/watch?v=abcDEF_-123",
            "short",
        ] {
            assert_eq!(youtube(other), None, "{other}");
        }
    }

    #[test]
    fn addresses_of_one_page_compare_equal() {
        let key = |url: &str| keys(&BTreeMap::from([("url".to_string(), url.to_string())]));
        let page = key("https://www.Example.org/Essay/");
        assert_eq!(page, key("http://example.org/Essay?utm_source=x#part-2"));
        assert_ne!(page, key("https://example.org/essay"));
        assert_ne!(page, key("https://example.org/Essay?page=2"));
        assert_eq!(
            key("https://youtu.be/abcDEF_-123"),
            BTreeSet::from(["youtube:abcDEF_-123".to_string()])
        );
        assert!(key("javascript:alert(1)").is_empty());
        assert!(!is_web_address("https://example.org/a b"));
    }
}
