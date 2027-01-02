//! `source`: the archive's own record of sources. Adds them before calibre has
//! them, corrects them, connects them to calibre later and takes them out.
//!
//! calibre is only ever read here.

pub mod add;
pub mod connect;
pub mod edit;
pub mod matching;
pub mod remove;

use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::archive::{Archive, Book};
use crate::identifiers::{self, ISBN, URL, YOUTUBE};
use crate::sources::{Source, Sources, link};

/// Bumped when a field of what these commands print changes meaning or is
/// removed; adding a field does not bump it.
pub const CHANGE_VERSION: u32 = 1;

/// Where sources are kept and looked up.
#[derive(Debug, Clone, Copy)]
pub struct Stores<'a> {
    pub archive: &'a Path,
    /// Without it, sources only calibre has are unknown.
    pub library: Option<&'a Path>,
    /// The calibre column that says what each item is.
    pub kind_column: Option<&'a str>,
    /// How alike names have to be, 0 to 1, to be worth reporting.
    pub threshold: f64,
}

impl Stores<'_> {
    pub(crate) fn sources(&self, archive: &Archive) -> Result<Sources, String> {
        Sources::of(archive, self.library, self.kind_column)
    }
}

/// What became of one line of input. Every field is always present.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub version: u32,
    /// The line of the input, counted from 1.
    pub line: usize,
    /// When adding: `added`; `exists`, if a source has one of its identifiers;
    /// `possible`, if only the names are alike; or `ambiguous`, if its
    /// identifiers belong to several sources. When editing: `changed`,
    /// `unchanged`, `unknown`, or `conflict`, if another source has an
    /// identifier given. Or `error`, if the line can't be used. Nothing is
    /// written for any but `added` and `changed`.
    pub status: &'static str,
    pub id: Option<String>,
    pub title: Option<String>,
    /// A Markdown link that cites it, ready to paste.
    pub link: Option<String>,
    /// For `exists`, `possible`, `ambiguous` and `conflict`: the sources found.
    pub matches: Vec<Match>,
    pub error: Option<String>,
}

impl Change {
    fn on(line: usize) -> Change {
        Change {
            version: CHANGE_VERSION,
            line,
            status: "error",
            id: None,
            title: None,
            link: None,
            matches: Vec::new(),
            error: None,
        }
    }

    fn is(&mut self, status: &'static str, id: &str, title: &str, short: Option<&str>) {
        self.status = status;
        self.id = Some(id.to_string());
        self.title = Some(title.to_string());
        self.link = Some(link(short.unwrap_or(title), id));
    }
}

/// A source that is, or could be, the one asked about.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Match {
    pub id: String,
    pub kind: Option<String>,
    pub title: String,
    pub authors: Vec<String>,
    pub in_calibre: bool,
    /// What they share: `isbn`, `youtube`, `url` or `name`.
    pub by: String,
}

impl Match {
    fn of(s: &Source, by: &str) -> Match {
        Match {
            id: s.id.clone().unwrap_or_default(),
            kind: s.kind.clone(),
            title: s.title.clone().unwrap_or_default(),
            authors: s.authors.clone(),
            in_calibre: s.in_calibre,
            by: by.to_string(),
        }
    }
}

/// The JSON object on a line.
pub(crate) fn object(line: &str) -> Result<Map<String, Value>, String> {
    match serde_json::from_str(line) {
        Ok(Value::Object(o)) => Ok(o),
        Ok(_) => Err("not a JSON object".into()),
        Err(e) => Err(format!("not JSON: {e}")),
    }
}

/// Put the fields given into a source's record. Null takes one away.
fn apply(book: &mut Book, given: &Map<String, Value>) -> Result<(), String> {
    let details = book.details.get_or_insert_default();
    for (field, value) in given {
        let text = || words(field, value);
        match field.as_str() {
            "title" => {
                book.title = text()?.ok_or("`title` is empty")?;
                details.own.push(field.clone());
            }
            "authors" => {
                book.authors = names(field, value)?;
                details.own.push(field.clone());
            }
            "kind" => details.kind = text()?.map(|k| k.to_lowercase()),
            "subtitle" => details.subtitle = text()?,
            "published" => details.published = date(field, value)?,
            "first_published" => details.first_published = date(field, value)?,
            "created" => details.created = day(field, value)?,
            ISBN | YOUTUBE | URL => {
                let clean = match text()? {
                    None => None,
                    Some(t) => Some(
                        match field.as_str() {
                            ISBN => identifiers::isbn(&t),
                            YOUTUBE => identifiers::youtube(&t),
                            _ => identifiers::is_web_address(&t).then(|| t.clone()),
                        }
                        .ok_or_else(|| match field.as_str() {
                            ISBN => format!("{t:?} is not an ISBN; is a digit wrong?"),
                            YOUTUBE => format!("{t:?} is not a YouTube video"),
                            _ => format!("{t:?} is not a web address"),
                        })?,
                    ),
                };
                match clean {
                    Some(v) => details.identifiers.insert(field.clone(), v),
                    None => details.identifiers.remove(field),
                };
            }
            _ => return Err(format!("unknown field `{field}`")),
        }
    }
    details.own.sort();
    details.own.dedup();
    if *details == Default::default() {
        book.details = None;
    }
    Ok(())
}

/// Text with its spacing tidied; `None` for null or nothing.
pub(crate) fn words(field: &str, value: &Value) -> Result<Option<String>, String> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) => {
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            Ok((!s.is_empty()).then_some(s))
        }
        _ => Err(format!("`{field}` has to be text")),
    }
}

pub(crate) fn names(field: &str, value: &Value) -> Result<Vec<String>, String> {
    let wrong = || format!("`{field}` has to be a list of names");
    if value.is_null() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for name in value.as_array().ok_or_else(wrong)? {
        let name = name.as_str().ok_or_else(wrong)?;
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

pub(crate) fn day(field: &str, value: &Value) -> Result<Option<String>, String> {
    match date(field, value) {
        Ok(Some(d)) if d.len() != 10 => Err(()),
        other => other.map_err(|_| ()),
    }
    .map_err(|()| format!("`{field}` has to be a day, like 2019-05-01"))
}

/// A year, as a number or text, a month or a day.
fn date(field: &str, value: &Value) -> Result<Option<String>, String> {
    let text = match value {
        Value::Null => return Ok(None),
        Value::Number(n) => n.to_string(),
        Value::String(s) if s.trim().is_empty() => return Ok(None),
        Value::String(s) => s.trim().to_string(),
        _ => String::new(),
    };
    let digits = text.chars().all(|c| c.is_ascii_digit() || c == '-');
    let whole = match text.len() {
        4 => format!("{text}-01-01"),
        7 => format!("{text}-01"),
        _ => text.clone(),
    };
    if digits && whole.len() == 10 && whole.parse::<jiff::civil::Date>().is_ok() {
        Ok(Some(text))
    } else {
        Err(format!(
            "`{field}` has to be a year, month or day, like 2019, 2019-05 or 2019-05-01"
        ))
    }
}
