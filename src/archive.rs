//! The archive: a directory of per-book JSON files, the source of truth.
//!
//! Every file is written canonically (sorted keys, two-space indent, UTF-8,
//! LF, one trailing newline; entries, aliases and sources in a fixed order),
//! and only when its bytes change, so re-running a command with no new input
//! leaves `git status` clean.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::author::{AUTHORS_FILE, Authors};

use crate::source_text::FoundIn;

pub const SCHEMA_VERSION: u32 = 2;

/// User-edited, not a book file.
pub const OVERRIDES_FILE: &str = "book-overrides.json";

/// Namespace for the short ID in a book file's name. Never change it: names
/// are assigned once, but a changed namespace would rename every new file.
const FILE_NAMESPACE: Uuid = Uuid::from_u128(0x052b9797_b328_4724_85ff_b79801282e54);

const SLUG_MAX_CHARS: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BookFile {
    pub schema_version: u32,
    pub book: Book,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    /// The source's own ID, a UUID in lower case, which links in notes use. It
    /// never changes, whatever program holds the file. A source that calibre
    /// had first has the same one as there; see [`Archive::add_book`].
    #[serde(default)]
    pub id: String,
    /// Other IDs that lead here, from sources that turned out to be this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub title: String,
    pub authors: Vec<String>,
    /// Raw Kindle title lines seen for this book; clippings join the file
    /// whose title lines share their `key_v1`.
    pub kindle_titles: Vec<String>,
    /// Which calibre book it is, by calibre's UUID, which is stable across
    /// library rebuilds; null until matched.
    pub calibre_uuid: Option<String>,
    /// What citations call it, if not by its full title (`flor short-title`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_title: Option<String>,
    /// What is known here about the source itself (`flor source`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
    /// Fields this version does not know, kept so a rewrite never drops them.
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

/// What a source is, kept here so that it needs no other program.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    /// E.g. `book`, `video` or `article`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// A year, month or day: `2019`, `2019-05` or `2019-05-01`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_published: Option<String>,
    /// The day the user first noted the source, `YYYY-MM-DD`. Only given by hand
    /// or by `flor source add`: no import knows it, so none sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// By type: `isbn`, `youtube` or `url`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub identifiers: BTreeMap<String, String>,
    /// Which of `title` and `authors` were given here, and so win over
    /// calibre's. Others can come from a Kindle, which writes them its own way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<String>,
    /// Fields this version does not know, kept so a rewrite never drops them.
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryType {
    Highlight,
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub aliases: Vec<String>,
    #[serde(rename = "type")]
    pub kind: EntryType,
    /// The highlighted text as received; null for an orphan note.
    pub text: Option<String>,
    pub note: Option<String>,
    /// UTC, in calibre's timestamp format (see `format_timestamp`).
    pub created: Option<String>,
    /// A tombstone, set by hand.
    pub deleted: bool,
    /// Sources this entry has been seen in, e.g. `kindle`, `calibre`.
    pub sources: Vec<String>,
    pub kindle: Option<KindleBlock>,
    /// Where this highlight sits in calibre, one anchor per book format
    /// (`EPUB`, `AZW3`, …). An anchor is calibre's own (`match: "native"`,
    /// read from that format) or derived by the tool (EPUB only). The entry
    /// itself never depends on which format it came from.
    pub calibre: BTreeMap<String, Value>,
    /// Present on an entry added by hand (`flor add`), with source `hand`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<HandBlock>,
    /// Present once the note was written (or removed) in the archive itself:
    /// no import changes the note from then on. Holds, by source, the note it
    /// last gave, so an import can tell when that has changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_note: Option<BTreeMap<String, Option<String>>>,
    /// The words around the passage, to tell apart the places of one that is
    /// in its book more than once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Context>,
    /// Where a quote added by hand was found in its source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found_in: Option<FoundIn>,
    /// Fields this version does not know (a future source's block, a field the
    /// user added), kept so a rewrite never drops them.
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KindleBlock {
    pub location: Option<[u32; 2]>,
    pub page: Option<[u32; 2]>,
    pub raw_added_on: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandBlock {
    /// The date as it was given: a day, or a full timestamp.
    pub date: Option<String>,
}

/// Words that come right before and right after a passage in its book.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub before: Option<String>,
    pub after: Option<String>,
}

/// calibre's annotation timestamp text, e.g. `2026-04-12T03:43:39.157Z`.
pub fn format_timestamp(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

impl Book {
    /// What a citation calls it.
    pub fn cited_as(&self) -> &str {
        self.short_title.as_deref().unwrap_or(&self.title)
    }

    /// Every ID that leads to this source: its own, older ones and calibre's.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.id.as_str())
            .chain(self.aliases.iter().map(String::as_str))
            .chain(self.calibre_uuid.as_deref())
    }

    /// Whether a link with this ID means this source.
    pub fn goes_by(&self, id: &str) -> bool {
        self.ids().any(|i| i.eq_ignore_ascii_case(id))
    }

    /// Take over everything known about `other`, which is the same source.
    /// What is known here already stays, and every ID of both leads here.
    pub fn absorb(&mut self, other: &Book) {
        self.kindle_titles
            .extend(other.kindle_titles.iter().cloned());
        if self.calibre_uuid.is_none() {
            self.calibre_uuid = other.calibre_uuid.clone();
        }
        self.aliases.extend(other.ids().map(str::to_lowercase));
        if self.short_title.is_none() {
            self.short_title = other.short_title.clone();
        }
        if let Some(from) = &other.details {
            let own = |b: &Book, field: &str| {
                let d = b.details.as_ref();
                d.is_some_and(|d| d.own.iter().any(|o| o == field))
            };
            if own(other, "title") && !own(self, "title") {
                self.title = other.title.clone();
            }
            if own(other, "authors") && !own(self, "authors") {
                self.authors = other.authors.clone();
            }
            let to = self.details.get_or_insert_default();
            let fill = |to: &mut Option<String>, from: &Option<String>| {
                if to.is_none() {
                    *to = from.clone();
                }
            };
            fill(&mut to.kind, &from.kind);
            fill(&mut to.subtitle, &from.subtitle);
            fill(&mut to.published, &from.published);
            fill(&mut to.first_published, &from.first_published);
            // It was first noted on the earlier of the two days.
            to.created = [&to.created, &from.created]
                .into_iter()
                .flatten()
                .min()
                .cloned();
            to.own.extend(from.own.iter().cloned());
            for (k, v) in &from.identifiers {
                to.identifiers.entry(k.clone()).or_insert(v.clone());
            }
            for (k, v) in &from.other {
                to.other.entry(k.clone()).or_insert(v.clone());
            }
        }
        for (k, v) in &other.other {
            self.other.entry(k.clone()).or_insert(v.clone());
        }
        self.tidy();
    }

    fn tidy(&mut self) {
        sort_dedup(&mut self.kindle_titles);
        sort_dedup(&mut self.aliases);
        let (id, calibre) = (self.id.clone(), self.calibre_uuid.clone());
        self.aliases
            .retain(|a| *a != id && !calibre.as_ref().is_some_and(|c| c.eq_ignore_ascii_case(a)));
        if let Some(d) = &mut self.details {
            sort_dedup(&mut d.own);
        }
    }
}

impl BookFile {
    /// Whether it holds nothing that calibre couldn't tell again.
    pub fn is_blank(&self) -> bool {
        let b = &self.book;
        let calibres = b.calibre_uuid.as_ref();
        self.entries.is_empty()
            && calibres.is_some_and(|c| c.eq_ignore_ascii_case(&b.id))
            && b.aliases.is_empty()
            && b.details.is_none()
            && b.kindle_titles.is_empty()
            && b.short_title.is_none()
            && b.other.is_empty()
    }

    pub fn new(book: Book) -> BookFile {
        BookFile {
            schema_version: SCHEMA_VERSION,
            book,
            entries: Vec::new(),
        }
    }

    /// Put every list in its canonical order.
    pub fn canonicalize(&mut self) {
        self.book.tidy();
        for e in &mut self.entries {
            sort_dedup(&mut e.aliases);
            sort_dedup(&mut e.sources);
        }
        // Created ascending with nulls last, then ID: stable as derived data
        // changes. Exporters sort by position for display.
        self.entries.sort_by(|a, b| {
            (a.created.is_none(), &a.created, &a.id).cmp(&(b.created.is_none(), &b.created, &b.id))
        });
    }

    /// The canonical bytes of this file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut canonical = self.clone();
        canonical.canonicalize();
        canonical_json(&canonical)
    }
}

/// Pretty JSON with sorted keys, the same bytes for the same data.
pub(crate) fn canonical_json(data: &impl Serialize) -> Vec<u8> {
    let value = sort_keys(serde_json::to_value(data).expect("archive types always serialise"));
    let mut out = serde_json::to_string_pretty(&value).expect("values always serialise");
    out.push('\n');
    out.into_bytes()
}

fn sort_dedup(v: &mut Vec<String>) {
    v.sort();
    v.dedup();
}

/// Rebuild every object with its keys inserted in sorted order, so output is
/// sorted whether or not serde_json preserves insertion order.
fn sort_keys(v: Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, sort_keys(v)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sort_keys).collect()),
        other => other,
    }
}

