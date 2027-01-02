//! `sources`: the books, articles and videos a note can cite as a whole.
//!
//! A source goes by its own ID, which the archive keeps. One that calibre had
//! first has the same ID there; one that calibre doesn't have yet (the inbox)
//! got its ID here and keeps it once it is in calibre. So links never depend on
//! calibre, and the archive alone can say what most of them mean.
//!
//! [`Source`] is a public shape other tools integrate against, versioned the
//! way [`crate::resolve::Clipping`] is.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Serialize;
use uuid::Uuid;

use crate::archive::{Archive, Book, Entry, EntryType};
use crate::calibre::db::{CalibreBook, Library};
use crate::identifiers::web_address;
use crate::list::flat;

/// Bumped when a [`Source`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const SOURCE_VERSION: u32 = 1;

/// What a link to a source starts with, before the ID.
pub const LINK_PREFIX: &str = "flor:source/";

/// Every field is always present, null or empty when it does not apply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Source {
    pub version: u32,
    /// The ID that was asked for.
    pub queried: String,
    /// `found` or `unknown`.
    pub status: &'static str,
    /// The source's own ID, which can differ from the one asked for.
    pub id: Option<String>,
    /// E.g. `book`, `video` or `article`, where known.
    pub kind: Option<String>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    /// What `link` calls it, if it has a short title.
    pub short_title: Option<String>,
    pub authors: Vec<String>,
    /// Which author each name means; null for one without a record.
    pub author_ids: Vec<Option<String>>,
    /// A year, month or day.
    pub published: Option<String>,
    pub first_published: Option<String>,
    /// The day the user first noted it, `YYYY-MM-DD`, where known.
    pub created: Option<String>,
    /// By type, e.g. `isbn`: calibre's, and those given here.
    pub identifiers: BTreeMap<String, String>,
    /// The formats calibre holds, e.g. `EPUB`.
    pub formats: Vec<String>,
    /// How many highlights the archive has from it.
    pub highlights: usize,
    /// Which calibre book it is, also if calibre no longer has it.
    pub calibre_uuid: Option<String>,
    /// False for a source in the inbox.
    pub in_calibre: bool,
    /// Shows it in calibre; null if calibre doesn't have it.
    pub open: Option<String>,
    /// Its address on the web, where known.
    pub web: Option<String>,
    /// A Markdown link that cites it, ready to paste.
    pub link: Option<String>,
}

/// The calibre library and the archive, read once for many lookups.
pub struct Sources {
    /// In title order.
    all: Vec<Source>,
    /// Every ID that leads to a source, in lower case.
    by_id: HashMap<String, usize>,
}

impl Sources {
    pub fn load(library: &Path, archive: &Path) -> Result<Sources, String> {
        Sources::of(&Archive::load(archive)?, Some(library), None)
    }

    /// Every source in the archive, and with a `library` everything in calibre.
    /// `kind_column` is the calibre column that says what each item is.
    pub fn of(
        archive: &Archive,
        library: Option<&Path>,
        kind_column: Option<&str>,
    ) -> Result<Sources, String> {
        let mut books: BTreeMap<String, CalibreBook> = BTreeMap::new();
        let mut kinds = BTreeMap::new();
        let mut library_name = String::new();
        if let Some(path) = library {
            let library = Library::open(path)?;
            books = library
                .books()?
                .into_values()
                .filter_map(|b| Some((b.uuid.as_ref()?.to_lowercase(), b)))
                .collect();
            if let Some(column) = kind_column {
                kinds = library.column(column)?;
            }
            // The folder may be given as `.` or through a link.
            let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            if let Some(n) = root.file_name() {
                library_name = n.to_string_lossy().into_owned();
            }
        }
        let describe = |own: Option<&Book>, book: Option<&CalibreBook>| {
            let mut s = source(own, book);
            if let Some(b) = book {
                s.open = Some(show_in_calibre(&library_name, b.id));
                if s.kind.is_none() {
                    s.kind = kinds.get(&b.id).map(|k| k.trim().to_lowercase());
                }
            }
            s
        };

        let mut all: Vec<Source> = Vec::new();
        let mut by_id: HashMap<String, usize> = HashMap::new();
        for file in &archive.books {
            let b = &file.data.book;
            let calibre = b.calibre_uuid.as_ref().map(|u| u.to_lowercase());
            // Several files can hold one source; `check` reports them.
            let i = *by_id.entry(b.id.to_lowercase()).or_insert_with(|| {
                all.push(describe(
                    Some(b),
                    calibre.as_ref().and_then(|u| books.get(u)),
                ));
                all.len() - 1
            });
            if all[i].short_title.is_none() {
                all[i].short_title = b.short_title.clone();
            }
            all[i].highlights += file
                .data
                .entries
                .iter()
                .filter(|e| !e.deleted && e.kind == EntryType::Highlight)
                .count();
            for id in b.ids() {
                by_id.entry(id.to_lowercase()).or_insert(i);
            }
        }
        for (uuid, book) in &books {
            by_id.entry(uuid.clone()).or_insert_with(|| {
                all.push(describe(None, Some(book)));
                all.len() - 1
            });
        }

        for (i, s) in all.iter_mut().enumerate() {
            let is_this = |id: &str| by_id.get(&id.to_lowercase()) == Some(&i);
            let known = s.authors.iter().map(|n| archive.authors.named(n, is_this));
            s.author_ids = known
                .map(|a| a.map(|a| archive.authors.all[a].id.clone()))
                .collect();
            let name = s.short_title.as_ref().or(s.title.as_ref());
            s.link = name.zip(s.id.as_ref()).map(|(name, id)| link(name, id));
        }
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by_key(|&i| {
            let title = all[i].title.as_ref().map(|t| t.to_lowercase());
            (title, all[i].id.clone())
        });
        let mut place = vec![0; all.len()];
        for (new, &old) in order.iter().enumerate() {
            place[old] = new;
        }
        for i in by_id.values_mut() {
            *i = place[*i];
        }
        let all = order.iter().map(|&i| all[i].clone()).collect();
        Ok(Sources { all, by_id })
    }

