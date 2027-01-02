//! `add`: put quotes in the archive that no reader recorded, such as ones
//! copied by hand into notes over the years.
//!
//! A quote needs its source's ID, its text and its date, and gets
//! an ID that lasts like any other. Its text has to be in the source, word for
//! word, or it is refused: the archive holds what a source says, not what
//! someone remembers of it. The calibre library is only read.
//!
//! [`NewQuote`] and [`Added`] are public shapes other tools integrate against;
//! `Added` is versioned the way [`crate::resolve::Clipping`] is.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::archive::{Archive, Book, Context, Entry, EntryType, HandBlock, format_timestamp};
use crate::calibre::WRITABLE_FORMAT;
use crate::calibre::db::{CalibreBook, Library};
use crate::config::Config;
use crate::derive::derive_entries;
use crate::id::{hand_id, key_v1};
use crate::kindle::replay::{comparable_text, share_text};
use crate::note::{Change, apply};
use crate::period::parse_day;
use crate::source_text::{Check, SourceTexts};
use crate::sources::is_source_id;

/// Bumped when an [`Added`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const ADDED_VERSION: u32 = 1;

/// One quote to add: one JSON object on a line of its own.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewQuote {
    /// The source's ID, as `flor sources` gives it.
    pub source: String,
    pub text: String,
    /// `YYYY-MM-DD` or a full timestamp; null if unknown. Never left out, so
    /// that a forgotten date is noticed.
    pub date: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// The words right before and after the passage, for one that is in the
    /// book more than once.
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
}

/// What became of one quote. Every field is always present.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Added {
    pub version: u32,
    /// The line of the input, counted from 1.
    pub line: usize,
    /// `created`; `exists`, if the archive had the passage already; `deleted`,
    /// if it had and it was deleted there; `refused`, if it couldn't be checked
    /// or isn't in the source; or `error`, if the line can't be used.
    pub status: &'static str,
    /// Why it was `refused`: `no-source` (calibre doesn't have it), `no-text`
    /// (it has no text to search, such as a scan) or `not-found`.
    pub reason: Option<&'static str>,
    /// For `not-found`: the formats searched, and the most similar passage.
    pub searched: Vec<String>,
    pub closest: Option<String>,
    pub id: Option<String>,
    /// The source's title.
    pub title: Option<String>,
    /// What to call the source in a citation, if it has a short title.
    pub short_title: Option<String>,
    /// What happened to the note given: `added`, `unchanged`, or `conflict` if
    /// the highlight has a different one, which stays. Null if none was given.
    pub note: Option<&'static str>,
    /// The note the highlight has now.
    pub current_note: Option<String>,
    /// Other highlights from this source that share much of the text.
    pub overlaps: Vec<Overlap>,
    /// Where it is in the source; null if it isn't in the archive, or its
    /// place was never looked up.
    pub place: Option<Place>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overlap {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    /// `exact`; `ambiguous`, if it is there more than once (give `before` or
    /// `after`); and for a highlight from a reader also `native` (calibre's
    /// own), `approximate` or `unmatched`.
    #[serde(rename = "match")]
    pub matched: String,
    /// Why it is `unmatched`, e.g. `no-epub`.
    pub reason: Option<String>,
    /// The format it is placed in, e.g. `EPUB` or `PDF`.
    pub format: Option<String>,
    /// The PDF's page, counted from 1.
    pub page: Option<u32>,
    /// How many times an `ambiguous` text is in the book.
    pub occurrences: Option<u64>,
    /// Chapter titles, outermost first.
    pub chapter: Vec<String>,
}

#[derive(Debug)]
pub struct AddReport {
    pub quotes: Vec<Added>,
    pub warnings: Vec<String>,
}

