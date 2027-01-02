//! Whether two records are of one source. A shared identifier says so; names
//! that are alike only suggest it, which is for the user to decide.

use std::collections::BTreeSet;

use crate::derive::books::Fingerprint;
use crate::identifiers::{YOUTUBE, keys};
use crate::sources::Source;

/// What a source is compared by.
pub struct Profile {
    kind: Option<String>,
    keys: BTreeSet<String>,
    names: Fingerprint,
}

/// Places in the list searched.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    /// With the type of identifier they share.
    pub same: Vec<(usize, String)>,
    /// Only the names are alike; best first.
    pub alike: Vec<usize>,
}

impl Profile {
    pub fn of(s: &Source) -> Profile {
        let title = s.title.as_deref().unwrap_or("");
        let full = match &s.subtitle {
            Some(sub) => format!("{title}: {sub}"),
            None => title.to_string(),
        };
        Profile {
            kind: s.kind.clone(),
            keys: keys(&s.identifiers),
            names: Fingerprint::of(&full, &s.authors),
        }
    }

    pub fn find<'p>(
        &self,
        among: impl Iterator<Item = (usize, &'p Profile)>,
        threshold: f64,
    ) -> Found {
        let mut found = Found::default();
        let mut alike: Vec<(f64, usize)> = Vec::new();
        for (i, other) in among {
            if let Some(key) = self.keys.intersection(&other.keys).next() {
                let by = key.split(':').next().unwrap_or("");
                found.same.push((i, by.to_string()));
            } else if let Some(score) = self.alike(other, threshold) {
                alike.push((score, i));
            }
        }
        alike.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        found.alike = alike.into_iter().map(|(_, i)| i).collect();
        found
    }

    fn alike(&self, other: &Profile, threshold: f64) -> Option<f64> {
        // A video about a book has the book's name; two videos are never one.
        let kinds = self.kind.as_ref().zip(other.kind.as_ref());
        if kinds.is_some_and(|(a, b)| a != b) || (self.video().is_some() && other.video().is_some())
        {
            return None;
        }
        let score = self.names.score(&other.names);
        // The same whole title is worth asking about whoever it is by: some
        // libraries have a video's speaker as its author, others its channel.
        (score >= threshold || self.names.same_title(&other.names)).then_some(score)
    }

    fn video(&self) -> Option<&String> {
        self.keys.iter().find(|k| k.starts_with(YOUTUBE))
    }
}
