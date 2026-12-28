//! Which entries a range of days covers. `stats` counts and `highlights`
//! lists through the same [`Period`], so a list always matches its count.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::archive::{Archive, Entry};

/// A range of calendar days in one time zone, both ends included and either
/// end open.
#[derive(Debug, Clone)]
pub struct Period {
    /// The IANA zone whose calendar days are used.
    pub timezone: String,
    pub since: Option<Date>,
    pub until: Option<Date>,
    tz: TimeZone,
}

/// When an entry was made; null for one without a date.
pub type Made = Option<(Timestamp, Date)>;

impl Period {
    pub fn new(timezone: &str, since: Option<Date>, until: Option<Date>) -> Result<Period, String> {
        if let (Some(since), Some(until)) = (since, until)
            && since > until
        {
            return Err(format!(
                "the range starts on {since}, after it ends on {until}"
            ));
        }
        Ok(Period {
            timezone: timezone.to_string(),
            since,
            until,
            tz: TimeZone::get(timezone)
                .map_err(|e| format!("unknown timezone {timezone:?}: {e}"))?,
        })
    }

    /// Whether the entry is covered, and when it was made. Tombstones never
    /// are; an undated entry is covered only when both ends are open. A date
    /// that cannot be read is an error.
    pub fn covers(&self, e: &Entry) -> Result<Option<Made>, String> {
        if e.deleted {
            return Ok(None);
        }
        let Some(created) = &e.created else {
            let open = self.since.is_none() && self.until.is_none();
            return Ok(open.then_some(None));
        };
        let t: Timestamp = created.parse().map_err(|_| {
            format!("an entry has an unreadable date {created:?}; run check to find it")
        })?;
        let day = self.day(t);
        let inside = self.since.is_none_or(|f| day >= f) && self.until.is_none_or(|l| day <= l);
        Ok(inside.then_some(Some((t, day))))
    }

    pub fn day(&self, t: Timestamp) -> Date {
        self.tz.to_datetime(t).date()
    }
}

/// A day given as `YYYY-MM-DD`.
pub fn parse_day(s: &str) -> Result<Date, String> {
    Date::strptime("%Y-%m-%d", s).map_err(|_| format!("{s:?} is not a day like 2026-01-31"))
}

pub fn has_note(e: &Entry) -> bool {
    e.note.as_deref().is_some_and(|n| !n.trim().is_empty())
}

/// Refuse a folder without any book file: a wrong path must not read as "no
/// highlights".
pub fn require_books(archive: &Archive) -> Result<(), String> {
    if archive.books.is_empty() {
        return Err(format!(
            "no book files in archive {}",
            archive.dir.display()
        ));
    }
    Ok(())
}