/// A book file as loaded: its data and, for files already on disk, the bytes
/// they held, so unchanged files are never rewritten.
#[derive(Debug, Clone)]
pub struct LoadedBook {
    pub file_name: String,
    pub data: BookFile,
    on_disk: Option<Vec<u8>>,
}

impl LoadedBook {
    /// Whether the file on disk already holds exactly its canonical bytes.
    pub fn is_canonical_on_disk(&self) -> bool {
        self.on_disk.as_deref() == Some(self.data.to_bytes().as_slice())
    }
}

#[derive(Debug)]
pub struct Archive {
    pub dir: PathBuf,
    pub books: Vec<LoadedBook>,
    pub authors: Authors,
    /// Files of books removed since loading, deleted on save.
    removed: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SaveReport {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub unchanged: usize,
}

impl Archive {
    /// Load every book file in `dir`. Fails on any file that does not parse,
    /// naming it, rather than skipping it.
    pub fn load(dir: &Path) -> Result<Archive, String> {
        let mut books = Vec::new();
        let entries =
            fs::read_dir(dir).map_err(|e| format!("cannot read archive {}: {e}", dir.display()))?;
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("cannot read archive {}: {e}", dir.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let other = [OVERRIDES_FILE, AUTHORS_FILE].contains(&name.as_str());
            if name.ends_with(".json") && !other && entry.path().is_file() {
                names.push(name);
            }
        }
        names.sort();
        for name in names {
            let path = dir.join(&name);
            let bytes =
                fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let invalid =
                |e: serde_json::Error| format!("{} is not a valid book file: {e}", path.display());
            let mut raw: Value = serde_json::from_slice(&bytes).map_err(invalid)?;
            match raw.get("schema_version").and_then(Value::as_u64) {
                Some(1) => migrate_v1(&mut raw),
                Some(v) if v == u64::from(SCHEMA_VERSION) => {}
                v => {
                    return Err(format!(
                        "{} has schema_version {}, this tool reads 1 and {SCHEMA_VERSION}",
                        path.display(),
                        v.map_or("none".to_string(), |v| v.to_string())
                    ));
                }
            }
            let data: BookFile = serde_json::from_value(raw).map_err(invalid)?;
            books.push(LoadedBook {
                file_name: name,
                data,
                on_disk: Some(bytes),
            });
        }
        let mut archive = Archive {
            dir: dir.to_path_buf(),
            books,
            authors: Authors::load(dir)?,
            removed: Vec::new(),
        };
        // Files from before sources had an ID of their own. The ID depends only
        // on what is in the archive, so it is the same until a save keeps it.
        for i in 0..archive.books.len() {
            if archive.books[i].data.book.id.is_empty() {
                let b = &archive.books[i];
                let id = archive.new_id(&b.data.book, &b.file_name);
                archive.books[i].data.book.id = id;
            }
        }
        Ok(archive)
    }

