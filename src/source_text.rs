//! The words of a source, to check that a quote is really in it.
//!
//! An EPUB is read itself. Every other format is read through the text calibre
//! has indexed for its full-text search, which covers any format it can
//! convert; for a PDF, calibre's own `pdftotext` then gives the page.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::archive::Context;
use crate::calibre::WRITABLE_FORMAT;
use crate::calibre::db::{CalibreBook, Library};
use crate::derive::locate::{BookText, Hit, Located};

/// Where a quote was found when it was checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundIn {
    /// The format whose text has it, e.g. `PDF`.
    pub format: String,
    /// Characters before it in the text calibre indexed; null for an EPUB read
    /// itself, where the entry's EPUB anchor has the place.
    pub offset: Option<usize>,
    /// The PDF's page, counted from 1.
    pub page: Option<u32>,
    /// How many times the text has it, if which one is meant isn't settled.
    pub occurrences: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    Found {
        place: FoundIn,
        /// The passage in the source's own words.
        words: String,
    },
    NotFound {
        searched: Vec<String>,
        /// The most similar passage, if one is close.
        closest: Option<String>,
    },
    /// None of its formats has text that can be read: a scan, or not indexed.
    NoText,
}

/// How alike a passage must be to be worth showing as the closest one.
const CLOSE: f64 = 0.6;

/// How to read a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Reading {
    /// The EPUB itself.
    Epub,
    Indexed,
    /// The same without a PDF's page numbers, for a quote that crosses a page.
    /// Only after the text as it is, as a list can look like page numbers.
    Unnumbered,
}

/// A library's texts, each read once.
pub struct SourceTexts<'a> {
    library: &'a Library,
    epubs: BTreeMap<i64, Option<BookText>>,
    indexed: BTreeMap<(i64, String, Reading), Option<BookText>>,
    pdfs: BTreeMap<(i64, Reading), Option<BookText>>,
}

impl SourceTexts<'_> {
    pub fn new(library: &Library) -> SourceTexts<'_> {
        SourceTexts {
            library,
            epubs: BTreeMap::new(),
            indexed: BTreeMap::new(),
            pdfs: BTreeMap::new(),
        }
    }

    /// Look for `text`, word for word, in every format of `book`, the EPUB
    /// first. Only spacing and the style of quote marks and dashes may differ.
    pub fn check(
        &mut self,
        book: &CalibreBook,
        text: &str,
        context: Option<&Context>,
    ) -> Result<Check, String> {
        let mut searched = Vec::new();
        let mut closest: Option<(f64, String)> = None;
        // An EPUB comes round again as indexed text, where a passage that runs
        // from one chapter into the next is whole.
        let epub = book.formats.keys().filter(|f| *f == WRITABLE_FORMAT);
        let pdf = book.formats.keys().filter(|f| *f == "PDF");
        let formats = epub
            .map(|f| (f, Reading::Epub))
            .chain(epub_first(book).map(|f| (f, Reading::Indexed)))
            .chain(pdf.map(|f| (f, Reading::Unnumbered)));
        for (format, reading) in formats {
            let itself = reading == Reading::Epub;
            let body = if itself {
                let file = self.library.root.join(&book.formats[format]);
                self.epubs
                    .entry(book.id)
                    .or_insert_with(|| BookText::open(&file).ok())
            } else {
                let key = (book.id, format.clone(), reading);
                if !self.indexed.contains_key(&key) {
                    let mut text = self.library.indexed_text(book.id, format)?;
                    if reading == Reading::Unnumbered {
                        text = text.map(|t| without_page_numbers(&t));
                    }
                    self.indexed
                        .insert(key.clone(), text.map(|t| BookText::plain(&t)));
                }
                self.indexed.get_mut(&key).expect("just read")
            };
            let Some(body) = body.as_ref().filter(|b| b.total_len() > 0) else {
                continue;
            };
            if !searched.contains(format) {
                searched.push(format.clone());
            }
            match place(body, text, context) {
                Ok((hit, occurrences)) => {
                    let words = body.words(hit);
                    let offset = (!itself).then(|| body.raw_offset(hit));
                    let page = if format == "PDF" {
                        self.pdf_page(book, reading, text, context)
                    } else {
                        None
                    };
                    return Ok(Check::Found {
                        place: FoundIn {
                            format: format.clone(),
                            offset,
                            page,
                            occurrences,
                        },
                        words,
                    });
                }
                Err(Some((hit, similarity))) => {
                    if closest.as_ref().is_none_or(|(s, _)| similarity > *s) {
                        closest = Some((similarity, body.words(hit)));
                    }
                }
                Err(None) => {}
            }
        }
        if searched.is_empty() {
            return Ok(Check::NoText);
        }
        Ok(Check::NotFound {
            searched,
            closest: closest.map(|(_, words)| words),
        })
    }

    /// The page a passage starts on; none without `pdftotext`, or if the
    /// passage is in the PDF more than once.
    fn pdf_page(
        &mut self,
        book: &CalibreBook,
        reading: Reading,
        text: &str,
        context: Option<&Context>,
    ) -> Option<u32> {
        let file = self.library.root.join(book.formats.get("PDF")?);
        let body = self
            .pdfs
            .entry((book.id, reading))
            .or_insert_with(|| {
                let text = pdf_text(&file)?;
                Some(BookText::plain(&match reading {
                    Reading::Unnumbered => without_page_numbers(&text),
                    _ => text,
                }))
            })
            .as_ref()?;
        let (hit, occurrences) = place(body, text, context).ok()?;
        // Pages end in a form feed.
        let breaks = body.before(hit).matches('\u{0C}').count();
        occurrences
            .is_none()
            .then(|| u32::try_from(breaks + 1).ok())?
    }
}

