//! `source remove`: take out a source that was added by mistake. Nothing that a
//! note links to or that has highlights is ever taken out.

use std::path::Path;

use serde::Serialize;

use super::CHANGE_VERSION;
use crate::archive::Archive;
use crate::references::{Reference, references};

/// Every field is always present, null or empty when it does not apply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Removed {
    pub version: u32,
    /// `removed`, `linked` (notes link to it, so it stays) or `unknown`.
    pub status: &'static str,
    pub id: Option<String>,
    pub title: Option<String>,
    /// For `linked`: where.
    pub references: Vec<Reference>,
}

pub fn remove(id: &str, dir: &Path, notes: &Path, dry_run: bool) -> Result<Removed, String> {
    let mut archive = Archive::load(dir)?;
    let mut done = Removed {
        version: CHANGE_VERSION,
        status: "unknown",
        id: None,
        title: None,
        references: Vec::new(),
    };
    let Some(i) = archive.source(id) else {
        return Ok(done);
    };
    let file = &archive.books[i].data;
    let (own_id, title) = (file.book.id.clone(), file.book.title.clone());
    if !file.entries.is_empty() {
        return Err(format!(
            "{title} has highlights, deleted ones included; it stays"
        ));
    }
    if file.book.calibre_uuid.is_some() {
        return Err(format!(
            "{title} is connected to calibre, so it isn't in the inbox; it stays"
        ));
    }
    done.references = references(&own_id, notes, dir, None, false)?.references;
    done.id = Some(own_id);
    done.title = Some(title);
    if !done.references.is_empty() {
        done.status = "linked";
        return Ok(done);
    }
    archive.remove_book(i);
    archive.save(dry_run)?;
    done.status = "removed";
    Ok(done)
}