    /// The source a link with this ID means.
    pub fn source(&self, id: &str) -> Option<usize> {
        self.books.iter().position(|b| b.data.book.goes_by(id))
    }

    /// The ID for a source that has none. One that calibre has goes by that ID
    /// already; any other gets one from its file's name, which never changes.
    fn new_id(&self, book: &Book, file_name: &str) -> String {
        if let Some(u) = &book.calibre_uuid {
            return u.to_lowercase();
        }
        (0..)
            .map(|n| crate::id::source_id(file_name, n))
            .find(|id| self.source(id).is_none())
            .expect("some ID is free")
    }

    /// Take a book out of the archive; its file is deleted on save.
    pub fn remove_book(&mut self, index: usize) -> LoadedBook {
        let b = self.books.remove(index);
        if b.on_disk.is_some() {
            self.removed.push(b.file_name.clone());
        }
        b
    }

    /// Add a book, assigning its file name once. `name_key` should identify
    /// the book where it was first seen (e.g. its Kindle title key). It gets its
    /// own ID here, unless it has one.
    pub fn add_book(&mut self, mut book: Book, name_key: &str) -> &mut LoadedBook {
        let file_name = self.unused_file_name(&book, name_key);
        if book.id.is_empty() {
            book.id = self.new_id(&book, &file_name);
        }
        self.books.push(LoadedBook {
            file_name,
            data: BookFile::new(book),
            on_disk: None,
        });
        self.books.last_mut().unwrap()
    }