fn epub_first(book: &CalibreBook) -> impl Iterator<Item = &String> {
    let (epub, others): (Vec<_>, Vec<_>) = book.formats.keys().partition(|f| *f == WRITABLE_FORMAT);
    epub.into_iter().chain(others)
}

/// The most similar passage, if any, and how alike it is.
type Closest = Option<(Hit, f64)>;

/// Where the passage is, and how often if that isn't settled; or else the most
/// similar passage.
fn place(
    body: &BookText,
    text: &str,
    context: Option<&Context>,
) -> Result<(Hit, Option<usize>), Closest> {
    let mut located = body.locate(text, CLOSE);
    if let Some(context) = context {
        located = body.in_context(located, context);
    }
    match located {
        Located::One(hit) => Ok((hit, None)),
        Located::Many(hits) => Ok((hits[0], Some(hits.len()))),
        Located::Approximate(hit, similarity) => Err(Some((hit, similarity))),
        Located::NotFound { .. } => Err(None),
    }
}

/// A PDF's text with spaces for its page numbers, which land in the middle of a
/// sentence that crosses a page. One is alone on its line, and counts on from the
/// one before or to the one after; any other number stays.
fn without_page_numbers(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let number = |line: &str| {
        let t = line.trim();
        let digits = !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| t.parse::<u32>().ok())?
    };
    let numbers: Vec<(usize, u32)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| Some((i, number(line)?)))
        .collect();
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    for pair in numbers.windows(2) {
        let [(a, first), (b, second)] = [pair[0], pair[1]];
        if first.checked_add(1) == Some(second) {
            for i in [a, b] {
                // As long as before, so that places in the text stay right.
                out[i] = lines[i].replace(|c: char| c.is_ascii_digit(), " ");
            }
        }
    }
    out.concat()
}

/// A PDF's text, with a form feed after each page.
fn pdf_text(file: &Path) -> Option<String> {
    let bundled =
        Path::new("/Applications/calibre.app/Contents/utils.app/Contents/MacOS/pdftotext");
    let program = if bundled.is_file() {
        bundled.to_path_buf()
    } else {
        PathBuf::from("pdftotext")
    };
    let out = Command::new(program)
        .args(["-enc", "UTF-8"])
        .arg(file)
        .arg("-")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
