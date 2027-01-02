//! `source connect`: say which calibre book a source in the inbox is, once
//! calibre has it. The source keeps its ID; calibre's leads to it as well.

use serde::Serialize;

use super::matching::Profile;
use super::{CHANGE_VERSION, Match, Stores};
use crate::archive::Archive;
use crate::merge_books::merge;
use crate::sources::Source;

/// A source in the inbox, and what it could be in calibre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    pub version: u32,
    pub id: String,
    pub kind: Option<String>,
    pub title: String,
    pub authors: Vec<String>,
    /// By identifier first, then by name, best first. Can be empty.
    pub matches: Vec<Match>,
}

/// Every field is always present, null when it does not apply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Connected {
    pub version: u32,
    /// `connected`, `disconnected` or `unchanged`.
    pub status: &'static str,
    pub id: String,
    pub title: String,
    pub calibre_uuid: Option<String>,
    /// The file of the same calibre book that joined this source.
    pub joined: Option<String>,
}

/// What each source in the inbox could be in calibre. Changes nothing.
pub fn suggest(stores: Stores) -> Result<Vec<Suggestion>, String> {
    let all = with_calibre(stores, &Archive::load(stores.archive)?)?;
    let profiles: Vec<Profile> = all.iter().map(Profile::of).collect();
    let mut out = Vec::new();
    for (i, s) in all.iter().enumerate().filter(|(_, s)| !s.in_calibre) {
        let in_calibre = profiles
            .iter()
            .enumerate()
            .filter(|(j, _)| all[*j].in_calibre);
        let found = profiles[i].find(in_calibre, stores.threshold);
        let same = found.same.iter().map(|(j, by)| Match::of(&all[*j], by));
        let alike = found.alike.iter().map(|j| Match::of(&all[*j], "name"));
        out.push(Suggestion {
            version: CHANGE_VERSION,
            id: s.id.clone().unwrap_or_default(),
            kind: s.kind.clone(),
            title: s.title.clone().unwrap_or_default(),
            authors: s.authors.clone(),
            matches: same.chain(alike).collect(),
        });
    }
    Ok(out)
}

/// Connect source `id` to the calibre book `to`. If the archive has a file for
/// that book already, it joins this source, highlights and all.
pub fn connect(id: &str, to: &str, stores: Stores, dry_run: bool) -> Result<Connected, String> {
    let mut archive = Archive::load(stores.archive)?;
    with_calibre(stores, &archive)?;
    let sources = stores.sources(&archive)?;
    let (from, target) = (sources.lookup(id), sources.lookup(to));
    let (Some(own_id), Some(title)) = (from.id.clone(), from.title.clone()) else {
        return Err(format!("{id}: no source has this ID"));
    };
    let Some(uuid) = target.calibre_uuid.clone().filter(|_| target.in_calibre) else {
        return Err(format!("{to}: calibre has no such book"));
    };
    let mut done = Connected {
        version: CHANGE_VERSION,
        status: "connected",
        id: own_id.clone(),
        title,
        calibre_uuid: Some(uuid.clone()),
        joined: None,
    };
    if from.calibre_uuid.as_ref() == Some(&uuid) {
        done.status = "unchanged";
        return Ok(done);
    }
    if from.in_calibre {
        return Err(format!(
            "{} is connected to another calibre book already; disconnect it first",
            done.title
        ));
    }
    let keep = archive.source(&own_id).expect("only the archive has it");
    let book = &mut archive.books[keep].data.book;
    // A book that left calibre and came back has a new UUID there.
    if let Some(old) = book.calibre_uuid.take() {
        book.aliases.push(old.to_lowercase());
    }
    match archive.source(&uuid) {
        Some(other) => {
            done.joined = Some(archive.books[other].file_name.clone());
            merge(&mut archive, keep, other)?;
        }
        None => archive.books[keep].data.book.calibre_uuid = Some(uuid),
    }
    archive.save(dry_run)?;
    Ok(done)
}

/// Undo a wrong connection, for a source that has no highlights yet.
pub fn disconnect(id: &str, stores: Stores, dry_run: bool) -> Result<Connected, String> {
    let mut archive = Archive::load(stores.archive)?;
    let Some(i) = archive.source(id) else {
        return Err(format!("{id}: the archive has no source with this ID"));
    };
    let file = &mut archive.books[i].data;
    let mut done = Connected {
        version: CHANGE_VERSION,
        status: "unchanged",
        id: file.book.id.clone(),
        title: file.book.title.clone(),
        calibre_uuid: None,
        joined: None,
    };
    let Some(uuid) = &file.book.calibre_uuid else {
        return Ok(done);
    };
    if uuid.eq_ignore_ascii_case(&file.book.id) {
        return Err(format!(
            "{} came from calibre, and has the same ID there",
            done.title
        ));
    }
    if !file.entries.is_empty() {
        return Err(format!(
            "{} has highlights, and they may come from that calibre book",
            done.title
        ));
    }
    file.book.calibre_uuid = None;
    done.status = "disconnected";
    archive.save(dry_run)?;
    Ok(done)
}

fn with_calibre(stores: Stores, archive: &Archive) -> Result<Vec<Source>, String> {
    if stores.library.is_none() {
        return Err(
            "no calibre library: pass --library or set [calibre] library in config.toml".into(),
        );
    }
    Ok(stores.sources(archive)?.all())
}
