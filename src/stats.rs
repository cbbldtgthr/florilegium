//! `stats`: how much was highlighted when, over the archive and per book. No
//! highlight text, note or entry ID ever appears here.
//!
//! [`Stats`] is a public shape other tools integrate against, versioned the
//! way [`crate::resolve::Clipping`] is.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;

use crate::archive::{Archive, Entry, EntryType, format_timestamp};
use crate::resolve::ClippingBook;

/// Bumped when a [`Stats`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const STATS_VERSION: u32 = 1;

/// Counts over every live entry; tombstones are left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub version: u32,
    /// The IANA zone whose calendar days `days` and `newest_day` use.
    pub timezone: String,
    /// The whole archive.
    #[serde(flatten)]
    pub total: Figures,
    /// Per book, most highlights first, without books that have none.
    pub books: Vec<BookStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookStats {
    #[serde(flatten)]
    pub book: ClippingBook,
    #[serde(flatten)]
    pub figures: Figures,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Figures {
    /// All highlights, dated or not.
    pub highlights: usize,
    /// Highlights that have a note.
    pub with_note: usize,
    /// Highlights without a date, which `days` cannot include.
    pub undated: usize,
    /// Notes attached to no highlight; not counted anywhere else.
    pub orphan_notes: usize,
    /// Date of the newest highlight, UTC, `YYYY-MM-DDTHH:MM:SS.mmmZ`.
    pub newest: Option<String>,
    pub newest_day: Option<String>,
    /// Oldest first; days without highlights are left out.
    pub days: Vec<Day>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Day {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub highlights: usize,
    pub with_note: usize,
}

/// Count the archive in `dir` by calendar day in `timezone`, in total and
/// per book. A folder without any book file is an error, since a wrong
/// path must not read as "no highlights"; so is a date that cannot be read.
pub fn stats(dir: &Path, timezone: &str) -> Result<Stats, String> {
    let tz = TimeZone::get(timezone).map_err(|e| format!("unknown timezone {timezone:?}: {e}"))?;
    let archive = Archive::load(dir)?;
    if archive.books.is_empty() {
        return Err(format!("no book files in archive {}", dir.display()));
    }
    let mut total = Tally::default();
    let mut books = Vec::new();
    for b in &archive.books {
        let mut tally = Tally::default();
        for e in b.data.entries.iter().filter(|e| !e.deleted) {
            total.add(e, &tz)?;
            tally.add(e, &tz)?;
        }
        if tally.highlights > 0 {
            books.push(BookStats {
                book: ClippingBook {
                    title: b.data.book.title.clone(),
                    authors: b.data.book.authors.clone(),
                    calibre_uuid: b.data.book.calibre_uuid.clone(),
                },
                figures: tally.figures(&tz),
            });
        }
    }
    // A stable sort: ties beyond the title stay in file name order.
    books.sort_by_key(|b| {
        (
            std::cmp::Reverse(b.figures.highlights),
            b.book.title.to_lowercase(),
        )
    });
    Ok(Stats {
        version: STATS_VERSION,
        timezone: timezone.to_string(),
        total: total.figures(&tz),
        books,
    })
}

#[derive(Default)]
struct Tally {
    highlights: usize,
    with_note: usize,
    undated: usize,
    orphan_notes: usize,
    newest: Option<Timestamp>,
    /// Highlights, and how many of them have a note.
    days: BTreeMap<Date, (usize, usize)>,
}

impl Tally {
    fn add(&mut self, e: &Entry, tz: &TimeZone) -> Result<(), String> {
        if e.kind == EntryType::Note {
            self.orphan_notes += 1;
            return Ok(());
        }
        let noted = usize::from(e.note.as_deref().is_some_and(|n| !n.trim().is_empty()));
        self.highlights += 1;
        self.with_note += noted;
        let Some(created) = &e.created else {
            self.undated += 1;
            return Ok(());
        };
        let t: Timestamp = created.parse().map_err(|_| {
            format!("an entry has an unreadable date {created:?}; run check to find it")
        })?;
        self.newest = self.newest.max(Some(t));
        let day = self.days.entry(tz.to_datetime(t).date()).or_default();
        day.0 += 1;
        day.1 += noted;
        Ok(())
    }

    fn figures(self, tz: &TimeZone) -> Figures {
        Figures {
            highlights: self.highlights,
            with_note: self.with_note,
            undated: self.undated,
            orphan_notes: self.orphan_notes,
            newest: self.newest.map(format_timestamp),
            newest_day: self.newest.map(|t| tz.to_datetime(t).date().to_string()),
            days: self
                .days
                .into_iter()
                .map(|(day, (highlights, with_note))| Day {
                    day: day.to_string(),
                    highlights,
                    with_note,
                })
                .collect(),
        }
    }
}