    fn unused_file_name(&self, book: &Book, name_key: &str) -> String {
        let slug = slug(&format!("{} {}", book.title, book.authors.join(" ")));
        let hex = Uuid::new_v5(&FILE_NAMESPACE, name_key.as_bytes())
            .simple()
            .to_string();
        // Names compare case-insensitively on macOS, so the ID is lowercase hex.
        let taken = |n: &str| {
            self.books
                .iter()
                .any(|b| b.file_name.eq_ignore_ascii_case(n))
                || self.dir.join(n).exists()
        };
        (8..=hex.len())
            .map(|len| format!("{slug}--{}.json", &hex[..len]))
            .find(|n| !taken(n))
            .expect("a full uuid never collides")
    }

    /// Write every new or changed file; leave the rest untouched.
    pub fn save(&mut self, dry_run: bool) -> Result<SaveReport, String> {
        let mut report = SaveReport::default();
        for b in &mut self.books {
            let bytes = b.data.to_bytes();
            match &b.on_disk {
                Some(old) if *old == bytes => {
                    report.unchanged += 1;
                    continue;
                }
                Some(_) => report.updated.push(b.file_name.clone()),
                None => report.created.push(b.file_name.clone()),
            }
            if !dry_run {
                write_atomically(&self.dir.join(&b.file_name), &bytes)?;
                b.on_disk = Some(bytes);
            }
        }
        if self.authors.save(&self.dir, dry_run)? {
            report.updated.push(AUTHORS_FILE.to_string());
        }
        for name in &self.removed {
            report.removed.push(name.clone());
            if !dry_run {
                let path = self.dir.join(name);
                fs::remove_file(&path)
                    .map_err(|e| format!("cannot delete {}: {e}", path.display()))?;
            }
        }
        if !dry_run {
            self.removed.clear();
        }
        Ok(report)
    }
}

/// Version 1 held one calibre block per entry (`null` or an object with its
/// own `format`); version 2 keys anchors by format. A v1 block without a
/// format was derived for the EPUB. Migrated files are rewritten on the next
/// save.
fn migrate_v1(raw: &mut Value) {
    raw["schema_version"] = Value::from(SCHEMA_VERSION);
    let Some(entries) = raw.get_mut("entries").and_then(Value::as_array_mut) else {
        return;
    };
    for e in entries {
        let anchors = match e.get_mut("calibre").map(Value::take) {
            Some(Value::Object(mut block)) => {
                let format = block
                    .remove("format")
                    .and_then(|f| f.as_str().map(String::from))
                    .unwrap_or_else(|| crate::calibre::WRITABLE_FORMAT.to_string());
                Map::from_iter([(format, Value::Object(block))])
            }
            _ => Map::new(),
        };
        e["calibre"] = Value::Object(anchors);
    }
}

pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

/// Lowercase ASCII letters and digits joined by single hyphens; accents are
/// dropped, other characters become separators.
fn slug(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    use unicode_normalization::char::is_combining_mark;
    let mut out = String::new();
    for c in crate::norm::norm_v1(s)
        .nfd()
        .filter(|c| !is_combining_mark(*c))
    {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= SLUG_MAX_CHARS {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "book".to_string()
    } else {
        out.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(
            slug("The Lantern Keeper\u{2019}s Almanac Vell, Orrin"),
            "the-lantern-keeper-s-almanac-vell-orrin"
        );
        assert_eq!(slug("  ***  "), "book");
        assert_eq!(slug("Caf\u{00E9} Na\u{00EF}ve"), "cafe-naive");
        assert!(slug(&"word ".repeat(40)).len() <= SLUG_MAX_CHARS);
        assert!(!slug(&"word ".repeat(40)).ends_with('-'));
    }

    #[test]
    fn timestamps_use_calibre_format() {
        let t: Timestamp = "2026-10-23T13:50:12Z".parse().unwrap();
        assert_eq!(format_timestamp(t), "2026-10-23T13:50:12.000Z");
        let t: Timestamp = "2026-04-12T03:43:39.157Z".parse().unwrap();
        assert_eq!(format_timestamp(t), "2026-04-12T03:43:39.157Z");
    }
}
