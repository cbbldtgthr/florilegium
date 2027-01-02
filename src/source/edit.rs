//! `source edit`: correct what the archive says about a source. Its ID stays,
//! so links keep working.

use super::{Change, Match, Stores, apply, object};
use crate::archive::{Archive, Book, BookFile};
use crate::identifiers::keys;
use crate::sources::{Source, is_source_id};

/// Make every change in `input`: one JSON object per line, with the source's
/// `id` and the fields to change. Any other field stays as it is.
pub fn edit(input: &str, stores: Stores, dry_run: bool) -> Result<Vec<Change>, String> {
    let mut archive = Archive::load(stores.archive)?;
    let mut changes = Vec::new();
    for (i, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut change = Change::on(i + 1);
        if let Err(e) = edit_one(line, &mut archive, stores, &mut change) {
            change.status = "error";
            change.error = Some(e);
        }
        changes.push(change);
    }
    archive.save(dry_run)?;
    Ok(changes)
}

fn edit_one(
    line: &str,
    archive: &mut Archive,
    stores: Stores,
    change: &mut Change,
) -> Result<(), String> {
    let mut given = object(line)?;
    let id = given.remove("id").ok_or("no `id`")?;
    let id = id.as_str().filter(|i| is_source_id(i));
    let id = id.ok_or("`id` is not a source's ID; `flor sources` lists them")?;
    let sources = stores.sources(archive)?;
    let before = sources.lookup(id);
    let (Some(own_id), Some(title)) = (before.id.clone(), before.title.clone()) else {
        change.status = "unknown";
        return Ok(());
    };
    let at = archive.source(&own_id);
    let old = match at {
        Some(i) => archive.books[i].data.book.clone(),
        // Only calibre has it so far.
        None => Book {
            id: own_id.clone(),
            title,
            authors: before.authors.clone(),
            calibre_uuid: before.calibre_uuid.clone(),
            ..Book::default()
        },
    };
    let mut new = old.clone();
    apply(&mut new, &given)?;

    let identifiers = |b: &Book| {
        let details = b.details.clone().unwrap_or_default();
        keys(&details.identifiers)
    };
    let gained: Vec<String> = identifiers(&new)
        .difference(&identifiers(&old))
        .cloned()
        .collect();
    let others: Vec<Source> = sources
        .all()
        .into_iter()
        .filter(|s| s.id.as_ref() != Some(&own_id))
        .collect();
    change.matches = others
        .iter()
        .filter_map(|s| {
            let theirs = keys(&s.identifiers);
            let key = gained.iter().find(|k| theirs.contains(*k))?;
            Some(Match::of(s, key.split(':').next().unwrap_or("")))
        })
        .collect();
    let short = before.short_title.as_deref();
    if !change.matches.is_empty() {
        change.is("conflict", &own_id, &new.title, short);
        return Ok(());
    }
    if new == old {
        change.is(
            "unchanged",
            &own_id,
            before.title.as_deref().unwrap_or(""),
            short,
        );
        return Ok(());
    }
    let blank = BookFile::new(new.clone()).is_blank();
    if given.contains_key("authors") {
        let created = new.details.as_ref().and_then(|d| d.created.as_ref());
        archive.authors.add_missing(&new.authors, &own_id, created);
    }
    match at {
        Some(i) => {
            archive.books[i].data.book = new;
            if archive.books[i].data.is_blank() {
                archive.remove_book(i);
            }
        }
        None if blank => {}
        None => {
            archive.add_book(new, &format!("calibre:{own_id}"));
        }
    }
    let after = stores.sources(archive)?.lookup(&own_id);
    change.is(
        "changed",
        &own_id,
        after.title.as_deref().unwrap_or(""),
        short,
    );
    Ok(())
}
