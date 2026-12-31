//! Merge incoming entries into an archive book by identity alone.
//!
//! No overlap, text or location judgment happens here: that belongs to each
//! source (the Kindle replay). An incoming entry matches archive entries that
//! share any ID or alias with it, and nothing else.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::archive::{BookFile, Entry, EntryType, KindleBlock};

/// One entry as a source delivers it, before it meets the archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    /// Every ID the entry has had, earliest first, without duplicates. The
    /// first is the ID a new archive entry gets.
    pub ids: Vec<String>,
    pub kind: EntryType,
    pub text: Option<String>,
    pub note: Option<String>,
    pub created: Option<String>,
    pub block: SourceBlock,
}

/// The source-specific part of an entry, stored in that source's block.
#[derive(Debug, Clone, PartialEq)]
pub enum SourceBlock {
    Kindle(KindleBlock),
    /// calibre's annotations of this entry, by book format, each plus the
    /// tool's own keys; see `calibre::incoming`.
    Calibre(BTreeMap<String, Map<String, Value>>),
}

impl SourceBlock {
    fn source(&self) -> &'static str {
        match self {
            SourceBlock::Kindle(_) => "kindle",
            SourceBlock::Calibre(_) => "calibre",
        }
    }

    /// Whether the source's date is a creation date. calibre's `timestamp` is
    /// when an annotation last changed (its viewer bumps it on every edit and
    /// syncs by it), so it only dates an entry calibre itself creates.
    fn dates_creation(&self) -> bool {
        matches!(self, SourceBlock::Kindle(_))
    }

    fn store(&self, e: &mut Entry) {
        match self {
            SourceBlock::Kindle(k) => e.kindle = Some(k.clone()),
            SourceBlock::Calibre(anchors) => {
                for (format, anchor) in anchors {
                    crate::calibre::store_anchor(e, format, anchor.clone());
                }
            }
        }
    }
}

/// calibre match values whose data is derived from the text and must be
/// recomputed when the text changes. `native` and `manual` are never touched.
const DERIVED_MATCHES: [&str; 4] = ["exact", "approximate", "ambiguous", "unmatched"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Created {
        id: String,
    },
    Updated {
        id: String,
    },
    Unchanged {
        id: String,
    },
    /// Matched a tombstone; only its aliases may have grown.
    TombstoneMatched {
        id: String,
    },
    /// Several archive entries were one passage; `absorbed` are the losers'
    /// IDs, now aliases of `id`.
    Merged {
        id: String,
        absorbed: Vec<String>,
    },
}

/// A source's note that an import did not take, because the archive has its
/// own and the source's has changed since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptNote {
    pub source: &'static str,
    pub theirs: Option<String>,
    pub ours: Option<String>,
}

/// Merge one incoming entry into `file`.
pub fn merge(file: &mut BookFile, incoming: &Incoming) -> (Outcome, Option<KeptNote>) {
    let wanted: BTreeSet<&str> = incoming.ids.iter().map(String::as_str).collect();
    let matched: Vec<usize> = file
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| identities(e).any(|i| wanted.contains(i)))
        .map(|(i, _)| i)
        .collect();

    match matched.as_slice() {
        [] => {
            let entry = create(incoming);
            let id = entry.id.clone();
            file.entries.push(entry);
            (Outcome::Created { id }, None)
        }
        [one] => {
            let entry = &mut file.entries[*one];
            let before = entry.clone();
            let id = entry.id.clone();
            add_aliases(entry, &incoming.ids);
            if entry.deleted {
                return (Outcome::TombstoneMatched { id }, None);
            }
            let kept = update(entry, incoming);
            let outcome = if *entry == before {
                Outcome::Unchanged { id }
            } else {
                Outcome::Updated { id }
            };
            (outcome, kept)
        }
        many => {
            let survivor = pick_survivor(file, many, &incoming.ids);
            let mut merged = file.entries[survivor].clone();
            let mut absorbed = Vec::new();
            for &i in many.iter().filter(|&&i| i != survivor) {
                let loser = &file.entries[i];
                absorbed.push(loser.id.clone());
                let loser_ids: Vec<String> = identities(loser).map(String::from).collect();
                add_aliases(&mut merged, &loser_ids);
                merged.sources.extend(loser.sources.iter().cloned());
                merged.deleted |= loser.deleted;
                keep_own_parts(&mut merged, loser);
            }
            add_aliases(&mut merged, &incoming.ids);
            let kept = if merged.deleted {
                None
            } else {
                update(&mut merged, incoming)
            };
            absorbed.sort();
            let id = merged.id.clone();
            file.entries[survivor] = merged;
            let mut losers: Vec<usize> = many.iter().copied().filter(|&i| i != survivor).collect();
            losers.sort_unstable_by(|a, b| b.cmp(a));
            for i in losers {
                file.entries.remove(i);
            }
            (Outcome::Merged { id, absorbed }, kept)
        }
    }
}

