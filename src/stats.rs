//! `stats`: how much was highlighted when, over the archive and per book. No
//! highlight text, note or entry ID ever appears here.
//!
//! [`Stats`] is a public shape other tools integrate against, versioned the
//! way [`crate::resolve::Clipping`] is.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;

use crate::archive::{Archive, Entry, EntryType, LoadedBook, format_timestamp};
use crate::period::{Made, Period, has_note, require_books};

/// Bumped when a [`Stats`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const STATS_VERSION: u32 = 1;

/// Counts over every live entry; tombstones are left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub version: u32,
    /// The IANA zone whose calendar days `days` and `newest_day` use.
    pub timezone: String,
    /// The range asked for, both ends included; null where open.
    pub since: Option<String>,
    pub until: Option<String>,
    /// Everything in the range.
    #[serde(flatten)]
    pub total: Figures,
    /// Per book, most highlights first, without books that have none.
    pub books: Vec<BookStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookStats {
    #[serde(flatten)]
    pub book: BookRef,
    #[serde(flatten)]
    pub figures: Figures,
}

/// A book as `stats` and `highlights` name it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookRef {
    /// The book's file name in the archive, which every book has and
    /// `highlights --book` takes. Null only in `browse`, for a source that is
    /// just in calibre.
    pub file: Option<String>,
    /// The source's own ID, which links in notes use.
    pub id: String,
    pub title: String,
    pub short_title: Option<String>,
    pub authors: Vec<String>,
    /// calibre's ID for the book, where known.
    pub calibre_uuid: Option<String>,
}

impl BookRef {
    pub fn of(b: &LoadedBook) -> BookRef {
        BookRef {
            file: Some(b.file_name.clone()),
            id: b.data.book.id.clone(),
            title: b.data.book.title.clone(),
            short_title: b.data.book.short_title.clone(),
            authors: b.data.book.authors.clone(),
            calibre_uuid: b.data.book.calibre_uuid.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Figures {
    /// All highlights, dated or not.
    pub highlights: usize,
    /// Highlights that have a note.
    pub with_note: usize,
    /// Highlights without a date, which `days` cannot include; none are in a
    /// range that has a start or an end.
    pub undated: usize,
    /// Notes attached to no highlight; not counted anywhere else.
    pub orphan_notes: usize,
    /// Date of the newest highlight, UTC, `YYYY-MM-DDTHH:MM:SS.mmmZ`.
    pub newest: Option<String>,
    pub newest_day: Option<String>,
    /// Oldest first; days without highlights are left out. Null when left out
    /// on request.
    pub days: Option<Vec<Day>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Day {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub highlights: usize,
    pub with_note: usize,
}

/// Count what `period` covers of the archive in `dir` by calendar day, in
/// total and per book.
pub fn stats(dir: &Path, period: &Period) -> Result<Stats, String> {
    let archive = Archive::load(dir)?;
    require_books(&archive)?;
    let mut total = Tally::default();
    let mut books = Vec::new();
    for b in &archive.books {
        let mut tally = Tally::default();
        for e in &b.data.entries {
            if let Some(made) = period.covers(e)? {
                total.add(e, made);
                tally.add(e, made);
            }
        }
        if tally.highlights > 0 {
            books.push(BookStats {
                book: BookRef::of(b),
                figures: tally.figures(period),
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
        timezone: period.timezone.clone(),
        since: period.since.map(|d| d.to_string()),
        until: period.until.map(|d| d.to_string()),
        total: total.figures(period),
        books,
    })
}

impl Stats {
    /// The totals alone, a much smaller answer over a long range.
    pub fn without_days(mut self) -> Stats {
        self.total.days = None;
        for b in &mut self.books {
            b.figures.days = None;
        }
        self
    }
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
    fn add(&mut self, e: &Entry, made: Made) {
        if e.kind == EntryType::Note {
            self.orphan_notes += 1;
            return;
        }
        let noted = usize::from(has_note(e));
        self.highlights += 1;
        self.with_note += noted;
        let Some((t, day)) = made else {
            self.undated += 1;
            return;
        };
        self.newest = self.newest.max(Some(t));
        let day = self.days.entry(day).or_default();
        day.0 += 1;
        day.1 += noted;
    }

    fn figures(self, period: &Period) -> Figures {
        let days = self.days.into_iter();
        Figures {
            highlights: self.highlights,
            with_note: self.with_note,
            undated: self.undated,
            orphan_notes: self.orphan_notes,
            newest: self.newest.map(format_timestamp),
            newest_day: self.newest.map(|t| period.day(t).to_string()),
            days: Some(
                days.map(|(day, (highlights, with_note))| Day {
                    day: day.to_string(),
                    highlights,
                    with_note,
                })
                .collect(),
            ),
        }
    }
}
