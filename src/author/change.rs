//! `author`: add, correct, join and take out authors.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::civil::Date;
use serde::Serialize;
use serde_json::{Map, Value};

use super::{Author, Authors, is_alike, is_name, link, name_key};
use crate::archive::Archive;
use crate::references::{Reference, references};
use crate::source::{Stores, day, names, object, words};
use crate::sources::{Source, Sources, is_source_id};

/// Bumped when a field of what these commands print changes meaning or is
/// removed; adding a field does not bump it.
pub const CHANGE_VERSION: u32 = 1;

/// What became of an author. Every field is always present, null or empty when
/// it does not apply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuthorChange {
    pub version: u32,
    /// The line of the input, counted from 1; null without input.
    pub line: Option<usize>,
    /// `added`, `exists`, `changed`, `unchanged`, `joined`, `removed`, `unknown`,
    /// or `linked` (notes link to them, so they stay). Or `error`. Nothing is
    /// written for `exists`, `unchanged` and the last three.
    pub status: &'static str,
    pub id: Option<String>,
    pub name: Option<String>,
    /// A Markdown link, ready to paste.
    pub link: Option<String>,
    /// For `linked`: where.
    pub references: Vec<Reference>,
    pub error: Option<String>,
}

impl AuthorChange {
    fn is(status: &'static str, a: &Author) -> AuthorChange {
        AuthorChange {
            id: Some(a.id.clone()),
            name: Some(a.name.clone()),
            link: Some(link(&a.name, &a.id)),
            ..AuthorChange::without(status)
        }
    }

    fn without(status: &'static str) -> AuthorChange {
        AuthorChange {
            version: CHANGE_VERSION,
            line: None,
            status,
            id: None,
            name: None,
            link: None,
            references: Vec::new(),
            error: None,
        }
    }
}

/// Give every author named by a source, in the archive or calibre, a record. One
/// whose sources all have a `created` day gets the earliest of them.
pub fn collect(stores: Stores, dry_run: bool) -> Result<Vec<AuthorChange>, String> {
    let mut archive = Archive::load(stores.archive)?;
    let mut missing: BTreeMap<String, (Vec<String>, Vec<Option<String>>)> = BTreeMap::new();
    for s in stores.sources(&archive)?.all() {
        for (name, id) in s.authors.iter().zip(&s.author_ids) {
            if id.is_none() && is_name(name) {
                let (names, days) = missing.entry(name_key(name)).or_default();
                names.push(name.clone());
                days.push(s.created.clone());
            }
        }
    }
    let mut changes = Vec::new();
    for (mut names, days) in missing.into_values() {
        // `Mara Penn` reads better than `Penn, Mara`.
        names.sort_by_key(|n| (n.contains(','), n.clone()));
        names.dedup();
        let days: Option<Vec<String>> = days.into_iter().collect();
        let added = archive.authors.add(Author {
            name: names[0].clone(),
            created: days.and_then(|d| d.into_iter().min()),
            ..Author::default()
        });
        changes.push(AuthorChange::is("added", added));
    }
    archive.save(dry_run)?;
    Ok(changes)
}

/// Add every author in `input`, one JSON object per line. `today` is the day one
/// is created on if its line doesn't say.
pub fn add(
    input: &str,
    stores: Stores,
    today: Date,
    dry_run: bool,
) -> Result<Vec<AuthorChange>, String> {
    each_line(input, stores, dry_run, |mut given, authors, sources| {
        let another = match given.remove("new") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => b,
            Some(_) => return Err("`new` has to be true or false".into()),
        };
        // Null says that the day isn't known.
        given
            .entry("created")
            .or_insert_with(|| today.to_string().into());
        let mut author = Author::default();
        apply(&mut author, &given, sources)?;
        if author.name.is_empty() {
            return Err("no `name`".into());
        }
        let known = authors.all.iter().find(|a| a.is_called(&author.name));
        match known {
            Some(a) if !another => Ok(AuthorChange::is("exists", a)),
            Some(a) if author.sources.is_empty() => Err(format!(
                "{} is the name of {} too, so say in which `sources` it means this one",
                author.name, a.id
            )),
            _ => Ok(AuthorChange::is("added", authors.add(author))),
        }
    })
}

