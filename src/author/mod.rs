//! Authors: who made a source, as a record of its own. A person, a channel and an
//! organisation are all authors.
//!
//! A source names its authors; the record says which author a name means. So a
//! name can be corrected, or written in several ways, without touching sources.
//! Names come from calibre too, which has no lasting ID for an author.

pub mod change;
pub mod list;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::id::key_v1;

/// The one file with every author, beside the book files.
pub const AUTHORS_FILE: &str = "authors.json";

/// What a link to an author starts with, before the ID.
pub const LINK_PREFIX: &str = "flor:author/";

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Author {
    /// A UUID in lower case, which links in notes use. It never changes.
    pub id: String,
    pub name: String,
    /// Other ways the name is written, which mean this author too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_names: Vec<String>,
    /// The IDs of authors that turned out to be this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// E.g. `person`, `channel` or `organisation`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The day the user first noted them, `YYYY-MM-DD`, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// For one of several authors with the same name: the sources where the name
    /// means this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    /// Fields this version does not know, kept so a rewrite never drops them.
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

impl Author {
    /// Whether a link with this ID means this author.
    pub fn goes_by(&self, id: &str) -> bool {
        self.ids().any(|i| i.eq_ignore_ascii_case(id))
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.id.as_str()).chain(self.aliases.iter().map(String::as_str))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.name.as_str()).chain(self.other_names.iter().map(String::as_str))
    }

    pub fn is_called(&self, name: &str) -> bool {
        let key = name_key(name);
        self.names().any(|n| name_key(n) == key)
    }

    fn tidy(&mut self) {
        for list in [&mut self.other_names, &mut self.aliases, &mut self.sources] {
            list.sort();
            list.dedup();
        }
        self.other_names.retain(|n| *n != self.name);
        self.aliases.retain(|a| *a != self.id);
    }
}

/// Every author in an archive.
#[derive(Debug, Clone, Default)]
pub struct Authors {
    pub all: Vec<Author>,
    on_disk: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
struct AuthorsFile {
    schema_version: u32,
    authors: Vec<Author>,
}

impl Authors {
    pub fn load(archive: &Path) -> Result<Authors, String> {
        let path = archive.join(AUTHORS_FILE);
        if !path.exists() {
            return Ok(Authors::default());
        }
        let bytes = fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let file: AuthorsFile = serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} is not a valid list of authors: {e}", path.display()))?;
        if file.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "{} has schema_version {}, this tool reads {SCHEMA_VERSION}",
                path.display(),
                file.schema_version
            ));
        }
        Ok(Authors {
            all: file.authors,
            on_disk: Some(bytes),
        })
    }

    /// The canonical bytes of the file; `None` if there is nothing to keep.
    fn to_bytes(&self) -> Option<Vec<u8>> {
        if self.all.is_empty() && self.on_disk.is_none() {
            return None;
        }
        let mut authors = self.all.clone();
        authors.iter_mut().for_each(Author::tidy);
        authors.sort_by(|a, b| a.id.cmp(&b.id));
        let file = AuthorsFile {
            schema_version: SCHEMA_VERSION,
            authors,
        };
        Some(crate::archive::canonical_json(&file))
    }

    pub fn is_canonical_on_disk(&self) -> bool {
        self.on_disk == self.to_bytes()
    }

    /// Write the file if anything changed; says whether it did.
    pub fn save(&mut self, archive: &Path, dry_run: bool) -> Result<bool, String> {
        let bytes = self.to_bytes();
        if bytes == self.on_disk {
            return Ok(false);
        }
        if let Some(bytes) = bytes.filter(|_| !dry_run) {
            crate::archive::write_atomically(&archive.join(AUTHORS_FILE), &bytes)?;
            self.on_disk = Some(bytes);
        }
        Ok(true)
    }

    /// The author a link with this ID means.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.all.iter().position(|a| a.goes_by(id))
    }

    /// The author a name means in one source. `is_source` says whether an ID is
    /// that source's.
    pub fn named(&self, name: &str, is_source: impl Fn(&str) -> bool) -> Option<usize> {
        let called = || {
            let all = self.all.iter().enumerate();
            all.filter(|(_, a)| a.is_called(name))
        };
        called()
            .find(|(_, a)| a.sources.iter().any(|s| is_source(s)))
            .or_else(|| called().find(|(_, a)| a.sources.is_empty()))
            .map(|(i, _)| i)
    }

    /// Add an author, giving it its ID.
    pub fn add(&mut self, mut author: Author) -> &Author {
        let key = name_key(&author.name);
        author.id = (0..)
            .map(|n| crate::id::author_id(&key, n))
            .find(|id| self.find(id).is_none())
            .expect("some ID is free");
        author.tidy();
        self.all.push(author);
        self.all.last().unwrap()
    }

    /// Give each author of one source that has no record one, `created` the day
    /// the source was.
    pub fn add_missing(&mut self, names: &[String], source: &str, created: Option<&String>) {
        for name in names.iter().filter(|n| is_name(n)) {
            if self
                .named(name, |s| s.eq_ignore_ascii_case(source))
                .is_none()
            {
                self.add(Author {
                    name: name.clone(),
                    created: created.cloned(),
                    ..Author::default()
                });
            }
        }
    }
}