/// What an absorbed entry has that no source would bring back.
fn keep_own_parts(e: &mut Entry, loser: &Entry) {
    if let Some(over) = &loser.own_note {
        e.note = match (&e.own_note, &e.note, &loser.note) {
            (Some(_), Some(a), Some(b)) if a != b => Some(format!("{a}\n\n{b}")),
            (Some(_), Some(a), _) => Some(a.clone()),
            (_, _, theirs) => theirs.clone(),
        };
        let own = e.own_note.get_or_insert_default();
        for (source, note) in over {
            own.entry(source.clone()).or_insert_with(|| note.clone());
        }
    }
    if e.hand.is_none() {
        e.hand = loser.hand.clone();
    }
    if e.context.is_none() {
        e.context = loser.context.clone();
    }
    if e.found_in.is_none() {
        e.found_in = loser.found_in.clone();
    }
}

fn identities(e: &Entry) -> impl Iterator<Item = &str> {
    std::iter::once(e.id.as_str()).chain(e.aliases.iter().map(String::as_str))
}

/// Aliases are only ever added. The entry's own ID is never its alias.
fn add_aliases(e: &mut Entry, ids: &[String]) {
    for id in ids {
        if *id != e.id && !e.aliases.contains(id) {
            e.aliases.push(id.clone());
        }
    }
    e.aliases.sort();
}

/// The matched entry whose ID the source saw earliest; failing that, the
/// lexicographically smallest ID.
fn pick_survivor(file: &BookFile, matched: &[usize], order: &[String]) -> usize {
    let rank = |i: &usize| {
        let id = &file.entries[*i].id;
        (
            order.iter().position(|o| o == id).unwrap_or(usize::MAX),
            id.clone(),
        )
    };
    *matched.iter().min_by_key(|i| rank(i)).unwrap()
}

fn create(incoming: &Incoming) -> Entry {
    let mut e = Entry {
        id: incoming.ids[0].clone(),
        aliases: Vec::new(),
        kind: incoming.kind,
        text: None,
        note: None,
        created: None,
        deleted: false,
        sources: Vec::new(),
        kindle: None,
        calibre: BTreeMap::new(),
        hand: None,
        own_note: None,
        context: None,
        found_in: None,
        other: Default::default(),
    };
    add_aliases(&mut e, &incoming.ids);
    update(&mut e, incoming);
    e.created = incoming.created.clone();
    e
}

/// Last ingest wins per field, on purpose: the user reviews every change in
/// the diff. The exception is a note written in the archive, which stays; the
/// result says when the source has a new one that was not taken.
fn update(e: &mut Entry, incoming: &Incoming) -> Option<KeptNote> {
    if e.text != incoming.text {
        // Derived anchors describe the old text; native and manual ones stay.
        e.calibre.retain(|_, anchor| !is_derived(anchor));
    }
    e.text = incoming.text.clone();
    let kept = take_note(e, incoming);
    if incoming.block.dates_creation() {
        e.created = incoming.created.clone();
    }
    let source = incoming.block.source().to_string();
    if !e.sources.contains(&source) {
        e.sources.push(source);
        e.sources.sort();
    }
    incoming.block.store(e);
    kept
}

fn take_note(e: &mut Entry, incoming: &Incoming) -> Option<KeptNote> {
    let source = incoming.block.source();
    let Some(over) = &mut e.own_note else {
        e.note = incoming.note.clone();
        return None;
    };
    // A source that has not met this entry before has nothing to compare with,
    // so any note it brings is news; having none is not.
    let last = over.get(source).cloned().unwrap_or(None);
    if incoming.note == e.note || incoming.note == last {
        return None;
    }
    // Remembered, so that it is reported once.
    over.insert(source.to_string(), incoming.note.clone());
    Some(KeptNote {
        source,
        theirs: incoming.note.clone(),
        ours: e.note.clone(),
    })
}

pub fn is_derived(anchor: &Value) -> bool {
    anchor
        .get("match")
        .and_then(Value::as_str)
        .is_some_and(|m| DERIVED_MATCHES.contains(&m))
}
