//! `sources`: the books, articles and videos a note can cite as a whole.
//!
//! Everything in the calibre library is a source, with or without highlights.
//! It goes by calibre's book UUID, which outlasts new files, new titles and a
//! rebuilt library. A source that has left calibre still resolves from the
//! archive if it has highlights there.
//!
//! [`Source`] is a public shape other tools integrate against, versioned the
//! way [`crate::resolve::Clipping`] is.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use uuid::Uuid;

use crate::archive::{Archive, EntryType};
use crate::calibre::db::{CalibreBook, Library};
use crate::list::flat;

/// Bumped when a [`Source`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const SOURCE_VERSION: u32 = 1;

/// What a link to a source starts with, before the UUID.
pub const LINK_PREFIX: &str = "flor:source/";

/// Every field is always present, null or empty when it does not apply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Source {
    pub version: u32,
    /// The ID that was asked for.
    pub queried: String,
    /// `found` or `unknown`.
    pub status: &'static str,
    /// calibre's UUID for it.
    pub id: Option<String>,
    pub title: Option<String>,
    /// What `link` calls it, if it has a short title.
    pub short_title: Option<String>,
    pub authors: Vec<String>,
    /// The formats calibre holds, e.g. `EPUB`.
    pub formats: Vec<String>,
    /// How many highlights the archive has from it.
    pub highlights: usize,
    /// Shows it in calibre; null if calibre no longer has it.
    pub open: Option<String>,
    /// A Markdown link that cites it, ready to paste.
    pub link: Option<String>,
}

/// The calibre library and the archive, read once for many lookups.
pub struct Sources {
    library_name: String,
    calibre: BTreeMap<String, CalibreBook>,
    archived: BTreeMap<String, Archived>,
}

#[derive(Default)]
struct Archived {
    title: String,
    short_title: Option<String>,
    authors: Vec<String>,
    highlights: usize,
}

impl Sources {
    pub fn load(library: &Path, archive: &Path) -> Result<Sources, String> {
        let calibre = Library::open(library)?
            .books()?
            .into_values()
            .filter_map(|b| Some((b.uuid.as_ref()?.to_lowercase(), b)))
            .collect();
        let mut archived: BTreeMap<String, Archived> = BTreeMap::new();
        for b in &Archive::load(archive)?.books {
            let Some(uuid) = &b.data.book.calibre_uuid else {
                continue;
            };
            let a = archived.entry(uuid.to_lowercase()).or_default();
            a.title = b.data.book.title.clone();
            if a.short_title.is_none() {
                a.short_title = b.data.book.short_title.clone();
            }
            a.authors = b.data.book.authors.clone();
            a.highlights += b
                .data
                .entries
                .iter()
                .filter(|e| !e.deleted && e.kind == EntryType::Highlight)
                .count();
        }
        // The folder may be given as `.` or through a link.
        let root = library
            .canonicalize()
            .unwrap_or_else(|_| library.to_path_buf());
        Ok(Sources {
            library_name: root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            calibre,
            archived,
        })
    }

    /// Everything in the calibre library, in title order.
    pub fn all(&self) -> Vec<Source> {
        let mut out: Vec<Source> = self.calibre.keys().map(|id| self.lookup(id)).collect();
        out.sort_by_key(|s| (s.title.as_ref().map(|t| t.to_lowercase()), s.id.clone()));
        out
    }

    pub fn lookup(&self, queried: &str) -> Source {
        let id = queried.to_lowercase();
        let book = self.calibre.get(&id);
        let archived = self.archived.get(&id);
        let (title, authors) = match (book, archived) {
            (Some(b), _) => (Some(b.title.clone()), b.authors.clone()),
            (None, Some(a)) => (Some(a.title.clone()), a.authors.clone()),
            (None, None) => (None, Vec::new()),
        };
        let short_title = archived.and_then(|a| a.short_title.clone());
        Source {
            version: SOURCE_VERSION,
            queried: queried.to_string(),
            status: if title.is_some() { "found" } else { "unknown" },
            link: title
                .as_ref()
                .map(|t| link(short_title.as_ref().unwrap_or(t), &id)),
            id: title.is_some().then_some(id),
            title,
            short_title,
            authors,
            formats: book.map_or_else(Vec::new, |b| b.formats.keys().cloned().collect()),
            highlights: archived.map_or(0, |a| a.highlights),
            open: book.map(|b| show_in_calibre(&self.library_name, b.id)),
        }
    }
}

impl Source {
    /// One line for searching and picking: ID, title, authors, link and
    /// short title, separated by tabs.
    pub fn line(&self) -> String {
        [
            self.id.as_deref().unwrap_or(""),
            self.title.as_deref().unwrap_or(""),
            &self.authors.join("; "),
            self.link.as_deref().unwrap_or(""),
            self.short_title.as_deref().unwrap_or(""),
        ]
        .map(flat)
        .join("\t")
    }
}

pub fn is_source_id(id: &str) -> bool {
    id.len() == 36 && Uuid::try_parse(id).is_ok()
}

/// `[title](flor:source/ID)`, with the title escaped so that it reads as it is.
pub fn link(title: &str, id: &str) -> String {
    let mut text = String::new();
    for c in flat(title).chars() {
        if matches!(c, '\\' | '[' | ']' | '`' | '*' | '_' | '<') {
            text.push('\\');
        }
        text.push(c);
    }
    format!("[{text}]({LINK_PREFIX}{id})")
}

/// calibre's own link to a book. calibre names a library by its folder, with
/// `_` for spaces, and takes any other name as hex.
fn show_in_calibre(library_name: &str, book: i64) -> String {
    let name = library_name.replace(' ', "_");
    let plain = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.');
    let name = if name.bytes().all(plain) {
        name
    } else {
        let hex: String = name.bytes().map(|b| format!("{b:02x}")).collect();
        format!("_hex_-{hex}")
    };
    format!("calibre://show-book/{name}/{book}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibre_links_name_the_library_the_way_calibre_does() {
        assert_eq!(
            show_in_calibre("My Library", 7),
            "calibre://show-book/My_Library/7"
        );
        assert_eq!(
            show_in_calibre("Bücher", 7),
            "calibre://show-book/_hex_-42c3bc63686572/7"
        );
    }

    #[test]
    fn a_title_never_breaks_its_link() {
        assert_eq!(
            link("Trees [2nd ed.] *and* more", "x"),
            r"[Trees \[2nd ed.\] \*and\* more](flor:source/x)"
        );
    }
}