/// Make every change in `input`: one JSON object per line, with the author's `id`
/// and the fields to change. A name that is replaced stays as another name.
pub fn edit(input: &str, stores: Stores, dry_run: bool) -> Result<Vec<AuthorChange>, String> {
    each_line(input, stores, dry_run, |mut given, authors, sources| {
        let id = given.remove("id").ok_or("no `id`")?;
        let id = id.as_str().filter(|i| is_source_id(i));
        let id = id.ok_or("`id` is not an author's ID; `flor authors` lists them")?;
        let Some(i) = authors.find(id) else {
            return Ok(AuthorChange::without("unknown"));
        };
        let old = authors.all[i].clone();
        let mut new = old.clone();
        apply(&mut new, &given, sources)?;
        if new.name != old.name {
            new.other_names.push(old.name.clone());
        }
        new.tidy();
        let taken = authors.all.iter().enumerate().find(|(j, a)| {
            *j != i
                && a.sources.is_empty()
                && new.sources.is_empty()
                && new.names().any(|n| a.is_called(n) && !old.is_called(n))
        });
        if let Some((_, a)) = taken {
            return Err(format!(
                "that is the name of {} too; if they are one author, use `flor author join {} {}`",
                a.id, old.id, a.id
            ));
        }
        let status = if new == old { "unchanged" } else { "changed" };
        let change = AuthorChange::is(status, &new);
        authors.all[i] = new;
        Ok(change)
    })
}

/// Two authors that may be one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pair {
    pub version: u32,
    /// The one with more sources.
    pub id: String,
    pub name: String,
    pub other_id: String,
    pub other_name: String,
}

/// Authors whose names may be one person's. Changes nothing.
pub fn suggest(stores: Stores) -> Result<Vec<Pair>, String> {
    let archive = Archive::load(stores.archive)?;
    let sources = stores.sources(&archive)?.all();
    let made = |a: &Author| {
        let ids = sources.iter().flat_map(|s| s.author_ids.iter().flatten());
        ids.filter(|id| **id == a.id).count()
    };
    let mut all: Vec<(usize, &Author)> = archive.authors.all.iter().map(|a| (made(a), a)).collect();
    all.sort_by(|(m, a), (n, b)| {
        n.cmp(m)
            .then_with(|| (&a.name, &a.id).cmp(&(&b.name, &b.id)))
    });
    // Each is compared with those that stay, so that three spellings of one
    // author make two pairs with the same author to keep.
    let mut kept: Vec<&Author> = Vec::new();
    let mut pairs = Vec::new();
    for (_, b) in all {
        let alike = |a: &&&Author| a.names().any(|x| b.names().any(|y| is_alike(x, y)));
        let Some(a) = kept.iter().find(alike) else {
            kept.push(b);
            continue;
        };
        pairs.push(Pair {
            version: CHANGE_VERSION,
            id: a.id.clone(),
            name: a.name.clone(),
            other_id: b.id.clone(),
            other_name: b.name.clone(),
        });
    }
    pairs.sort_by(|a, b| (&a.name, &a.other_name).cmp(&(&b.name, &b.other_name)));
    Ok(pairs)
}

