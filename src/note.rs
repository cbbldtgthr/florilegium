//! `note`: read or change the note on an entry, in the archive itself.
//!
//! The archive is the authority: a note written here is marked as its own
//! (`own_note`), and imports leave it alone from then on.
//!
//! [`NoteReport`] is a public shape other tools integrate against, versioned
//! the way [`crate::resolve::Clipping`] is.

use std::path::Path;

use serde::Serialize;

use crate::archive::{Archive, Entry, EntryType};

/// Bumped when a [`NoteReport`] field changes meaning or is removed; adding a
/// field does not bump it.
pub const NOTE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Refused (`conflict`) if there is a different note already.
    Add(String),
    Replace(String),
    /// Put below the note there is, after an empty line.
    Join(String),
    Remove,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoteReport {
    pub version: u32,
    /// The ID that was asked for.
    pub queried: String,
    /// `added`, `replaced`, `joined`, `removed`, `unchanged` or `conflict`;
    /// `found` when only reading; `unknown`, `deleted` or `ambiguous` as
    /// `resolve` has them.
    pub status: &'static str,
    /// The entry's current ID.
    pub id: Option<String>,
    /// The note the archive holds now.
    pub note: Option<String>,
    /// The note it held before.
    pub previous: Option<String>,
}

/// Change the note of the entry with this ID or alias, or only read it.
pub fn note(
    dir: &Path,
    queried: &str,
    change: Option<&Change>,
    dry_run: bool,
) -> Result<NoteReport, String> {
    let mut archive = Archive::load(dir)?;
    let mut report = NoteReport {
        version: NOTE_VERSION,
        queried: queried.to_string(),
        status: "unknown",
        id: None,
        note: None,
        previous: None,
    };
    let mut holders: Vec<&mut Entry> = archive
        .books
        .iter_mut()
        .flat_map(|b| &mut b.data.entries)
        .filter(|e| e.id == queried || e.aliases.iter().any(|a| a == queried))
        .collect();
    let entry = match holders.as_mut_slice() {
        [] => return Ok(report),
        [one] => &mut **one,
        _ => {
            report.status = "ambiguous";
            return Ok(report);
        }
    };
    report.id = Some(entry.id.clone());
    if entry.deleted {
        report.status = "deleted";
        return Ok(report);
    }
    report.previous = entry.note.clone();
    report.status = match change {
        None => "found",
        Some(c) => apply(entry, c)?,
    };
    report.note = entry.note.clone();
    archive.save(dry_run)?;
    Ok(report)
}

/// Change an entry's note and say what happened.
pub fn apply(e: &mut Entry, change: &Change) -> Result<&'static str, String> {
    let before = e.note.clone().filter(|n| !n.trim().is_empty());
    let given = match change {
        Change::Add(t) | Change::Replace(t) | Change::Join(t) => {
            let t = t.trim();
            if t.is_empty() {
                return Err("the note is empty; use --remove to take a note away".into());
            }
            Some(t.to_string())
        }
        Change::Remove if e.kind == EntryType::Note => {
            return Err(format!(
                "{} is only a note, so nothing would be left of it",
                e.id
            ));
        }
        Change::Remove => None,
    };
    let (after, status) = match (change, &before, given) {
        (Change::Remove, Some(_), _) => (None, "removed"),
        (Change::Remove, None, _) => (None, "unchanged"),
        (_, None, given) => (given, "added"),
        (_, Some(old), Some(given)) if *old == given => (before.clone(), "unchanged"),
        (Change::Add(_), Some(_), _) => return Ok("conflict"),
        // Joining the same text twice leaves it there once.
        (Change::Join(_), Some(old), Some(given)) if old.ends_with(&format!("\n\n{given}")) => {
            (before.clone(), "unchanged")
        }
        (Change::Join(_), Some(old), Some(given)) => (Some(format!("{old}\n\n{given}")), "joined"),
        (_, Some(_), given) => (given, "replaced"),
    };
    // Its own from now on, also when a source happened to say the same.
    if e.own_note.is_none() {
        let known = e.sources.iter().filter(|s| *s != "hand");
        e.own_note = Some(known.map(|s| (s.clone(), e.note.clone())).collect());
    }
    e.note = after;
    Ok(status)
}
