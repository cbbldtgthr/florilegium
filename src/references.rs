//! `references`: which notes refer to a source, an author or a highlight.
//!
//! Two things refer: a link (`flor:source/ID`, `flor:author/ID`), and a line in a
//! `flor` code block, which cites a highlight and so its source too. The notes
//! are read as they are now; there is no index.
//!
//! A note with `source: flor:source/ID` in its front matter is about that source,
//! not just a note that mentions it. See [`SourceNote`].
//!
//! [`References`] is a public shape other tools integrate against, versioned
//! the way [`crate::resolve::Clipping`] is.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::archive::Archive;
use crate::author;
use crate::check::is_id_shaped;
use crate::sources::{LINK_PREFIX, Sources, is_source_id};

/// Bumped when a [`References`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const REFERENCES_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Source,
    Author,
    Highlight,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct References {
    pub version: u32,
    /// The ID that was asked for, and what it names.
    pub queried: String,
    pub kind: Kind,
    /// `found`, or `unknown` if neither the archive nor calibre has the ID.
    /// Notes may still refer to an unknown ID, so they are searched either way.
    pub status: &'static str,
    /// The source's title, also for a highlight, or the author's name; null when
    /// unknown.
    pub title: Option<String>,
    pub count: usize,
    /// By file, then line.
    pub references: Vec<Reference>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reference {
    /// Relative to the notes folder, with `/` between folders.
    pub file: String,
    /// Counted from 1.
    pub line: usize,
    /// Whether the note links to the source or author, or cites a highlight.
    pub kind: Kind,
    /// The ID as the note has it, which can be an old alias.
    pub id: String,
    /// The line itself.
    pub text: String,
    /// The nearest lines of prose above and below, outside code; null at
    /// either end of the note.
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A note about a source or an author: one with a link to it in its front matter,
/// under `source` or `about`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceNote {
    /// Relative to the notes folder, with `/` between folders.
    pub file: String,
    /// Where in the source it was written, as its front matter's `pos` says it.
    pub pos: Option<String>,
    /// The whole note in Markdown, without its front matter.
    pub text: String,
}

/// What to look for, in lower case for a source or an author.
#[derive(Default)]
struct Wanted {
    /// Every ID that leads to the source; none when looking for a highlight.
    source: HashSet<String>,
    authors: HashSet<String>,
    highlights: HashSet<String>,
}

/// Every reference in a folder of notes, by what it refers to.
#[derive(Debug, Default)]
pub struct AllReferences {
    /// By the highlight's current ID, also where a note has an old one.
    pub highlights: HashMap<String, Vec<Reference>>,
    /// By the source's own ID, also where a note has another one of it. A source
    /// that isn't in the archive goes by the ID in the note.
    pub sources: HashMap<String, Vec<Reference>>,
    /// By the author's own ID; one without a record goes by the ID in the note.
    pub authors: HashMap<String, Vec<Reference>>,
    /// The notes about a source or an author, by the same ID and in the order of
    /// the source.
    pub notes: HashMap<String, Vec<SourceNote>>,
}

/// Every place in the Markdown files under `notes` that refers to a highlight
/// in the archive or to any source or author, in one pass.
pub fn all_references(notes: &Path, archive: &Archive) -> Result<AllReferences, String> {
    let mut current: HashMap<&str, &str> = HashMap::new();
    for e in archive.books.iter().flat_map(|b| &b.data.entries) {
        for id in std::iter::once(&e.id).chain(&e.aliases) {
            current.insert(id, &e.id);
        }
    }
    let mut own: HashMap<String, &str> = HashMap::new();
    for b in &archive.books {
        for id in b.data.book.ids() {
            own.insert(id.to_lowercase(), &b.data.book.id);
        }
    }
    for a in &archive.authors.all {
        for id in a.ids() {
            own.insert(id.to_lowercase(), &a.id);
        }
    }
    let own_id = |id: &String| own.get(id).map_or(id.clone(), |own| own.to_string());
    let mut out = AllReferences::default();
    let mut found = Vec::new();
    for (name, note) in read_notes(notes)? {
        let finds = |part: Part, line: &str| match part {
            Part::Citation => cited(line)
                .filter(|id| current.contains_key(id))
                .map(|id| (Kind::Highlight, id.to_string()))
                .into_iter()
                .collect(),
            Part::Prose | Part::Frontmatter => {
                let sources = linked(line, LINK_PREFIX).into_iter();
                let authors = linked(line, author::LINK_PREFIX).into_iter();
                sources
                    .map(|id| (Kind::Source, id))
                    .chain(authors.map(|id| (Kind::Author, id)))
                    .collect()
            }
            Part::Code => Vec::new(),
        };
        search(&note, &name, finds, &mut found);
        if let Some((ids, about)) = subjects(&name, &note) {
            for id in ids.iter().map(own_id).collect::<HashSet<_>>() {
                out.notes.entry(id).or_default().push(about.clone());
            }
        }
    }
    for notes in out.notes.values_mut() {
        notes.sort_by_cached_key(|n| (place(n.pos.as_deref().unwrap_or("")), natural(&n.file)));
    }
    for r in found {
        match r.kind {
            Kind::Highlight => {
                let id = current[r.id.as_str()].to_string();
                out.highlights.entry(id).or_default().push(r);
            }
            Kind::Author => {
                out.authors.entry(own_id(&r.id)).or_default().push(r);
            }
            Kind::Source => {
                out.sources.entry(own_id(&r.id)).or_default().push(r);
            }
        }
    }
    Ok(out)
}

/// Every place in the Markdown files under `notes` that refers to `id`, a
/// source's, an author's or a highlight's. Without a `library`, a source without
/// highlights is `unknown`. `of_sources` adds what refers to an author's sources.
pub fn references(
    id: &str,
    notes: &Path,
    archive: &Path,
    library: Option<&Path>,
    of_sources: bool,
) -> Result<References, String> {
    let mut wanted = Wanted::default();
    let mut title = None;
    let kind;
    if is_source_id(id) {
        let id = id.to_lowercase();
        let archive = Archive::load(archive)?;
        let author = archive.authors.find(&id).map(|i| &archive.authors.all[i]);
        let mut sources = HashSet::new();
        if let Some(a) = author {
            kind = Kind::Author;
            title = Some(a.name.clone());
            wanted.authors.extend(a.ids().map(str::to_lowercase));
            if of_sources {
                let all = Sources::of(&archive, library, None)?.all().into_iter();
                let theirs = all.filter(|s| s.author_ids.iter().flatten().any(|i| *i == a.id));
                sources.extend(theirs.filter_map(|s| s.id));
            }
        } else {
            kind = Kind::Source;
            if let Some(library) = library {
                title = Sources::of(&archive, Some(library), None)?
                    .lookup(&id)
                    .title;
            }
            // Unless something turns out to have this ID, it can be an author's.
            wanted.authors.insert(id.clone());
            sources.insert(id);
        }
        for b in &archive.books {
            let book = &b.data.book;
            if !sources.iter().any(|id| book.goes_by(id)) {
                continue;
            }
            wanted.source.extend(book.ids().map(str::to_lowercase));
            title = title.or_else(|| Some(book.title.clone()));
            // A deleted highlight was still cited from this source.
            for e in &b.data.entries {
                wanted.highlights.extend(e.aliases.iter().cloned());
                wanted.highlights.insert(e.id.clone());
            }
        }
        wanted.source.extend(sources);
    } else if is_id_shaped(id) {
        kind = Kind::Highlight;
        wanted.highlights.insert(id.to_string());
        for b in Archive::load(archive)?.books {
            for e in b.data.entries {
                if e.id == id || e.aliases.iter().any(|a| a == id) {
                    title = Some(b.data.book.title.clone());
                    wanted.highlights.extend(e.aliases);
                    wanted.highlights.insert(e.id);
                }
            }
        }
    } else {
        return Err(format!(
            "{id:?} is neither a source's or an author's ID nor a highlight's"
        ));
    }

    let mut found = Vec::new();
    for (name, note) in read_notes(notes)? {
        let finds = |part: Part, line: &str| match part {
            Part::Citation => cited(line)
                .filter(|id| wanted.highlights.contains(*id))
                .map(|id| vec![(Kind::Highlight, id.to_string())])
                .unwrap_or_default(),
            Part::Prose | Part::Frontmatter => {
                let sources = linked(line, LINK_PREFIX).into_iter();
                let authors = linked(line, author::LINK_PREFIX).into_iter();
                let sources = sources.filter(|id| wanted.source.contains(id));
                let authors = authors.filter(|id| wanted.authors.contains(id));
                sources
                    .map(|id| (Kind::Source, id))
                    .chain(authors.map(|id| (Kind::Author, id)))
                    .collect()
            }
            Part::Code => Vec::new(),
        };
        search(&note, &name, finds, &mut found);
    }
    Ok(References {
        version: REFERENCES_VERSION,
        queried: id.to_string(),
        kind,
        status: if title.is_some() { "found" } else { "unknown" },
        title,
        count: found.len(),
        references: found,
    })
}

/// Every note that can have a reference, as its name and its text.
fn read_notes(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for file in markdown_files(dir)? {
        let bytes = fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        if text.contains("flor") {
            out.push((relative(&file, dir), text.into_owned()));
        }
    }
    Ok(out)
}

/// Every Markdown file under `dir`, sorted, without hidden files and folders
/// (an editor's settings and bin). Follows links, but reads no folder twice.
fn markdown_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(dir) = todo.pop() {
        let failed = |e: std::io::Error| format!("cannot read {}: {e}", dir.display());
        if !seen.insert(dir.canonicalize().map_err(failed)?) {
            continue;
        }
        for entry in fs::read_dir(&dir).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let markdown = path.extension().is_some_and(|x| {
                x.eq_ignore_ascii_case("md") || x.eq_ignore_ascii_case("markdown")
            });
            // `is_dir` and `is_file` are false for a link that leads nowhere.
            if path.is_dir() {
                todo.push(path);
            } else if markdown && path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn relative(file: &Path, notes: &Path) -> String {
    file.strip_prefix(notes)
        .unwrap_or(file)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Collect what `finds` sees in each line, given the part of the note it is in.
fn search(
    note: &str,
    file: &str,
    finds: impl Fn(Part, &str) -> Vec<(Kind, String)>,
    found: &mut Vec<Reference>,
) {
    let lines: Vec<&str> = note.lines().collect();
    let parts = parts(&lines);
    let prose = |i: &usize| parts[*i] == Part::Prose && !lines[*i].trim().is_empty();
    let line_at = |i: usize| lines[i].trim().to_string();
    for (i, part) in parts.iter().enumerate() {
        for (kind, id) in finds(*part, lines[i]) {
            found.push(Reference {
                file: file.to_string(),
                line: i + 1,
                kind,
                id,
                text: line_at(i),
                before: (0..i).rev().find(prose).map(line_at),
                after: (i + 1..lines.len()).find(prose).map(line_at),
            });
        }
    }
}

/// The sources and authors a note is about, and the note; `None` if it isn't
/// about any. `authors` says who made something, so that is not it.
fn subjects(file: &str, note: &str) -> Option<(Vec<String>, SourceNote)> {
    let lines: Vec<&str> = note.lines().collect();
    let front = parts(&lines)
        .iter()
        .take_while(|p| **p == Part::Frontmatter)
        .count();
    let (mut ids, mut pos, mut key) = (Vec::new(), None, "");
    // Between the two `---`.
    for line in &lines[front.min(1)..front.saturating_sub(1)] {
        // A list under a key is indented or starts with `-`.
        let mut value = *line;
        if !line.starts_with([' ', '\t', '-'])
            && let Some((k, v)) = line.split_once(':')
        {
            (key, value) = (k.trim_end(), v);
        }
        match key {
            "source" => ids.extend(linked(value, LINK_PREFIX)),
            "about" => ids.extend(linked(value, author::LINK_PREFIX)),
            "pos" if pos.is_none() => {
                let value = value.trim().trim_matches(['"', '\'']);
                pos = Some(value.to_string()).filter(|v| !v.is_empty());
            }
            _ => {}
        }
    }
    let text = lines[front..].join("\n").trim().to_string();
    let file = file.to_string();
    (!ids.is_empty()).then_some((ids, SourceNote { file, pos, text }))
}

/// Sorts free text about a place, such as "Chp 3b, 13min": by chapter, then by what
/// follows. Without a chapter it comes last, as "Conclusion" says nothing of where.
fn place(pos: &str) -> (bool, u32, String, Vec<u32>) {
    // Each number, with the letters right after it.
    let mut numbers: Vec<(u32, String)> = Vec::new();
    let mut rest = pos;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let tail = &rest[start..];
        let end = tail.find(|c: char| !c.is_ascii_digit());
        let (digits, after) = tail.split_at(end.unwrap_or(tail.len()));
        let end = after.find(|c: char| !c.is_alphabetic());
        let (letters, after) = after.split_at(end.unwrap_or(after.len()));
        numbers.push((digits.parse().unwrap_or(u32::MAX), letters.to_lowercase()));
        rest = after;
    }
    let is_time = |letters: &str| matches!(letters, "h" | "m" | "min" | "mins" | "s" | "sec");
    let chapter = numbers
        .first()
        .filter(|(_, letters)| !is_time(letters))
        .cloned();
    let mut times = Vec::new();
    let mut minutes = 0;
    for (n, letters) in &numbers[usize::from(chapter.is_some())..] {
        if letters == "h" {
            minutes = n.saturating_mul(60);
            times.push(minutes);
        } else if minutes > 0 {
            *times.last_mut().unwrap() = minutes.saturating_add(*n);
            minutes = 0;
        } else {
            times.push(*n);
        }
    }
    let (n, letters) = chapter.clone().unwrap_or_default();
    (chapter.is_none(), n, letters, times)
}

/// Sorts a name so that 2 comes before 10.
fn natural(name: &str) -> Vec<(String, u32)> {
    let mut out = vec![(String::new(), 0u32)];
    let mut in_number = false;
    for c in name.to_lowercase().chars() {
        let last = out.last_mut().unwrap();
        if let Some(d) = c.to_digit(10) {
            last.1 = last.1.saturating_mul(10).saturating_add(d);
            in_number = true;
        } else if in_number {
            out.push((c.to_string(), 0));
            in_number = false;
        } else {
            last.0.push(c);
        }
    }
    out
}

/// The ID a line in a `flor` block starts with.
fn cited(line: &str) -> Option<&str> {
    unquote(line).1.split_whitespace().next()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Prose,
    Frontmatter,
    /// A line in a `flor` block.
    Citation,
    /// Any other code block, and every block's fences.
    Code,
}

/// What each line of a note is part of.
fn parts(lines: &[&str]) -> Vec<Part> {
    let mut out = Vec::with_capacity(lines.len());
    if lines.first().is_some_and(|l| l.trim_end() == "---")
        && let Some(end) = lines[1..].iter().position(|l| l.trim_end() == "---")
    {
        out.resize(end + 2, Part::Frontmatter);
    }
    // The open block: its fence, how deeply it is quoted, and its lines' part.
    let mut open: Option<(char, usize, usize, Part)> = None;
    for line in &lines[out.len()..] {
        let (depth, text) = unquote(line);
        // A block in a quote ends with the quote, even without a closing fence.
        if let Some((mark, length, quoted, part)) = open
            && depth >= quoted
        {
            let end = text.trim_end();
            let closes = end.len() >= length && end.chars().all(|c| c == mark);
            if closes {
                open = None;
            }
            out.push(if closes { Part::Code } else { part });
            continue;
        }
        open = fence(text).map(|(mark, length, language)| {
            let part = if language == "flor" {
                Part::Citation
            } else {
                Part::Code
            };
            (mark, length, depth, part)
        });
        out.push(if open.is_some() {
            Part::Code
        } else {
            Part::Prose
        });
    }
    out
}

/// How many `>` a line starts with, and what follows them.
fn unquote(line: &str) -> (usize, &str) {
    let text = line.trim_start_matches([' ', '\t', '>']);
    let depth = line[..line.len() - text.len()].matches('>').count();
    (depth, text)
}

/// The mark, length and language of the fence that opens a code block here,
/// which can be the first thing in a list item.
fn fence(text: &str) -> Option<(char, usize, &str)> {
    let mut text = text;
    while let Some((marker, rest)) = text.split_once(' ') {
        let number = marker.trim_end_matches(['.', ')']);
        let numbered = number.len() + 1 == marker.len()
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit());
        if !(numbered || matches!(marker, "-" | "*" | "+")) {
            break;
        }
        text = rest.trim_start();
    }
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = text.trim_start_matches(mark);
    let length = text.len() - info.len();
    if length < 3 || (mark == '`' && info.contains('`')) {
        return None;
    }
    Some((mark, length, info.split_whitespace().next().unwrap_or("")))
}

/// The IDs a line links to with this prefix, each once, other than in inline code.
fn linked(line: &str, prefix: &str) -> Vec<String> {
    let line = without_code(line).to_ascii_lowercase();
    let mut out: Vec<String> = Vec::new();
    for (at, _) in line.match_indices(prefix) {
        let rest = &line[at + prefix.len()..];
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '-'));
        let id = &rest[..end.unwrap_or(rest.len())];
        if is_source_id(id) && !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    }
    out
}

/// The line without its `code spans`.
fn without_code(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let after = rest[start..].trim_start_matches('`');
        let ticks = rest.len() - start - after.len();
        out.push_str(&rest[..start]);
        rest = after;
        // The span ends at the next run of exactly as many backticks.
        let mut at = 0;
        while let Some(next) = after[at..].find('`') {
            let from = at + next;
            let tail = after[from..].trim_start_matches('`');
            at = after.len() - tail.len();
            if at - from == ticks {
                rest = tail;
                break;
            }
        }
    }
    out.push_str(rest);
    out
}
