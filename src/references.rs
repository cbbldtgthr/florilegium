//! `references`: which notes refer to a source or a highlight.
//!
//! Two things refer: a link to a source (`flor:source/ID`), and a line in a
//! `flor` code block, which cites a highlight and so its source too. The notes
//! are read as they are now; there is no index.
//!
//! [`References`] is a public shape other tools integrate against, versioned
//! the way [`crate::resolve::Clipping`] is.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::archive::Archive;
use crate::check::is_id_shaped;
use crate::sources::{LINK_PREFIX, Sources, is_source_id};

/// Bumped when a [`References`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const REFERENCES_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Source,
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
    /// The source's title, also for a highlight; null when unknown.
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
    /// Whether the note links to the source or cites a highlight.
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

/// What to look for: one source, or the IDs of highlights.
struct Wanted {
    source: Option<String>,
    highlights: HashSet<String>,
}

/// Every place in the Markdown files under `notes` that refers to `id`, a
/// source's or a highlight's. Without a `library`, a source without highlights
/// is `unknown`.
pub fn references(
    id: &str,
    notes: &Path,
    archive: &Path,
    library: Option<&Path>,
) -> Result<References, String> {
    let (kind, wanted, title) = if is_source_id(id) {
        let id = id.to_lowercase();
        let mut highlights = HashSet::new();
        let mut title = None;
        for b in Archive::load(archive)?.books {
            let uuid = b.data.book.calibre_uuid.as_deref();
            if uuid.is_some_and(|u| u.eq_ignore_ascii_case(&id)) {
                title = Some(b.data.book.title);
                // A deleted highlight was still cited from this source.
                for e in b.data.entries {
                    highlights.extend(e.aliases);
                    highlights.insert(e.id);
                }
            }
        }
        if let Some(library) = library {
            title = Sources::load(library, archive)?.lookup(&id).title;
        }
        let source = Some(id);
        (Kind::Source, Wanted { source, highlights }, title)
    } else if is_id_shaped(id) {
        let mut highlights = HashSet::from([id.to_string()]);
        let mut title = None;
        for b in Archive::load(archive)?.books {
            for e in b.data.entries {
                if e.id == id || e.aliases.iter().any(|a| a == id) {
                    title = Some(b.data.book.title.clone());
                    highlights.extend(e.aliases);
                    highlights.insert(e.id);
                }
            }
        }
        let source = None;
        (Kind::Highlight, Wanted { source, highlights }, title)
    } else {
        return Err(format!(
            "{id:?} is neither a source's ID (a calibre UUID) nor a highlight's"
        ));
    };

    let mut found = Vec::new();
    for file in markdown_files(notes)? {
        let bytes = fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let name = relative(&file, notes);
        search(&String::from_utf8_lossy(&bytes), &name, &wanted, &mut found);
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

fn search(note: &str, file: &str, wanted: &Wanted, found: &mut Vec<Reference>) {
    if !note.contains("flor") {
        return;
    }
    let lines: Vec<&str> = note.lines().collect();
    let parts = parts(&lines);
    let prose = |i: &usize| parts[*i] == Part::Prose && !lines[*i].trim().is_empty();
    let line_at = |i: usize| lines[i].trim().to_string();
    for (i, part) in parts.iter().enumerate() {
        let hit = match part {
            Part::Citation => unquote(lines[i])
                .1
                .split_whitespace()
                .next()
                .filter(|id| wanted.highlights.contains(*id))
                .map(|id| (Kind::Highlight, id.to_string())),
            Part::Prose | Part::Frontmatter => wanted
                .source
                .as_ref()
                .filter(|id| links_to(lines[i], id))
                .map(|id| (Kind::Source, id.clone())),
            Part::Code => None,
        };
        if let Some((kind, id)) = hit {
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

/// Whether a line links to the source, other than in inline code.
fn links_to(line: &str, id: &str) -> bool {
    let line = without_code(line).to_ascii_lowercase();
    line.match_indices(LINK_PREFIX).any(|(at, _)| {
        line[at + LINK_PREFIX.len()..]
            .strip_prefix(id)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '-'))
    })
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