/// Whether it names anyone: calibre writes `Unknown` where it knows no author.
pub fn is_name(name: &str) -> bool {
    !matches!(key_v1(name).as_str(), "" | "unknown")
}

/// Names that are the same but for case, spacing and `Penn, Mara` for
/// `Mara Penn`, as a Kindle has it. calibre keeps that comma as `|`, and archives
/// can still have it so.
pub fn name_key(name: &str) -> String {
    let key = key_v1(name).replace('|', ",");
    match key.split_once(',') {
        Some((last, first)) if !first.contains(',') => format!("{} {}", first.trim(), last.trim())
            .trim()
            .to_string(),
        _ => key,
    }
}

/// Whether two names are likely one person's: the same last name, and first names
/// of which one can be short for the other. Only for asking the user.
pub fn is_alike(a: &str, b: &str) -> bool {
    let words = |name: &str| -> Vec<String> {
        // A degree or the like after a comma is not a name.
        let name = key_v1(name);
        let name = match name.split_once(',') {
            Some((name, title)) if is_title(title) => name.to_string(),
            _ => name_key(&name),
        };
        let words = name.split(|c: char| !c.is_alphanumeric() && c != '\'');
        let words = words.filter(|w| !w.is_empty() && !is_title(w));
        words.map(String::from).collect()
    };
    let (a, b) = (words(a), words(b));
    let (Some((last_a, first_a)), Some((last_b, first_b))) = (a.split_last(), b.split_last())
    else {
        return false;
    };
    // `M. J.`, `M.J.` and `Mara Jane` all start with an M.
    let short_for = |x: &String, y: &String| {
        let initial = x.chars().count() == 1 || y.chars().count() == 1;
        x == y || (initial && x.chars().next() == y.chars().next())
    };
    let (short, long) = if first_a.len() <= first_b.len() {
        (first_a, first_b)
    } else {
        (first_b, first_a)
    };
    let in_order = last_a == last_b
        && !short.is_empty()
        && short_for(&short[0], &long[0])
        && short[1..]
            .iter()
            .all(|x| long[1..].iter().any(|y| short_for(x, y)));
    let sorted = |words: &[String]| {
        let mut words = words.to_vec();
        words.sort();
        words
    };
    in_order || (a.len() > 1 && sorted(&a) == sorted(&b))
}

fn is_title(word: &str) -> bool {
    let word = word.replace(['.', ' '], "");
    matches!(
        word.as_str(),
        "phd" | "md" | "dr" | "prof" | "jr" | "sr" | "rev" | "ma"
    )
}

/// `[name](flor:author/ID)`.
pub fn link(name: &str, id: &str) -> String {
    crate::sources::link_to(LINK_PREFIX, name, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_name_however_it_is_ordered() {
        assert_eq!(name_key("Penn, Mara"), name_key("mara  PENN"));
        assert_eq!(name_key("Penn| Mara"), name_key("Mara Penn"));
        assert_ne!(name_key("Mara J. Penn"), name_key("Mara Penn"));
        assert!(!is_name(" Unknown ") && !is_name("") && is_name("Mara Penn"));
    }

    #[test]
    fn names_that_can_be_one_persons_are_alike() {
        for (a, b) in [
            ("Mara Penn", "Mara J. Penn"),
            ("M. J. Penn", "M.J. Penn"),
            ("M. Penn", "Mara Penn"),
            ("Mara Penn, PhD", "Mara Penn"),
            ("Penn Mara", "Mara Penn"),
        ] {
            assert!(is_alike(a, b) && is_alike(b, a), "{a} / {b}");
        }
        for (a, b) in [
            ("Mara Penn", "Ivo Penn"),
            ("Mara Penn", "Maud Penn"),
            ("M. K. Penn", "M. J. Penn"),
            ("Penn", "Mara Penn"),
            ("Mara Penn", "Mara Stone"),
        ] {
            assert!(!is_alike(a, b) && !is_alike(b, a), "{a} / {b}");
        }
    }
}