    /// Every source, in title order.
    pub fn all(&self) -> Vec<Source> {
        self.all.clone()
    }

    pub fn lookup(&self, queried: &str) -> Source {
        let found = self.by_id.get(&queried.to_lowercase());
        let source = match found {
            Some(&i) => self.all[i].clone(),
            None => Source {
                status: "unknown",
                id: None,
                title: None,
                ..source(None, None)
            },
        };
        Source {
            queried: queried.to_string(),
            ..source
        }
    }
}

/// A record by itself, before it is in the archive.
pub fn of_record(book: &Book) -> Source {
    source(Some(book), None)
}

/// A source as the archive and calibre have it. calibre's title and authors are
/// shown, as a Kindle writes them its own way, unless they were given here.
fn source(own: Option<&Book>, calibre: Option<&CalibreBook>) -> Source {
    let details = own.and_then(|b| b.details.clone()).unwrap_or_default();
    let given = |field: &str| calibre.is_none() || details.own.iter().any(|o| o == field);
    let title = own
        .filter(|_| given("title"))
        .map(|b| b.title.clone())
        .or(calibre.map(|b| b.title.clone()));
    let authors = own
        .filter(|_| given("authors"))
        .map(|b| b.authors.clone())
        .or(calibre.map(|b| b.authors.clone()));
    let calibre_uuid = own
        .and_then(|b| b.calibre_uuid.clone())
        .or(calibre.and_then(|b| b.uuid.clone()))
        .map(|u| u.to_lowercase());
    let id = own.map(|b| b.id.clone()).or(calibre_uuid.clone());
    let mut identifiers = calibre.map_or_else(BTreeMap::new, |b| b.identifiers.clone());
    identifiers.extend(details.identifiers);
    Source {
        version: SOURCE_VERSION,
        queried: id.clone().unwrap_or_default(),
        status: "found",
        id,
        kind: details.kind,
        title,
        subtitle: details.subtitle,
        short_title: own.and_then(|b| b.short_title.clone()),
        author_ids: Vec::new(),
        authors: authors.unwrap_or_default(),
        published: details.published,
        first_published: details.first_published,
        created: details.created,
        web: web_address(&identifiers),
        identifiers,
        formats: calibre.map_or_else(Vec::new, |b| b.formats.keys().cloned().collect()),
        highlights: 0,
        calibre_uuid,
        in_calibre: calibre.is_some(),
        open: None,
        link: None,
    }
}

