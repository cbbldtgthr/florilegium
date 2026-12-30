//! Parse `My Clippings.txt` into raw clippings, in file order.
//!
//! Nothing is skipped silently: every block becomes a clipping, a counted
//! drop (bookmark, clipping-limit stub), or a warning with its line number.

use jiff::civil::{DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp};

use crate::id::{EntryKind, Position};

/// Locale-dependent words and formats. Defaults are for an English Kindle.
#[derive(Debug, Clone)]
pub struct ParseConfig {
    pub separator: String,
    pub header_prefix: String,
    pub highlight: String,
    pub note: String,
    pub bookmark: String,
    pub location: String,
    pub page: String,
    pub added_on: String,
    /// Body texts marking a clipping-limit stub, compared after trimming.
    pub stub_markers: Vec<String>,
    /// `strptime` formats for the `Added on` date, tried in order.
    pub date_formats: Vec<String>,
    /// Whole words in the date replaced before parsing, e.g. `("janvier",
    /// "January")`, since `strptime` only reads English month and day names.
    pub date_words: Vec<(String, String)>,
    /// IANA zone the Kindle's clock was set to; its dates carry no zone.
    pub timezone: String,
    /// Stretches when the Kindle's clock was wrong, not overlapping.
    pub clock_corrections: Vec<ClockCorrection>,
}

/// Dates the Kindle gave while its clock was wrong, and how far to move them.
/// Only `created` moves: `raw_added_on`, and so the ID, stays as written.
#[derive(Debug, Clone)]
pub struct ClockCorrection {
    /// First and last wrong `Added on` date, both included.
    pub since: DateTime,
    pub until: DateTime,
    /// Added to the wrong date; negative for a clock that ran ahead.
    pub shift: Span,
}

impl ClockCorrection {
    /// `since` and `until` are a day or a day and time; a bare `until` day is
    /// included whole. `shift` is a length of time such as `400d 5h`.
    pub fn new(since: &str, until: &str, shift: &str) -> Result<ClockCorrection, String> {
        let read = |s: &str| -> Result<DateTime, String> {
            s.parse()
                .map_err(|_| format!("{s:?} is not a date like 2026-01-31 or 2026-01-31 18:05:00"))
        };
        let whole_day = until.parse::<jiff::civil::Date>().is_ok() && !until.contains(':');
        let mut last = read(until)?;
        if whole_day {
            last = last.date().to_datetime(Time::MAX);
        }
        let c = ClockCorrection {
            since: read(since)?,
            until: last,
            shift: shift
                .parse()
                .map_err(|_| format!("{shift:?} is not a length of time like \"400d 5h\""))?,
        };
        if c.since > c.until {
            return Err(format!(
                "the stretch starts on {since}, after it ends on {until}"
            ));
        }
        Ok(c)
    }

    fn covers(&self, raw: DateTime) -> bool {
        self.since <= raw && raw <= self.until
    }

    pub fn overlaps(&self, other: &ClockCorrection) -> bool {
        self.since <= other.until && other.since <= self.until
    }
}

impl Default for ParseConfig {
    fn default() -> Self {
        ParseConfig {
            separator: "==========".into(),
            header_prefix: "- Your ".into(),
            highlight: "Highlight".into(),
            note: "Note".into(),
            bookmark: "Bookmark".into(),
            location: "location".into(),
            page: "page".into(),
            added_on: "Added on".into(),
            stub_markers: vec![
                "<You have reached the clipping limit for this item>".into(),
                "You have reached the clipping limit for this item".into(),
            ],
            date_formats: vec!["%A, %d %B %Y %H:%M:%S".into()],
            date_words: Vec::new(),
            timezone: "Africa/Johannesburg".into(),
            clock_corrections: Vec::new(),
        }
    }
}

/// One highlight or note as it appears in the file.
#[derive(Debug, Clone, PartialEq)]
pub struct RawClipping {
    /// Position among kept clippings, in file order. Authoritative for recency.
    pub index: usize,
    /// 1-based line number of the title line.
    pub line: usize,
    /// The title line with any BOM removed and whitespace trimmed.
    pub title_line: String,
    /// The title line without its author group.
    pub title: String,
    /// The last parenthesised group of the title line, if non-empty.
    pub author: Option<String>,
    pub kind: EntryKind,
    pub location: Option<(u32, u32)>,
    pub page: Option<(u32, u32)>,
    /// The `Added on` value, verbatim.
    pub raw_added_on: String,
    /// `raw_added_on` read in the Kindle's zone, after any clock correction;
    /// `None` if no format matched.
    pub created: Option<Timestamp>,
    /// Highlighted text, or the note body for a note.
    pub text: String,
}

