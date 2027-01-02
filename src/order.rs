//! Entries in the order of their book.
//!
//! An entry's place is known on one or more scales: calibre's position in a
//! format, the Kindle location or page, or the offset in a format's text.
//! Numbers from different scales can't be compared, so the scale most entries
//! have decides, and the others are slotted in beside an entry that has both.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::archive::Entry;
use crate::calibre::WRITABLE_FORMAT;

/// Where an entry is, by scale.
type Positions = BTreeMap<String, Vec<u64>>;

/// The entries in book order, and those whose place can't be told from the
/// rest, oldest first.
pub fn in_book_order<'a>(
    entries: impl IntoIterator<Item = &'a Entry>,
) -> (Vec<&'a Entry>, Vec<&'a Entry>) {
    let mut left: Vec<(Positions, &Entry)> =
        entries.into_iter().map(|e| (positions(e), e)).collect();
    left.sort_by_key(|(_, e)| (e.created.is_none(), &e.created, &e.id));

    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for scale in left.iter().flat_map(|(p, _)| p.keys()) {
        *count.entry(scale).or_default() += 1;
    }
    let mut scales: Vec<String> = count.keys().map(|s| s.to_string()).collect();
    scales.sort_by_key(|s| (std::cmp::Reverse(count[s.as_str()]), s != WRITABLE_FORMAT));

    let mut placed: Vec<(Positions, &Entry)> = Vec::new();
    for scale in &scales {
        let (mut on_it, rest): (Vec<_>, Vec<_>) =
            left.into_iter().partition(|(p, _)| p.contains_key(scale));
        left = rest;
        on_it.sort_by(|a, b| a.0[scale].cmp(&b.0[scale]));
        if placed.is_empty() {
            placed = on_it;
            continue;
        }
        for (p, e) in on_it {
            match slot(&placed, scale, &p[scale]) {
                Some(at) => placed.insert(at, (p, e)),
                None => left.push((p, e)),
            }
        }
    }
    left.sort_by_key(|(_, e)| (e.created.is_none(), &e.created, &e.id));
    let entries = |v: Vec<(Positions, &'a Entry)>| v.into_iter().map(|(_, e)| e).collect();
    (entries(placed), entries(left))
}

/// Where among `placed` something at `position` goes: after the last one before
/// it on the same scale, or else ahead of the first one after it.
fn slot(placed: &[(Positions, &Entry)], scale: &str, position: &Vec<u64>) -> Option<usize> {
    let known = || {
        let on_it = placed.iter().enumerate();
        on_it.filter_map(|(i, (p, _))| Some((p.get(scale)?, i)))
    };
    let before = known().filter(|(p, _)| *p <= position).max();
    let after = || known().filter(|(p, _)| *p > position).min();
    before.map(|(_, i)| i + 1).or_else(|| Some(after()?.1))
}

fn positions(e: &Entry) -> Positions {
    let mut out = Positions::new();
    for (format, anchor) in &e.calibre {
        let spine = anchor.get("spine_index").and_then(Value::as_u64);
        let cfi = anchor.get("start_cfi").and_then(Value::as_str);
        if let (Some(spine), Some(cfi)) = (spine, cfi) {
            out.insert(format.clone(), [vec![spine], steps(cfi)].concat());
        }
    }
    if let Some(k) = &e.kindle {
        for (scale, range) in [("location", k.location), ("page", k.page)] {
            if let Some([start, _]) = range {
                out.insert(scale.into(), vec![u64::from(start)]);
            }
        }
    }
    if let Some(f) = &e.found_in
        && let Some(offset) = f.offset
    {
        out.insert(format!("text of {}", f.format), vec![offset as u64]);
    }
    out
}

/// The numbers of a CFI such as `/2/4[ch1]/1:30`, which compare as the places
/// do. What is in brackets only names an element.
fn steps(cfi: &str) -> Vec<u64> {
    let mut plain = String::new();
    let mut named = false;
    for c in cfi.chars() {
        match c {
            '[' => named = true,
            ']' => named = false,
            _ if !named => plain.push(c),
            _ => {}
        }
    }
    plain
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfis_compare_by_number_and_ignore_names() {
        assert_eq!(steps("/2/4[chapter-10]/6/1:30"), [2, 4, 6, 1, 30]);
        assert!(steps("/2/10/1:0") > steps("/2/4/1:99"));
    }
}
