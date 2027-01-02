//! `authors`: every author with a record, and the sources they made.
//!
//! [`AuthorInfo`] is a public shape other tools integrate against, versioned the
//! way [`crate::resolve::Clipping`] is.

use serde::Serialize;

use super::{Author, Authors, link};
use crate::list::flat;
use crate::sources::Source;

/// Bumped when a field changes meaning or is removed; adding a field does not
/// bump it.
pub const AUTHOR_VERSION: u32 = 1;

/// Every field is always present, null or empty when it does not apply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuthorInfo {
    pub version: u32,
    /// The ID that was asked for.
    pub queried: String,
    /// `found` or `unknown`.
    pub status: &'static str,
    /// The author's own ID, which can differ from the one asked for.
    pub id: Option<String>,
    pub name: Option<String>,
    pub other_names: Vec<String>,
    /// E.g. `person`, `channel` or `organisation`, where known.
    pub kind: Option<String>,
    /// The day the user first noted them, `YYYY-MM-DD`, where known.
    pub created: Option<String>,
    /// In title order.
    pub sources: Vec<SourceRef>,
    /// A Markdown link, ready to paste.
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceRef {
    pub id: String,
    pub title: String,
}

impl AuthorInfo {
    fn of(a: &Author, sources: &[Source]) -> AuthorInfo {
        let theirs = sources
            .iter()
            .filter(|s| s.author_ids.iter().flatten().any(|id| *id == a.id));
        AuthorInfo {
            version: AUTHOR_VERSION,
            queried: a.id.clone(),
            status: "found",
            id: Some(a.id.clone()),
            name: Some(a.name.clone()),
            other_names: a.other_names.clone(),
            kind: a.kind.clone(),
            created: a.created.clone(),
            sources: theirs
                .map(|s| SourceRef {
                    id: s.id.clone().unwrap_or_default(),
                    title: s.title.clone().unwrap_or_default(),
                })
                .collect(),
            link: Some(link(&a.name, &a.id)),
        }
    }

    /// One line for searching and picking: ID, name, kind, link, how many sources
    /// and other names, separated by tabs.
    pub fn line(&self) -> String {
        [
            self.id.as_deref().unwrap_or(""),
            self.name.as_deref().unwrap_or(""),
            self.kind.as_deref().unwrap_or(""),
            self.link.as_deref().unwrap_or(""),
            &self.sources.len().to_string(),
            &self.other_names.join("; "),
        ]
        .map(flat)
        .join("\t")
    }
}

/// Every author by name, or those with these IDs in the order asked for.
pub fn authors(authors: &Authors, sources: &[Source], ids: &[String]) -> Vec<AuthorInfo> {
    if ids.is_empty() {
        let all = authors.all.iter().map(|a| AuthorInfo::of(a, sources));
        let mut all: Vec<AuthorInfo> = all.collect();
        all.sort_by_key(|a| (a.name.as_ref().map(|n| n.to_lowercase()), a.id.clone()));
        return all;
    }
    ids.iter()
        .map(|id| match authors.find(id) {
            Some(i) => AuthorInfo {
                queried: id.clone(),
                ..AuthorInfo::of(&authors.all[i], sources)
            },
            None => AuthorInfo {
                version: AUTHOR_VERSION,
                queried: id.clone(),
                status: "unknown",
                id: None,
                name: None,
                other_names: Vec::new(),
                kind: None,
                created: None,
                sources: Vec::new(),
                link: None,
            },
        })
        .collect()
}