impl RawClipping {
    /// The position used for identity: a location wins over a page.
    pub fn position(&self) -> Position {
        match (self.location, self.page) {
            (Some((start, end)), _) => Position::Location { start, end },
            (None, Some((start, end))) => Position::Page { start, end },
            (None, None) => Position::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub line: usize,
    pub message: String,
    /// The offending block, truncated.
    pub raw: String,
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub clippings: Vec<RawClipping>,
    pub bookmarks: usize,
    pub stubs: usize,
    pub warnings: Vec<Warning>,
}

const RAW_EXCERPT_CHARS: usize = 200;

pub fn parse(input: &str, config: &ParseConfig) -> Result<Parsed, String> {
    let tz = TimeZone::get(&config.timezone)
        .map_err(|e| format!("unknown timezone {:?}: {e}", config.timezone))?;
    let mut out = Parsed::default();
    for block in blocks(input, &config.separator) {
        parse_block(&block, config, &tz, &mut out);
    }
    warn_of_wrong_clock(&mut out, &tz);
    Ok(out)
}

/// How far a date may fall behind the ones above it before the clock is
/// suspected; changing the Kindle's time zone moves it by less.
const CLOCK_TOLERANCE: SignedDuration = SignedDuration::from_hours(26);

/// The Kindle only appends, so dates that fall well behind the latest one
/// above them mean its clock was wrong. Each such stretch gets one warning; it
/// lasts until the dates catch up, or fall back again.
fn warn_of_wrong_clock(out: &mut Parsed, tz: &TimeZone) {
    let dated: Vec<(&RawClipping, Timestamp)> = out
        .clippings
        .iter()
        .filter_map(|c| Some((c, c.created?)))
        .collect();
    let mut warnings = Vec::new();
    let mut latest: Option<Timestamp> = None;
    let mut i = 0;
    while i < dated.len() {
        let (first, start) = dated[i];
        let before = match latest {
            Some(l) if l.duration_since(start) > CLOCK_TOLERANCE => l,
            _ => {
                latest = latest.max(Some(start));
                i += 1;
                continue;
            }
        };
        let mut end = start;
        let mut next = i + 1;
        while next < dated.len()
            && before > dated[next].1
            && end.duration_since(dated[next].1) <= CLOCK_TOLERANCE
        {
            end = end.max(dated[next].1);
            next += 1;
        }
        let day = |t: Timestamp| tz.to_datetime(t).strftime("%Y-%m-%d %H:%M").to_string();
        let least = before.duration_since(start);
        // Later entries bound the error only if they are not behind as well.
        let after = dated.get(next).map(|d| d.1).filter(|t| *t >= before);
        let follows = after.map_or(String::new(), |t| {
            format!(" and before one dated {}", day(t))
        });
        // No single error fits a stretch longer than the gap it sits in.
        let most = after
            .map(|t| t.duration_since(end))
            .filter(|most| *most >= least);
        let size = match most {
            Some(most) => format!(
                "between {} and {} slow",
                days_and_hours(least),
                days_and_hours(most)
            ),
            None => format!("at least {} slow", days_and_hours(least)),
        };
        warnings.push(Warning {
            line: first.line,
            message: format!(
                "the Kindle's clock looks wrong: {} clipping(s) from here to line {}, dated {} to {}, come after one dated {}{follows}. If these are the wrong ones, the clock was {size}; if not, the ones above are dated too late. Correct them with [[kindle.clock_corrections]] in config.toml",
                next - i,
                dated[next - 1].0.line,
                day(start),
                day(end),
                day(before),
            ),
            raw: first.raw_added_on.clone(),
        });
        i = next;
    }
    out.warnings.extend(warnings);
}

fn days_and_hours(d: SignedDuration) -> String {
    format!("{}d {}h", d.as_hours() / 24, d.as_hours() % 24)
}

struct Block<'a> {
    /// 1-based line number of the block's first line.
    line: usize,
    lines: Vec<&'a str>,
}

/// Split on separator lines, dropping blank lines that open a block and
/// blocks that hold nothing but whitespace.
fn blocks<'a>(input: &'a str, separator: &str) -> Vec<Block<'a>> {
    let mut out = Vec::new();
    let mut current = Block {
        line: 1,
        lines: Vec::new(),
    };
    for (i, raw_line) in input.lines().enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.trim_start_matches('\u{FEFF}').trim() == separator {
            out.push(std::mem::replace(
                &mut current,
                Block {
                    line: i + 2,
                    lines: Vec::new(),
                },
            ));
            continue;
        }
        if current.lines.is_empty() && clean(line).is_empty() {
            current.line = i + 2;
            continue;
        }
        current.lines.push(line);
    }
    out.push(current);
    out.retain(|b| !b.lines.is_empty());
    out
}