impl Source {
    /// Opens the book in calibre's viewer where an entry is, or at its start if
    /// the place isn't known. `None` if calibre has no format of it to open.
    pub fn open_at(&self, e: &Entry) -> Option<String> {
        let has = |format: &str| self.formats.iter().any(|f| f == format);
        let view = self.open.as_ref()?.replacen("show-book", "view-book", 1);
        let place = e.calibre.iter().find_map(|(format, anchor)| {
            let spine = anchor.get("spine_index")?.as_u64()?;
            let cfi = anchor.get("start_cfi")?.as_str()?;
            // calibre counts a book's files in steps of two, from 2.
            let at = format!("epubcfi(/{}{cfi})", 2 * (spine + 1));
            has(format).then_some((format.as_str(), at))
        });
        if let Some((format, at)) = place {
            return Some(format!("{view}/{format}?open_at={}", encoded(&at)));
        }
        let found = e.found_in.as_ref().map(|f| f.format.as_str());
        let format = found
            .filter(|f| has(f))
            .or(self.formats.first().map(String::as_str))?;
        // The viewer can search for a passage known to be in this text. A PDF opens
        // better in the program the user chose for it, which takes no place.
        let words = e.text.as_deref().map(opening).unwrap_or_default();
        if found == Some(format) && format != "PDF" && !words.is_empty() {
            let at = encoded(&format!("search:{words}"));
            return Some(format!("{view}/{format}?open_at={at}"));
        }
        Some(format!("{view}/{format}"))
    }

    /// One line for searching and picking: ID, title, authors, link, short title
    /// and kind, separated by tabs.
    pub fn line(&self) -> String {
        [
            self.id.as_deref().unwrap_or(""),
            self.title.as_deref().unwrap_or(""),
            &self.authors.join("; "),
            self.link.as_deref().unwrap_or(""),
            self.short_title.as_deref().unwrap_or(""),
            self.kind.as_deref().unwrap_or(""),
        ]
        .map(flat)
        .join("\t")
    }
}

/// The first words of a passage, enough to find it by. They end before any sign
/// that calibre reads as part of the link, as it decodes a link twice.
fn opening(text: &str) -> String {
    let line = text
        .trim()
        .split(['\n', '%', '&', '+', ';', '#', '='])
        .next();
    let mut out = String::new();
    for word in line.unwrap_or("").split_whitespace() {
        if out.len() + word.len() > 60 && !out.is_empty() {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// A value for a link's query.
fn encoded(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/:".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn is_source_id(id: &str) -> bool {
    id.len() == 36 && Uuid::try_parse(id).is_ok()
}

/// `[title](flor:source/ID)`, with the title escaped so that it reads as it is.
pub fn link(title: &str, id: &str) -> String {
    link_to(LINK_PREFIX, title, id)
}

pub(crate) fn link_to(prefix: &str, title: &str, id: &str) -> String {
    let mut text = String::new();
    for c in flat(title).chars() {
        if matches!(c, '\\' | '[' | ']' | '`' | '*' | '_' | '<') {
            text.push('\\');
        }
        text.push(c);
    }
    format!("[{text}]({prefix}{id})")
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
    fn a_highlight_opens_where_calibre_can_find_it() {
        let open = |formats: &[&str], calibre: serde_json::Value, found: Option<&str>| {
            let mut s = source(None, None);
            s.formats = formats.iter().map(|f| f.to_string()).collect();
            s.open = Some(show_in_calibre("My Library", 7));
            let found = found.map(|f| serde_json::json!({"format": f, "offset": 3}));
            let entry = serde_json::json!({"id": "x", "aliases": [], "type": "highlight",
                "text": "Pears don't fall far, and 100% of them fall", "note": null, "created": null,
                "deleted": false, "sources": [], "kindle": null, "calibre": calibre, "found_in": found});
            let url = s.open_at(&serde_json::from_value(entry).unwrap())?;
            let at = url.strip_prefix("calibre://view-book/My_Library/7/");
            Some(at.unwrap().to_string())
        };
        let anchor = serde_json::json!({"EPUB": {"spine_index": 6, "start_cfi": "/2/4[a b]/1:5"}});
        let none = serde_json::json!({});
        let is = |url: Option<String>, expected: &str| assert_eq!(url.as_deref(), Some(expected));
        is(
            open(&["AZW3", "EPUB"], anchor.clone(), None),
            "EPUB?open_at=epubcfi%28/14/2/4%5Ba%20b%5D/1:5%29",
        );
        // calibre no longer has the format the place is in.
        is(open(&["MOBI"], anchor.clone(), None), "MOBI");
        is(
            open(&["HTMLZ"], none.clone(), Some("HTMLZ")),
            "HTMLZ?open_at=search:Pears%20don%27t%20fall%20far%2C%20and%20100",
        );
        is(open(&["PDF"], none, Some("PDF")), "PDF");
        assert_eq!(open(&[], anchor, None), None);
    }

    #[test]
    fn a_title_never_breaks_its_link() {
        assert_eq!(
            link("Trees [2nd ed.] *and* more", "x"),
            r"[Trees \[2nd ed.\] \*and\* more](flor:source/x)"
        );
    }
}
