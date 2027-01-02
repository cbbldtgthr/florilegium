//! `source add`: sources get an ID, and so a link, before calibre has them.

use jiff::civil::Date;
use serde_json::Value;

use super::matching::Profile;
use super::{Change, Match, Stores, apply, object};
use crate::archive::{Archive, Book};
use crate::sources::{Source, of_record};

/// Add every source in `input`, one JSON object per line. Each line also sees
/// the ones before it. A line that can't be used doesn't stop the others.
/// `today` is the day a source is created on if its line doesn't say.
pub fn add(input: &str, stores: Stores, today: Date, dry_run: bool) -> Result<Vec<Change>, String> {
    let mut archive = Archive::load(stores.archive)?;
    let mut known: Vec<Source> = stores.sources(&archive)?.all();
    let mut profiles: Vec<Profile> = known.iter().map(Profile::of).collect();
    let mut changes = Vec::new();
    for (i, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut change = Change::on(i + 1);
        match read(line, today) {
            Err(e) => change.error = Some(e),
            Ok((book, anyway)) => {
                let wanted = of_record(&book);
                let profile = Profile::of(&wanted);
                let found = profile.find(profiles.iter().enumerate(), stores.threshold);
                let same = found.same.iter().map(|(i, by)| Match::of(&known[*i], by));
                let alike = found.alike.iter().map(|i| Match::of(&known[*i], "name"));
                match found.same.as_slice() {
                    [(one, _)] => {
                        let s = &known[*one];
                        let title = s.title.as_deref().unwrap_or("");
                        let id = s.id.as_deref().unwrap_or("");
                        change.is("exists", id, title, s.short_title.as_deref());
                        change.matches = same.collect();
                    }
                    [] if anyway || found.alike.is_empty() => {
                        let added = archive.add_book(book, &name_key(&wanted));
                        let b = added.data.book.clone();
                        change.is("added", &b.id, &b.title, None);
                        let created = wanted.created.as_ref();
                        archive.authors.add_missing(&b.authors, &b.id, created);
                        known.push(Source {
                            id: Some(b.id.clone()),
                            ..wanted
                        });
                        profiles.push(profile);
                    }
                    several => {
                        change.status = if several.is_empty() {
                            "possible"
                        } else {
                            "ambiguous"
                        };
                        change.title = wanted.title;
                        change.matches = same.chain(alike).collect();
                    }
                }
            }
        }
        changes.push(change);
    }
    archive.save(dry_run)?;
    Ok(changes)
}

/// A line of input as a record, and whether to add it though names are alike.
fn read(line: &str, today: Date) -> Result<(Book, bool), String> {
    let mut given = object(line)?;
    let anyway = match given.remove("new") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => b,
        Some(_) => return Err("`new` has to be true or false".into()),
    };
    if !given.contains_key("title") {
        return Err("no `title`".into());
    }
    // Null says that the day isn't known.
    given
        .entry("created")
        .or_insert_with(|| today.to_string().into());
    let mut book = Book::default();
    apply(&mut book, &given)?;
    // Both are ours from the start, also when there are no authors yet.
    if let Some(d) = &mut book.details {
        d.own = vec!["authors".into(), "title".into()];
    }
    Ok((book, anyway))
}

/// What its file is named by: what tells it apart best.
fn name_key(s: &Source) -> String {
    let title = s.title.as_deref().unwrap_or("");
    let keys = crate::identifiers::keys(&s.identifiers);
    let key = keys
        .into_iter()
        .next()
        .unwrap_or_else(|| format!("{} {}", crate::id::key_v1(title), s.authors.join(" ")));
    format!("source:{key}")
}