fn parse_block(block: &Block, config: &ParseConfig, tz: &TimeZone, out: &mut Parsed) {
    let warn = |out: &mut Parsed, message: String| {
        let raw: String = block
            .lines
            .join("\n")
            .chars()
            .take(RAW_EXCERPT_CHARS)
            .collect();
        out.warnings.push(Warning {
            line: block.line,
            message,
            raw,
        });
    };

    let title_line = clean(block.lines[0]).to_string();
    let Some(header) = block.lines.get(1).map(|h| clean(h)) else {
        return warn(out, "block has a title line but no header line".into());
    };
    let Some(after_prefix) = strip_prefix_ci(header, &config.header_prefix) else {
        return warn(
            out,
            format!("header does not start with {:?}", config.header_prefix),
        );
    };
    let kind_word = after_prefix.split_whitespace().next().unwrap_or("");
    let kind = if kind_word.eq_ignore_ascii_case(&config.highlight) {
        EntryKind::Highlight
    } else if kind_word.eq_ignore_ascii_case(&config.note) {
        EntryKind::Note
    } else if kind_word.eq_ignore_ascii_case(&config.bookmark) {
        out.bookmarks += 1;
        return;
    } else {
        return warn(out, format!("unknown clipping type {kind_word:?}"));
    };

    let mut location = None;
    let mut page = None;
    let mut raw_added_on = None;
    for segment in after_prefix.split('|').map(str::trim) {
        if let Some(date) = strip_prefix_ci(segment, &config.added_on) {
            raw_added_on = Some(date.trim().to_string());
            continue;
        }
        if let Some(v) = value_after_keyword(segment, &config.location) {
            match parse_range(v) {
                Some(r) => location = Some(r),
                None => warn(out, format!("unreadable location {v:?}")),
            }
        }
        if let Some(v) = value_after_keyword(segment, &config.page) {
            match parse_range(v) {
                Some(r) => page = Some(r),
                None => warn(out, format!("unreadable page {v:?}")),
            }
        }
    }
    let Some(raw_added_on) = raw_added_on else {
        return warn(out, format!("header has no {:?} date", config.added_on));
    };

    let text = block.lines[2..].join("\n").trim().to_string();
    if config.stub_markers.iter().any(|m| m.trim() == text) {
        out.stubs += 1;
        return;
    }
    if text.is_empty() {
        return warn(out, format!("{} has no text", kind.as_str()));
    }

    let created = parse_date(&raw_added_on, config, tz);
    if created.is_none() {
        warn(
            out,
            format!("date {raw_added_on:?} matches no configured format"),
        );
    }
    let (title, author) = split_title(&title_line);
    out.clippings.push(RawClipping {
        index: out.clippings.len(),
        line: block.line,
        title_line,
        title,
        author,
        kind,
        location,
        page,
        raw_added_on,
        created,
        text,
    });
}

/// Trim whitespace and any BOM, which Kindle leaves mid-file as well as at
/// the start.
fn clean(line: &str) -> &str {
    line.trim_matches(|c: char| c == '\u{FEFF}' || c.is_whitespace())
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// The token following `keyword` as a whole word, e.g. `"1234-1236"` from
/// `"Highlight at location 1234-1236"`.
fn value_after_keyword<'a>(segment: &'a str, keyword: &str) -> Option<&'a str> {
    let mut words = segment.split_whitespace();
    words.find(|w| w.eq_ignore_ascii_case(keyword))?;
    words.next()
}

fn parse_range(v: &str) -> Option<(u32, u32)> {
    match v.split_once('-') {
        Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
        None => v.parse().ok().map(|n| (n, n)),
    }
}

fn parse_date(raw: &str, config: &ParseConfig, tz: &TimeZone) -> Option<Timestamp> {
    let translated = translate_words(raw, &config.date_words);
    config.date_formats.iter().find_map(|fmt| {
        let mut dt = DateTime::strptime(fmt, &translated).ok()?;
        if let Some(c) = config.clock_corrections.iter().find(|c| c.covers(dt)) {
            dt = dt.checked_add(c.shift).ok()?;
        }
        tz.to_ambiguous_zoned(dt)
            .compatible()
            .ok()
            .map(|z| z.timestamp())
    })
}

fn translate_words(raw: &str, words: &[(String, String)]) -> String {
    if words.is_empty() {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        let replacement = words
            .iter()
            .find(|(from, _)| from.eq_ignore_ascii_case(word));
        out.push_str(replacement.map_or(word.as_str(), |(_, to)| to.as_str()));
        word.clear();
    };
    for c in raw.chars() {
        if c.is_alphabetic() {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Split `Title (Author)` at the last parenthesised group, which must end the
/// line. Titles may contain parentheses of their own.
fn split_title(line: &str) -> (String, Option<String>) {
    if let Some(body) = line.strip_suffix(')')
        && let Some(open) = body.rfind('(')
    {
        let author = body[open + 1..].trim();
        let title = body[..open].trim();
        if !title.is_empty() {
            let author = (!author.is_empty()).then(|| author.to_string());
            return (title.to_string(), author);
        }
    }
    (line.to_string(), None)
}
