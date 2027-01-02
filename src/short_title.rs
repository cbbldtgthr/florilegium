//! `short-title`: a short name for a source, such as `Orchard` for a book with
//! a long subtitle, used wherever a citation is written. The full title stays.
//!
//! It lives in the source's book file. A source without highlights gets a file
//! without entries, which also keeps its title and authors outside calibre.
//!
//! [`ShortTitleReport`] is a public shape other tools integrate against,
//! versioned the way [`crate::resolve::Clipping`] is.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::archive::{Archive, Book};
use crate::calibre::db::{CalibreBook, Library};
use crate::norm::norm_v1;
use crate::sources::Sources;

/// Bumped when a [`ShortTitleReport`] field changes meaning or is removed;
/// adding a field does not bump it.
pub const SHORT_TITLE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Set(String),
    Remove,
}

/// Every field is always present, null when it does not apply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShortTitleReport {
    pub version: u32,
    /// The ID that was asked for.
    pub queried: String,
    /// `set`, `removed`, `unchanged` or `conflict` (another source goes by that
    /// name, so nothing changed); `found` when only reading; or `unknown`.
    pub status: &'static str,
    /// The source's own ID.
    pub id: Option<String>,
    pub title: Option<String>,
    /// The short title the archive holds now.
    pub short_title: Option<String>,
    /// The one it held before.
    pub previous: Option<String>,
    /// For `conflict`: the full title of the source that goes by that name.
    pub conflict: Option<String>,
}

/// Change the short title of the source with this ID, or only read it. Without
/// a library, only sources in the archive are known.
pub fn short_title(
    dir: &Path,
    library: Option<&Path>,
    queried: &str,
    change: Option<&Change>,
    dry_run: bool,
) -> Result<ShortTitleReport, String> {
    let mut archive = Archive::load(dir)?;
    let calibre = match library {
        Some(l) => Library::open(l)?.books()?,
        None => BTreeMap::new(),
    };
    let files: Vec<usize> = (0..archive.books.len())
        .filter(|&i| archive.books[i].data.book.goes_by(queried))
        .collect();
    let source = Sources::of(&archive, library, None)?.lookup(queried);
    let uuid = source.calibre_uuid.clone();
    let in_calibre = |b: &CalibreBook| {
        let (theirs, ours) = (b.uuid.as_ref(), uuid.as_ref());
        theirs
            .zip(ours)
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    let known = calibre.values().find(|b| in_calibre(b));
    let mut report = ShortTitleReport {
        version: SHORT_TITLE_VERSION,
        queried: queried.to_string(),
        status: "unknown",
        id: None,
        title: None,
        short_title: None,
        previous: None,
        conflict: None,
    };
    let (Some(id), Some(title)) = (source.id, source.title) else {
        return Ok(report);
    };
    report.id = Some(id.clone());
    report.title = Some(title.clone());
    report.previous = files
        .iter()
        .find_map(|&i| archive.books[i].data.book.short_title.clone());
    report.short_title = report.previous.clone();

    let wanted = match change {
        None => {
            report.status = "found";
            return Ok(report);
        }
        Some(Change::Remove) => None,
        Some(Change::Set(t)) => {
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if t.is_empty() {
                return Err("the short title is empty; use --remove to take one away".into());
            }
            if name_key(&t) == name_key(&title) {
                return Err("that is its full title, which it goes by without a short one".into());
            }
            Some(t)
        }
    };
    if wanted == report.previous {
        report.status = "unchanged";
        return Ok(report);
    }
    if let Some(t) = &wanted
        && let Some(other) = other_named(t, &archive, &files, &calibre, in_calibre)
    {
        report.status = "conflict";
        report.conflict = Some(other);
        return Ok(report);
    }

    report.status = if wanted.is_some() { "set" } else { "removed" };
    report.short_title = wanted.clone();
    if files.is_empty() {
        let book = known.expect("a source without a file is in calibre");
        let book = Book {
            title: book.title.clone(),
            authors: book.authors.clone(),
            kindle_titles: Vec::new(),
            calibre_uuid: book.uuid.clone(),
            short_title: wanted,
            ..Book::default()
        };
        let key = format!("calibre:{}", book.calibre_uuid.as_deref().unwrap_or(&id));
        archive.add_book(book, &key);
    } else {
        for &i in files.iter().rev() {
            archive.books[i].data.book.short_title = wanted.clone();
            // It was only there to hold the short title.
            if archive.books[i].data.is_blank() {
                archive.remove_book(i);
            }
        }
    }
    archive.save(dry_run)?;
    Ok(report)
}

/// The full title of another source that goes by `name`, in full or in short.
fn other_named(
    name: &str,
    archive: &Archive,
    files: &[usize],
    calibre: &BTreeMap<i64, CalibreBook>,
    is_it: impl Fn(&CalibreBook) -> bool,
) -> Option<String> {
    let key = name_key(name);
    let others = archive.books.iter().enumerate();
    let others = others.filter(|(i, _)| !files.contains(i));
    let archived = others.map(|(_, b)| &b.data.book).find(|b| {
        let short = b.short_title.as_deref();
        name_key(&b.title) == key || short.is_some_and(|s| name_key(s) == key)
    });
    let in_calibre = || {
        let mut others = calibre.values().filter(|b| !is_it(b));
        others.find(|b| name_key(&b.title) == key)
    };
    archived
        .map(|b| b.title.clone())
        .or_else(|| in_calibre().map(|b| b.title.clone()))
}

/// What two names are compared by: spacing, case and the style of quote marks
/// don't tell sources apart.
pub fn name_key(name: &str) -> String {
    norm_v1(name).to_lowercase()
}
