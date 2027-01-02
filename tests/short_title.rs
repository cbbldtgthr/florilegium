//! Short titles for sources, kept in the archive.

use std::fs;
use std::path::PathBuf;

use florilegium::archive::Archive;
use florilegium::check::check;
use florilegium::config::Config;
use florilegium::derive::{DeriveConfig, derive_calibre};
use florilegium::ingest::{ingest_calibre, ingest_clippings};
use florilegium::list::list;
use florilegium::resolve::{Clipping, resolve};
use florilegium::short_title::{Change, ShortTitleReport, short_title};
use florilegium::sources::{Source, Sources};
use rusqlite::Connection;

const ORCHARD: &str = "11111111-0000-4000-8000-000000000007";
const TALK: &str = "11111111-0000-4000-8000-000000000009";
const FULL: &str = "The Orchard Ledger: A Year of Trees";

struct World(tempfile::TempDir);

impl World {
    /// calibre has a book and a talk; the archive is empty.
    fn new() -> World {
        let w = World(tempfile::tempdir().unwrap());
        fs::create_dir(w.library()).unwrap();
        fs::create_dir(w.archive()).unwrap();
        let db = Connection::open(w.library().join("metadata.db")).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, path TEXT, uuid TEXT);
             CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE books_authors_link (id INTEGER PRIMARY KEY, book INTEGER, author INTEGER);
             CREATE TABLE identifiers (id INTEGER PRIMARY KEY, book INTEGER, type TEXT, val TEXT);
             CREATE TABLE data (id INTEGER PRIMARY KEY, book INTEGER, format TEXT, name TEXT);
             CREATE TABLE annotations (id INTEGER PRIMARY KEY, book INTEGER, format TEXT, user_type TEXT, user TEXT,
                 timestamp REAL, annot_id TEXT, annot_type TEXT, annot_data TEXT, searchable_text TEXT);
             INSERT INTO books VALUES (7, '{FULL}', 'orchard', '{ORCHARD}'), (9, 'A Talk on Trees', 'talk', '{TALK}');
             INSERT INTO authors VALUES (1, 'Mara Penn');
             INSERT INTO books_authors_link VALUES (1, 7, 1);"
        ))
        .unwrap();
        w
    }

    fn library(&self) -> PathBuf {
        self.0.path().join("library")
    }

    fn archive(&self) -> PathBuf {
        self.0.path().join("archive")
    }

    fn change(&self, id: &str, change: Change) -> ShortTitleReport {
        short_title(
            &self.archive(),
            Some(&self.library()),
            id,
            Some(&change),
            false,
        )
        .unwrap()
    }

    fn set(&self, id: &str, name: &str) -> ShortTitleReport {
        self.change(id, Change::Set(name.into()))
    }

    fn source(&self, id: &str) -> Source {
        Sources::load(&self.library(), &self.archive())
            .unwrap()
            .lookup(id)
    }

    fn books(&self) -> Archive {
        Archive::load(&self.archive()).unwrap()
    }

    fn kindle(&self) {
        let input = format!(
            "{FULL} (Penn, Mara)\n- Your Highlight at location 10-11 | Added on Sunday, 4 January 2026 10:01:00\n\nThe orchard keeps two ledgers.\n==========\n"
        );
        ingest_clippings(&input, &self.archive(), &Config::default(), false).unwrap();
    }

    fn link(&self) {
        derive_calibre(
            &self.library(),
            &self.archive(),
            &DeriveConfig::default(),
            false,
            &[],
            false,
        )
        .unwrap();
    }
}

