//! `browse`: one HTML file to read the highlights in, by book and in the order
//! of the book, with the notes about each book and those that cite it, and a page
//! for each author.
//!
//! The file holds everything it shows, loads nothing and sends nothing. It is a
//! copy of the moment: the archive and the notes stay the truth, and neither
//! can be changed from it.
//!
//! [`Browse`] is what the page shows, and a public shape other tools integrate
//! against, versioned the way [`crate::resolve::Clipping`] is.

use std::fs;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::Serialize;

use crate::archive::{Archive, Entry, EntryType};
use crate::list::{chapter_titles, flat};
use crate::order::in_book_order;
use crate::period::{Period, require_books};
use crate::references::{AllReferences, Reference, SourceNote, all_references};
use crate::sources::Sources;
use crate::stats::BookRef;

/// Bumped when a [`Browse`] field changes meaning or is removed; adding a field
/// does not bump it.
pub const BROWSE_VERSION: u32 = 1;

const PAGE: &str = include_str!("browse/page.html");
const STYLE: &str = include_str!("browse/style.css");
const SCRIPT: &str = include_str!("browse/script.js");
/// In every page, so that no other file is ever written over.
const MARK: &str = r#"<meta name="generator" content="florilegium">"#;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Browse {
    pub version: u32,
    /// When it was made, UTC.
    pub made: String,
    /// The notes that were searched; null if none were.
    pub notes: Option<Notes>,
    /// Every source, in title order, also those without highlights or notes.
    pub books: Vec<BrowseBook>,
    /// Every author with a record, in name order. What they made has their ID in
    /// its `author_ids`.
    pub authors: Vec<BrowseAuthor>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notes {
    /// The folder's full path.
    pub folder: String,
    /// Whether it is (in) an Obsidian vault, so that Obsidian can open them.
    pub obsidian: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrowseBook {
    #[serde(flatten)]
    pub book: BookRef,
    /// Which author each of its `authors` is; null for one without a record.
    pub author_ids: Vec<Option<String>>,
    /// E.g. `book`, `video` or `article`, where known.
    pub kind: Option<String>,
    /// In the order of the book; those without a known place come last.
    pub entries: Vec<BrowseEntry>,
    /// Shows it in calibre; null if calibre doesn't have it or wasn't asked.
    pub open: Option<String>,
    /// The notes about the source, in its order.
    pub notes: Vec<SourceNote>,
    /// Links to the source as a whole, also those that make a note one of `notes`.
    pub references: Vec<Reference>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrowseAuthor {
    pub id: String,
    pub name: String,
    pub other_names: Vec<String>,
    pub kind: Option<String>,
    /// The day the user first noted them, `YYYY-MM-DD`, where known.
    pub created: Option<String>,
    /// The notes about the author.
    pub notes: Vec<SourceNote>,
    /// Links to the author, also those that make a note one of `notes`.
    pub references: Vec<Reference>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrowseEntry {
    pub id: String,
    /// `highlight`, or `note` for a note attached to no highlight.
    #[serde(rename = "type")]
    pub kind: EntryType,
    /// `YYYY-MM-DD`; null without a date.
    pub day: Option<String>,
    /// Chapter titles, outermost first.
    pub chapter: Vec<String>,
    pub text: Option<String>,
    pub note: Option<String>,
    /// Whether its place in the book is known.
    pub placed: bool,
    /// Opens calibre's viewer there, or at the start if its place isn't known;
    /// null if calibre doesn't have the book or wasn't asked.
    pub open: Option<String>,
    /// The line that cites it in a `flor` block.
    pub citation: String,
    /// Where it is cited, by file and line.
    pub references: Vec<Reference>,
}

/// Gather what the page shows. `made` is the time it is made at. Without a
/// `library`, nothing links to calibre, and a source only calibre has is left out.
/// `kind_column` is the calibre column that says what each item is.
pub fn browse(
    dir: &Path,
    notes: Option<&Path>,
    (library, kind_column): (Option<&Path>, Option<&str>),
    period: &Period,
    made: Timestamp,
) -> Result<Browse, String> {
    let archive = Archive::load(dir)?;
    require_books(&archive)?;
    let mut refs = match notes {
        Some(notes) => all_references(notes, &archive)?,
        None => AllReferences::default(),
    };
    let sources = Sources::of(&archive, library, kind_column)?;
    let mut books = Vec::new();
    for b in &archive.books {
        let live = b.data.entries.iter().filter(|e| !e.deleted);
        let (placed, unplaced) = in_book_order(live);
        let linked = refs.sources.remove(&b.data.book.id).unwrap_or_default();
        let title = flat(b.data.book.cited_as());
        let source = sources.lookup(&b.data.book.id);
        let mut entry = |e: &Entry, placed: bool| -> Result<BrowseEntry, String> {
            let day = period.covers(e)?.flatten().map(|(_, day)| day.to_string());
            Ok(BrowseEntry {
                id: e.id.clone(),
                kind: e.kind,
                day,
                chapter: chapter_titles(e),
                text: e.text.clone(),
                note: e.note.clone(),
                placed,
                open: source.open_at(e),
                citation: format!("{} {title}", e.id),
                references: refs.highlights.remove(&e.id).unwrap_or_default(),
            })
        };
        let mut entries = Vec::new();
        for (e, known) in placed
            .iter()
            .map(|e| (e, true))
            .chain(unplaced.iter().map(|e| (e, false)))
        {
            entries.push(entry(e, known)?);
        }
        books.push(BrowseBook {
            // As calibre writes them, if it has the book.
            book: BookRef {
                authors: source.authors,
                ..BookRef::of(b)
            },
            author_ids: source.author_ids,
            kind: source.kind,
            entries,
            open: source.open,
            notes: refs.notes.remove(&b.data.book.id).unwrap_or_default(),
            references: linked,
        });
    }
    for s in sources.all() {
        let (Some(id), Some(title)) = (s.id, s.title) else {
            continue;
        };
        if archive.source(&id).is_some() {
            continue;
        }
        books.push(BrowseBook {
            entries: Vec::new(),
            kind: s.kind,
            open: s.open,
            notes: refs.notes.remove(&id).unwrap_or_default(),
            references: refs.sources.remove(&id).unwrap_or_default(),
            author_ids: s.author_ids,
            book: BookRef {
                file: None,
                id,
                title,
                short_title: s.short_title,
                authors: s.authors,
                calibre_uuid: s.calibre_uuid,
            },
        });
    }
    books.sort_by_key(|b| (b.book.title.to_lowercase(), b.book.id.clone()));
    let mut authors: Vec<BrowseAuthor> = Vec::new();
    for a in &archive.authors.all {
        authors.push(BrowseAuthor {
            id: a.id.clone(),
            name: a.name.clone(),
            other_names: a.other_names.clone(),
            kind: a.kind.clone(),
            created: a.created.clone(),
            notes: refs.notes.remove(&a.id).unwrap_or_default(),
            references: refs.authors.remove(&a.id).unwrap_or_default(),
        });
    }
    authors.sort_by_key(|a| (a.name.to_lowercase(), a.id.clone()));
    Ok(Browse {
        version: BROWSE_VERSION,
        made: crate::archive::format_timestamp(made),
        notes: notes.map(folder).transpose()?,
        books,
        authors,
    })
}

fn folder(notes: &Path) -> Result<Notes, String> {
    let full = notes
        .canonicalize()
        .map_err(|e| format!("cannot read {}: {e}", notes.display()))?;
    Ok(Notes {
        obsidian: full.ancestors().any(|d| d.join(".obsidian").is_dir()),
        folder: full.to_string_lossy().into_owned(),
    })
}

/// The whole page, with nothing to load from elsewhere.
pub fn page(b: &Browse) -> String {
    // No `<`, so that no text from a book can end the script element.
    let data = serde_json::to_string(b)
        .expect("browse serialises")
        .replace('<', "\\u003c");
    // The data goes in last: text in it can look like a placeholder.
    PAGE.replace("{{mark}}", MARK)
        .replace("{{style}}", STYLE)
        .replace("{{script}}", SCRIPT)
        .replacen("{{data}}", &data, 1)
}

/// Write the page where only the user can read it. Refuses to replace a file
/// that isn't such a page.
pub fn write(path: &Path, page: &str) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    if path.exists() && !fs::read_to_string(path).is_ok_and(|old| old.contains(MARK)) {
        return Err(format!(
            "{} exists and isn't a page this command made; not replacing it",
            path.display()
        ));
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(failed)?;
    }
    let tmp = path.with_extension("html.tmp");
    // Left over from a run that was cut off, perhaps with other permissions.
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp).map_err(failed)?;
    std::io::Write::write_all(&mut file, page.as_bytes()).map_err(failed)?;
    fs::rename(&tmp, path).map_err(failed)
}

/// Where the page goes unless told otherwise: the user's cache folder, as it
/// can always be made again.
pub fn default_path() -> Result<PathBuf, String> {
    let cache = match std::env::var_os("XDG_CACHE_HOME").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => {
            PathBuf::from(std::env::var_os("HOME").ok_or("no HOME; pass --out")?).join(".cache")
        }
    };
    Ok(cache.join("florilegium").join("browse.html"))
}