/// Add every quote in `input`, one JSON object per line. A line that can't be
/// used is reported and doesn't stop the others.
pub fn add(
    input: &str,
    dir: &Path,
    library: Option<&Path>,
    config: &Config,
    dry_run: bool,
) -> Result<AddReport, String> {
    let mut archive = Archive::load(dir)?;
    let timezone = config.parse_config().timezone;
    let tz = TimeZone::get(&timezone).map_err(|e| format!("unknown timezone {timezone:?}: {e}"))?;
    let mut warnings = Vec::new();
    // Finding a passage the archive already has needs no calibre.
    let calibre = match library.map(Library::open) {
        Some(Ok(l)) => Some(l),
        Some(Err(e)) => {
            warnings.push(format!(
                "{e}; new quotes can't be checked, so they are refused"
            ));
            None
        }
        None => {
            warnings.push(
                "no calibre library given; new quotes can't be checked, so they are refused".into(),
            );
            None
        }
    };
    let mut library = match &calibre {
        Some(l) => Some(Calibre {
            books: l
                .books()?
                .into_values()
                .filter_map(|b| Some((b.uuid.as_ref()?.to_lowercase(), b)))
                .collect(),
            texts: SourceTexts::new(l),
        }),
        None => None,
    };

    let mut quotes = Vec::new();
    // Book file and entry ID of what each line became, and those to place.
    let mut entries: Vec<Option<(usize, String)>> = Vec::new();
    let mut to_place: BTreeSet<(String, String)> = BTreeSet::new();
    for (i, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut added = Added {
            version: ADDED_VERSION,
            line: i + 1,
            status: "error",
            reason: None,
            searched: Vec::new(),
            closest: None,
            id: None,
            title: None,
            short_title: None,
            note: None,
            current_note: None,
            overlaps: Vec::new(),
            place: None,
            error: None,
        };
        let result = read(line, &tz).and_then(|(quote, created)| {
            let mut adding = Adding {
                archive: &mut archive,
                calibre: library.as_mut(),
                config,
                warnings: &mut warnings,
            };
            adding.add(&quote, created, &mut added)
        });
        match result {
            Ok(None) => entries.push(None),
            Ok(Some((book, id, place))) => {
                if place {
                    to_place.insert((archive.books[book].file_name.clone(), id.clone()));
                }
                entries.push(Some((book, id)));
            }
            Err(e) => {
                added.status = "error";
                added.error = Some(e);
                entries.push(None);
            }
        }
        quotes.push(added);
    }

    if let Some(library) = &calibre {
        derive_entries(library, &mut archive, &config.derive_config(), |file, e| {
            to_place.contains(&(file.to_string(), e.id.clone()))
        })?;
    }
    for (added, at) in quotes.iter_mut().zip(&entries) {
        if let Some((book, id)) = at
            && let Some(e) = archive.books[*book]
                .data
                .entries
                .iter()
                .find(|e| e.id == *id)
        {
            added.place = place_of(e);
        }
    }
    archive.save(dry_run)?;
    Ok(AddReport { quotes, warnings })
}

/// A line of input, checked, with its date as the archive keeps dates.
fn read(line: &str, tz: &TimeZone) -> Result<(NewQuote, Option<String>), String> {
    let value: Value = serde_json::from_str(line).map_err(|e| format!("not JSON: {e}"))?;
    if value.get("date").is_none() {
        return Err("no `date`; give null if it isn't known".into());
    }
    let q: NewQuote = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if !is_source_id(&q.source) {
        return Err(format!(
            "source {:?} is not a source's ID; `flor sources` lists them",
            q.source
        ));
    }
    if comparable_text(&q.text).is_empty() {
        return Err("the text is empty".into());
    }
    let created = match &q.date {
        None => None,
        // Noon, so that the day stays the same in any nearby time zone.
        Some(d) => Some(match parse_day(d) {
            Ok(day) => day
                .at(12, 0, 0, 0)
                .to_zoned(tz.clone())
                .map_err(|e| format!("date {d:?}: {e}"))?
                .timestamp(),
            Err(_) => d.parse::<Timestamp>().map_err(|_| {
                format!("date {d:?} is neither a day like 2026-01-31 nor a full timestamp")
            })?,
        }),
    };
    Ok((q, created.map(format_timestamp)))
}