/// Make author `other` part of `id`: its names and ID lead there from now on.
pub fn join(id: &str, other: &str, dir: &Path, dry_run: bool) -> Result<AuthorChange, String> {
    let mut archive = Archive::load(dir)?;
    let authors = &mut archive.authors;
    let find = |id: &str| {
        authors
            .find(id)
            .ok_or(format!("{id}: no author has this ID"))
    };
    let (to, from) = (find(id)?, find(other)?);
    if to == from {
        return Ok(AuthorChange::is("unchanged", &authors.all[to]));
    }
    let from = authors.all[from].clone();
    let a = &mut authors.all[to];
    a.aliases.extend(from.ids().map(String::from));
    a.other_names.extend(from.names().map(String::from));
    if a.kind.is_none() {
        a.kind = from.kind;
    }
    a.created = [&a.created, &from.created]
        .into_iter()
        .flatten()
        .min()
        .cloned();
    // One that had the name in every source keeps it there.
    if a.sources.is_empty() || from.sources.is_empty() {
        a.sources.clear();
    } else {
        a.sources.extend(from.sources);
    }
    for (k, v) in from.other {
        a.other.entry(k).or_insert(v);
    }
    a.tidy();
    let change = AuthorChange::is("joined", a);
    authors.all.retain(|x| x.id != from.id);
    archive.save(dry_run)?;
    Ok(change)
}

/// Take out an author that no source names and no note links to.
pub fn remove(
    id: &str,
    stores: Stores,
    notes: &Path,
    dry_run: bool,
) -> Result<AuthorChange, String> {
    let mut archive = Archive::load(stores.archive)?;
    let Some(i) = archive.authors.find(id) else {
        return Ok(AuthorChange::without("unknown"));
    };
    let author = archive.authors.all[i].clone();
    let sources = stores.sources(&archive)?.all();
    let theirs = |s: &&Source| s.author_ids.iter().flatten().any(|a| *a == author.id);
    if let Some(s) = sources.iter().find(theirs) {
        return Err(format!(
            "{} is an author of {}, so the record stays",
            author.name,
            s.title.as_deref().unwrap_or("")
        ));
    }
    let found = references(&author.id, notes, stores.archive, None, false)?.references;
    if !found.is_empty() {
        return Ok(AuthorChange {
            references: found,
            ..AuthorChange::is("linked", &author)
        });
    }
    archive.authors.all.remove(i);
    archive.save(dry_run)?;
    Ok(AuthorChange::is("removed", &author))
}

/// Do something with each line of input, and save. A line that can't be used
/// doesn't stop the others.
fn each_line(
    input: &str,
    stores: Stores,
    dry_run: bool,
    mut run: impl FnMut(Map<String, Value>, &mut Authors, &Sources) -> Result<AuthorChange, String>,
) -> Result<Vec<AuthorChange>, String> {
    let mut archive = Archive::load(stores.archive)?;
    let sources = stores.sources(&archive)?;
    let mut changes = Vec::new();
    for (i, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let done = object(line).and_then(|given| run(given, &mut archive.authors, &sources));
        let mut change = done.unwrap_or_else(|e| AuthorChange {
            error: Some(e),
            ..AuthorChange::without("error")
        });
        change.line = Some(i + 1);
        changes.push(change);
    }
    archive.save(dry_run)?;
    Ok(changes)
}

/// Put the fields given into an author's record. Null takes one away.
fn apply(author: &mut Author, given: &Map<String, Value>, sources: &Sources) -> Result<(), String> {
    for (field, value) in given {
        match field.as_str() {
            "name" => {
                let name = words(field, value)?.filter(|n| is_name(n));
                author.name = name.ok_or("`name` is empty or Unknown")?;
            }
            "other_names" => author.other_names = names(field, value)?,
            "kind" => author.kind = words(field, value)?.map(|k| k.to_lowercase()),
            "created" => author.created = day(field, value)?,
            "sources" => {
                let ids = names(field, value)?.into_iter().map(|id| {
                    let own = sources.lookup(&id).id;
                    own.ok_or_else(|| format!("{id}: no source has this ID"))
                });
                author.sources = ids.collect::<Result<_, _>>()?;
            }
            _ => return Err(format!("unknown field `{field}`")),
        }
    }
    Ok(())
}