#[test]
fn a_source_without_highlights_can_have_one() {
    let w = World::new();
    let dry = short_title(
        &w.archive(),
        Some(&w.library()),
        ORCHARD,
        Some(&Change::Set("Orchard".into())),
        true,
    );
    assert_eq!((dry.unwrap().status, w.books().books.len()), ("set", 0));

    let r = w.set(&ORCHARD.to_uppercase(), " Orchard\n");
    assert_eq!(
        (r.status, r.title.as_deref(), r.short_title.as_deref()),
        ("set", Some(FULL), Some("Orchard"))
    );
    let s = w.source(ORCHARD);
    assert_eq!(
        (s.title.as_deref(), s.short_title.as_deref(), s.highlights),
        (Some(FULL), Some("Orchard"), 0)
    );
    assert_eq!(s.link.unwrap(), format!("[Orchard](flor:source/{ORCHARD})"));
    assert_eq!(
        w.source(TALK).link.unwrap(),
        format!("[A Talk on Trees](flor:source/{TALK})")
    );
    assert!(check(&w.archive()).is_empty());
    assert_eq!(w.set(ORCHARD, "Orchard").status, "unchanged");

    // The archive knows the source by itself now.
    let r = short_title(&w.archive(), None, ORCHARD, None, false).unwrap();
    assert_eq!((r.status, r.title.as_deref()), ("found", Some(FULL)));
    assert_eq!(w.books().books[0].data.book.authors, ["Mara Penn"]);

    // Taking it away leaves nothing behind.
    let r = w.change(ORCHARD, Change::Remove);
    assert_eq!(
        (r.status, r.previous.as_deref(), r.short_title),
        ("removed", Some("Orchard"), None)
    );
    assert!(w.books().books.is_empty());
}

#[test]
fn a_name_another_source_has_is_refused() {
    let w = World::new();
    assert_eq!(
        w.set(ORCHARD, "a talk on TREES").conflict.as_deref(),
        Some("A Talk on Trees")
    );
    w.set(ORCHARD, "Trees");
    let r = w.set(TALK, "trees");
    assert_eq!(
        (r.status, r.short_title, r.conflict.as_deref()),
        ("conflict", None, Some(FULL))
    );
    assert_eq!(w.source(TALK).short_title, None);
    // Only the capitals of its own differ.
    assert_eq!(w.set(ORCHARD, "TREES").status, "set");
    let bad = |c| short_title(&w.archive(), Some(&w.library()), ORCHARD, Some(&c), false).is_err();
    assert!(bad(Change::Set(" ".into())) && bad(Change::Set(FULL.to_lowercase())));
    assert_eq!(
        w.set("11111111-0000-4000-8000-000000000099", "x").status,
        "unknown"
    );
}

#[test]
fn highlights_that_arrive_later_find_the_short_title() {
    let w = World::new();
    w.set(ORCHARD, "Orchard");
    w.kindle();
    // Not linked to calibre yet, so not known to be the same book.
    assert_eq!(w.books().books.len(), 2);
    let r = ingest_calibre(&w.library(), &w.archive(), &[], false).unwrap();
    assert!(r.possible_duplicates.is_empty());
    w.link();
    let a = w.books();
    assert_eq!(a.books.len(), 1);
    let book = &a.books[0].data.book;
    assert_eq!(
        (book.calibre_uuid.as_deref(), book.cited_as()),
        (Some(ORCHARD), "Orchard")
    );
    assert!(check(&w.archive()).is_empty());

    let id = a.books[0].data.entries[0].id.clone();
    let c = Clipping::of(&id, &resolve(&w.archive(), &id).unwrap(), false)
        .book
        .unwrap();
    assert_eq!(
        (c.title.as_str(), c.short_title.as_deref()),
        (FULL, Some("Orchard"))
    );
    let line = list(&w.archive()).unwrap().remove(0);
    let fields: Vec<_> = line.split('\t').collect();
    assert_eq!((fields[1], fields[5]), (FULL, "Orchard"));

    // Importing again keeps it, and without it the file stays: it has a highlight.
    w.kindle();
    assert_eq!(w.books().books[0].data.book.cited_as(), "Orchard");
    w.change(ORCHARD, Change::Remove);
    assert_eq!(w.books().books[0].data.book.cited_as(), FULL);
}

#[test]
fn check_reports_a_short_title_that_names_two_sources() {
    let w = World::new();
    w.set(ORCHARD, "Orchard");
    w.set(TALK, "Talk");
    let mut a = w.books();
    for b in &mut a.books {
        b.data.book.short_title = Some("Same".into());
    }
    a.save(false).unwrap();
    assert_eq!(check(&w.archive()).len(), 2);
}
