//! `highlights`: the highlights behind the counts `stats` gives, grouped by
//! book so a book is named once however many of its highlights follow.
//!
//! [`Highlights`] is a public shape other tools integrate against, versioned
//! the way [`crate::resolve::Clipping`] is.

use std::path::Path;

use serde::Serialize;

use crate::archive::{Archive, EntryType, LoadedBook};
use crate::list::chapter_titles;
use crate::period::{Period, has_note, require_books};
use crate::stats::BookRef;

/// Bumped when a [`Highlights`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const HIGHLIGHTS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Highlights {
    pub version: u32,
    /// The IANA zone whose calendar days are used.
    pub timezone: String,
    /// The range asked for, both ends included; null where open.
    pub since: Option<String>,
    pub until: Option<String>,
    /// How many highlights `books` holds in all.
    pub count: usize,
    /// In title order, without books that have none.
    pub books: Vec<BookHighlights>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookHighlights {
    #[serde(flatten)]
    pub book: BookRef,
    /// Oldest first, undated ones last.
    pub highlights: Vec<Highlight>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Highlight {
    pub id: String,
    /// `YYYY-MM-DD`; null for a highlight without a date.
    pub day: Option<String>,
    /// Chapter titles, outermost first.
    pub chapter: Vec<String>,
    pub text: Option<String>,
    pub note: Option<String>,
}

/// The highlights `period` covers, in all books or only those `books` names
/// (see [`is_named`]). A name matching no book is an error, so a typo never
/// reads as "nothing highlighted".
pub fn highlights(
    dir: &Path,
    period: &Period,
    books: &[String],
    only_with_note: bool,
) -> Result<Highlights, String> {
    let archive = Archive::load(dir)?;
    require_books(&archive)?;
    if let Some(name) = books
        .iter()
        .find(|n| !archive.books.iter().any(|b| is_named(b, n)))
    {
        return Err(format!(
            "no book has the file name, calibre UUID or title {name:?}"
        ));
    }
    let mut out = Vec::new();
    for b in &archive.books {
        if !books.is_empty() && !books.iter().any(|n| is_named(b, n)) {
            continue;
        }
        let mut found = Vec::new();
        for e in &b.data.entries {
            if e.kind == EntryType::Note || (only_with_note && !has_note(e)) {
                continue;
            }
            if let Some(made) = period.covers(e)? {
                found.push((made.is_none(), made, e));
            }
        }
        if found.is_empty() {
            continue;
        }
        found.sort_by(|a, b| (a.0, a.1, &a.2.id).cmp(&(b.0, b.1, &b.2.id)));
        out.push(BookHighlights {
            book: BookRef::of(b),
            highlights: found
                .into_iter()
                .map(|(_, made, e)| Highlight {
                    id: e.id.clone(),
                    day: made.map(|(_, day)| day.to_string()),
                    chapter: chapter_titles(e),
                    text: e.text.clone(),
                    note: e.note.clone(),
                })
                .collect(),
        });
    }
    out.sort_by_key(|b| (b.book.title.to_lowercase(), b.book.file.clone()));
    Ok(Highlights {
        version: HIGHLIGHTS_VERSION,
        timezone: period.timezone.clone(),
        since: period.since.map(|d| d.to_string()),
        until: period.until.map(|d| d.to_string()),
        count: out.iter().map(|b| b.highlights.len()).sum(),
        books: out,
    })
}

/// A book goes by its archive file name, its calibre UUID, or its whole or
/// short title in any case; a title two files share names both.
fn is_named(b: &LoadedBook, name: &str) -> bool {
    b.file_name == name
        || b.data.book.calibre_uuid.as_deref() == Some(name)
        || b.data.book.title.to_lowercase() == name.to_lowercase()
        || b.data.book.cited_as().to_lowercase() == name.to_lowercase()
}