/// The calibre library: its books by UUID, and their texts.
struct Calibre<'l> {
    books: BTreeMap<String, CalibreBook>,
    texts: SourceTexts<'l>,
}

struct Adding<'a, 'l> {
    archive: &'a mut Archive,
    calibre: Option<&'a mut Calibre<'l>>,
    config: &'a Config,
    warnings: &'a mut Vec<String>,
}

impl Adding<'_, '_> {
    /// Add one quote, or find the entry it already is. Gives the book file, the
    /// entry's ID and whether to work out its place in the EPUB; nothing for a
    /// quote that is refused.
    fn add(
        &mut self,
        q: &NewQuote,
        created: Option<String>,
        added: &mut Added,
    ) -> Result<Option<(usize, String, bool)>, String> {
        let source = q.source.to_lowercase();
        let own = self.archive.source(&source);
        let book = own.map(|i| &self.archive.books[i].data.book);
        // calibre knows it by its own ID, and quotes go by the source's.
        let in_calibre = book.map_or(Some(source.clone()), |b| {
            b.calibre_uuid.as_ref().map(|u| u.to_lowercase())
        });
        let in_calibre = in_calibre.unwrap_or_default();
        let source = book.map_or(source, |b| b.id.clone());
        let known = self.calibre.as_ref().and_then(|c| c.books.get(&in_calibre));
        let title = match (own, known) {
            (Some(i), _) => self.archive.books[i].data.book.title.clone(),
            (None, Some(book)) => book.title.clone(),
            (None, None) => {
                added.status = "refused";
                added.reason = Some("no-source");
                return Ok(None);
            }
        };
        added.title = Some(title.clone());
        added.short_title = own.and_then(|i| self.archive.books[i].data.book.short_title.clone());

        // A Kindle book not linked to calibre yet can hold the passage too.
        let key = key_v1(&title);
        let same_book = |i: usize| {
            let b = &self.archive.books[i].data.book;
            b.goes_by(&source) || (b.calibre_uuid.is_none() && key_v1(&b.title) == key)
        };
        let files: Vec<usize> = (0..self.archive.books.len())
            .filter(|&i| same_book(i))
            .collect();
        let wanted = comparable_text(&q.text);
        let mut existing = None;
        for &i in &files {
            for (j, e) in self.archive.books[i].data.entries.iter().enumerate() {
                let Some(text) = &e.text else { continue };
                if comparable_text(text) == wanted {
                    // A live entry before a deleted one.
                    let better = existing.is_none_or(|(_, _, deleted)| deleted && !e.deleted);
                    if better {
                        existing = Some((i, j, e.deleted));
                    }
                } else if !e.deleted && share_text(text, &q.text, &self.config.replay_config()) {
                    added.overlaps.push(Overlap {
                        id: e.id.clone(),
                        text: text.clone(),
                    });
                }
            }
        }

        let context = Context {
            before: q.before.clone().filter(|t| !t.trim().is_empty()),
            after: q.after.clone().filter(|t| !t.trim().is_empty()),
        };
        let context = (context != Context::default()).then_some(context);
        let mut check = |text: &str| -> Result<Option<Check>, String> {
            let Some(c) = self.calibre.as_mut() else {
                return Ok(None);
            };
            let Some(book) = c.books.get(&in_calibre) else {
                return Ok(None);
            };
            c.texts.check(book, text, context.as_ref()).map(Some)
        };
        let found_again = match existing {
            Some((_, _, false)) if context.is_some() => check(&q.text)?,
            _ => None,
        };
        let (book, entry, mut place) = match existing {
            Some((i, j, deleted)) => {
                let e = &mut self.archive.books[i].data.entries[j];
                added.status = if deleted { "deleted" } else { "exists" };
                added.id = Some(e.id.clone());
                if deleted {
                    return Ok(Some((i, e.id.clone(), false)));
                }
                (i, e, false)
            }
            None => {
                let (found_in, text) = match check(&q.text)? {
                    Some(Check::Found { place, words }) => (place, words),
                    refused => {
                        added.status = "refused";
                        added.reason = Some(match refused {
                            Some(Check::NotFound { searched, closest }) => {
                                added.searched = searched;
                                added.closest = closest;
                                "not-found"
                            }
                            Some(_) => "no-text",
                            None => "no-source",
                        });
                        return Ok(None);
                    }
                };
                let i = match own {
                    Some(i) => i,
                    None => {
                        if let Some(&other) = files.first() {
                            self.warnings.push(format!(
                                "{title:?} gets a new file, but {} may be the same book; join them with merge-books",
                                self.archive.books[other].file_name
                            ));
                        }
                        let known = self.calibre.as_ref().and_then(|c| c.books.get(&in_calibre));
                        let known = known.ok_or("no such source")?;
                        let book = Book {
                            title: known.title.clone(),
                            authors: known.authors.clone(),
                            kindle_titles: Vec::new(),
                            calibre_uuid: known.uuid.clone(),
                            ..Book::default()
                        };
                        self.archive.add_book(book, &format!("calibre:{source}"));
                        self.archive.books.len() - 1
                    }
                };
                let entries = &mut self.archive.books[i].data.entries;
                entries.push(Entry {
                    id: hand_id(&source, &text),
                    aliases: Vec::new(),
                    kind: EntryType::Highlight,
                    text: Some(text),
                    note: None,
                    created,
                    deleted: false,
                    sources: vec!["hand".into()],
                    kindle: None,
                    calibre: BTreeMap::new(),
                    hand: Some(HandBlock {
                        date: q.date.clone(),
                    }),
                    own_note: None,
                    context: context.clone(),
                    found_in: Some(found_in),
                    other: Default::default(),
                });
                added.status = "created";
                (i, entries.last_mut().expect("just added"), true)
            }
        };
        added.id = Some(entry.id.clone());
        // Saying which place is meant also helps a highlight that is there, as
        // long as its place isn't settled.
        let settled = place_of(entry)
            .is_some_and(|p| matches!(p.matched.as_str(), "exact" | "native" | "manual"));
        if context.is_some() && !settled && entry.context != context {
            if entry.found_in.is_some()
                && let Some(Check::Found { place, .. }) = found_again
            {
                entry.found_in = Some(place);
            }
            entry.context = context;
            place = true;
        }
        if let Some(note) = q.note.as_deref().filter(|n| !n.trim().is_empty()) {
            added.note = Some(apply(entry, &Change::Add(note.to_string()))?);
        }
        added.current_note = entry.note.clone();
        Ok(Some((book, entry.id.clone(), place)))
    }
}

fn place_match(e: &Entry) -> Option<&str> {
    e.calibre.get(WRITABLE_FORMAT)?.get("match")?.as_str()
}

/// An entry's place: in the EPUB if it has one there, or else where the quote
/// was found.
fn place_of(e: &Entry) -> Option<Place> {
    let matched = place_match(e);
    if let Some(f) = &e.found_in
        && matches!(matched, None | Some("unmatched"))
    {
        let several = f.occurrences.is_some();
        return Some(Place {
            matched: if several { "ambiguous" } else { "exact" }.into(),
            reason: None,
            format: Some(f.format.clone()),
            page: f.page,
            occurrences: f.occurrences.map(|n| n as u64),
            chapter: Vec::new(),
        });
    }
    let anchor = e.calibre.get(WRITABLE_FORMAT)?;
    let matched = matched?.to_string();
    Some(Place {
        reason: anchor
            .get("reason")
            .and_then(Value::as_str)
            .map(String::from),
        format: (matched != "unmatched").then(|| WRITABLE_FORMAT.into()),
        page: None,
        occurrences: anchor.get("occurrences").and_then(Value::as_u64),
        chapter: crate::list::chapter_titles(e),
        matched,
    })
}
