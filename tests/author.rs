//! Authors as records of their own, on a made-up library, archive and notes.

use std::fs;
use std::path::PathBuf;

use florilegium::archive::Archive;
use florilegium::author::change::{AuthorChange, add, collect, edit, join, remove, suggest};
use florilegium::author::list::{AuthorInfo, authors};
use florilegium::check::check;
use florilegium::references::{Kind, references};
use florilegium::source::{Stores, add::add as add_sources, edit::edit as edit_sources};
use florilegium::sources::Sources;
use rusqlite::Connection;
use serde_json::{Value, json};

const LEDGER: &str = "11111111-2222-4333-8444-555555555555";
const TALK: &str = "22222222-2222-4333-8444-555555555555";
const TODAY: jiff::civil::Date = jiff::civil::date(2026, 2, 1);

struct World(tempfile::TempDir);

impl World {
    /// calibre has a book by Mara Penn and a talk by an unknown author.
    fn new() -> World {
        let w = World(tempfile::tempdir().unwrap());
        for d in ["library", "archive", "notes"] {
            fs::create_dir(w.path(d)).unwrap();
        }
        let db = Connection::open(w.path("library").join("metadata.db")).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, path TEXT, uuid TEXT);
             CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE books_authors_link (id INTEGER PRIMARY KEY, book INTEGER, author INTEGER);
             CREATE TABLE identifiers (id INTEGER PRIMARY KEY, book INTEGER, type TEXT, val TEXT);
             CREATE TABLE data (id INTEGER PRIMARY KEY, book INTEGER, format TEXT, name TEXT);
             INSERT INTO books VALUES (7, 'The Orchard Ledger', 'a', '{LEDGER}'), (8, 'How Trees Talk', 'b', '{TALK}');
             INSERT INTO authors VALUES (1, 'Mara Penn'), (2, 'Unknown');
             INSERT INTO books_authors_link VALUES (1, 7, 1), (2, 8, 2);"
        ))
        .unwrap();
        w
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn with<T>(&self, run: impl FnOnce(Stores) -> Result<T, String>) -> T {
        let (archive, library) = (self.path("archive"), self.path("library"));
        run(Stores {
            archive: &archive,
            library: Some(&library),
            kind_column: None,
            threshold: 0.85,
        })
        .unwrap()
    }

    fn source(&self, line: Value) -> String {
        let c = self.with(|s| add_sources(&line.to_string(), s, TODAY, false));
        c[0].id.clone().unwrap()
    }

    fn add(&self, line: Value) -> AuthorChange {
        self.with(|s| add(&line.to_string(), s, TODAY, false))
            .remove(0)
    }

    fn edit(&self, line: Value) -> AuthorChange {
        self.with(|s| edit(&line.to_string(), s, false)).remove(0)
    }

    fn authors(&self, ids: &[&str]) -> Vec<AuthorInfo> {
        let archive = Archive::load(&self.path("archive")).unwrap();
        let all = Sources::of(&archive, Some(&self.path("library")), None).unwrap();
        let ids: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
        authors(&archive.authors, &all.all(), &ids)
    }

    fn author(&self, id: &str) -> AuthorInfo {
        self.authors(&[id]).remove(0)
    }

    /// The titles of an author's sources.
    fn made(&self, id: &str) -> Vec<String> {
        let sources = self.author(id).sources.into_iter();
        sources.map(|s| s.title).collect()
    }

    fn names(&self) -> Vec<String> {
        let all = self.authors(&[]).into_iter();
        all.filter_map(|a| a.name).collect()
    }

    fn id(&self, name: &str) -> String {
        let all = self.authors(&[]).into_iter();
        let mut named = all.filter(|a| a.name.as_deref() == Some(name));
        named.next().unwrap().id.unwrap()
    }

    fn sound(&self) {
        assert_eq!(check(&self.path("archive")), []);
    }
}

#[test]
fn every_author_gets_a_record_once() {
    let w = World::new();
    let dry = w.with(|s| collect(s, true));
    assert!(!w.path("archive").join("authors.json").exists());
    let found = w.with(|s| collect(s, false));
    assert_eq!(found, dry);
    assert_eq!(w.names(), ["Mara Penn"]);
    let a = w.author(found[0].id.as_ref().unwrap());
    assert_eq!(w.made(a.id.as_ref().unwrap()), ["The Orchard Ledger"]);
    // When the book was first noted isn't known, so neither is this.
    assert_eq!((a.status, a.created.as_deref()), ("found", None));
    let link = a.link.unwrap();
    assert!(link.starts_with("[Mara Penn](flor:author/"), "{link}");

    let file = || fs::read(w.path("archive").join("authors.json")).unwrap();
    let before = file();
    assert_eq!(w.with(|s| collect(s, false)), []);
    assert_eq!(file(), before);
    assert_eq!(w.author(TALK).status, "unknown");
    w.sound();
}

#[test]
fn a_new_source_brings_its_authors_with_its_day() {
    let w = World::new();
    w.source(json!({"title": "Frost", "authors": ["Field Channel", "Penn, Mara"], "created": "2022-12-25"}));
    let channel = w.id("Field Channel");
    assert_eq!(w.author(&channel).created.as_deref(), Some("2022-12-25"));
    // Another source with the author changes nothing about them.
    w.source(json!({"title": "Hedges", "authors": ["Field Channel"]}));
    assert_eq!(w.author(&channel).created.as_deref(), Some("2022-12-25"));
    assert_eq!(w.made(&channel), ["Frost", "Hedges"]);
    // A Kindle writes the name the other way round.
    let mara = w.id("Penn, Mara");
    assert_eq!(w.made(&mara), ["Frost", "The Orchard Ledger"]);
    assert_eq!(w.with(|s| collect(s, false)), []);

    let talk = json!({"id": TALK, "authors": ["Ivo Stone"]}).to_string();
    w.with(|s| edit_sources(&talk, s, false));
    assert_eq!(w.made(&w.id("Ivo Stone")), ["How Trees Talk"]);
    w.sound();
}

#[test]
fn a_comma_in_calibre_is_read_as_one() {
    let w = World::new();
    w.source(json!({"title": "Frost", "authors": ["Mara Penn"]}));
    let db = Connection::open(w.path("library").join("metadata.db")).unwrap();
    db.execute("UPDATE authors SET name = 'Penn| Mara' WHERE id = 1", [])
        .unwrap();
    assert_eq!(w.with(|s| collect(s, false)), []);
    assert_eq!(w.made(&w.id("Mara Penn")), ["Frost", "The Orchard Ledger"]);
}

#[test]
fn an_author_can_be_corrected_and_keeps_the_id() {
    let w = World::new();
    w.with(|s| collect(s, false));
    let id = w.id("Mara Penn");
    let c = w
        .edit(json!({"id": id, "name": "Mara J. Penn", "kind": "Person", "created": "2021-03-04"}));
    assert_eq!(
        (c.status, c.name.as_deref()),
        ("changed", Some("Mara J. Penn"))
    );
    let a = w.author(&id);
    assert_eq!(a.other_names, ["Mara Penn"]);
    assert_eq!(a.kind.as_deref(), Some("person"));
    assert_eq!(a.created.as_deref(), Some("2021-03-04"));
    // calibre still has the old name.
    assert_eq!(w.made(&id), ["The Orchard Ledger"]);
    assert_eq!(
        w.edit(json!({"id": id, "kind": "person"})).status,
        "unchanged"
    );

    let ivo = w.add(json!({"name": "Ivo Stone"}));
    assert_eq!(ivo.status, "added");
    let ivo = ivo.id.unwrap();
    assert_eq!(w.author(&ivo).created.as_deref(), Some("2026-02-01"));
    assert_eq!(w.add(json!({"name": "stone, ivo"})).status, "exists");
    for (line, why) in [
        (json!({"id": ivo, "name": "Mara Penn"}), "flor author join"),
        (json!({"id": ivo, "name": "Unknown"}), "empty or Unknown"),
        (json!({"id": ivo, "created": "2021"}), "has to be a day"),
        (json!({"id": ivo, "born": "1970"}), "unknown field"),
        (json!({"id": "x"}), "not an author's ID"),
    ] {
        let e = w.edit(line).error.unwrap();
        assert!(e.contains(why), "{e}");
    }
    assert_eq!(w.edit(json!({"id": TALK})).status, "unknown");
    w.sound();
}

#[test]
fn two_spellings_of_one_author_can_be_joined() {
    let w = World::new();
    w.source(json!({"title": "Frost", "authors": ["Mara J. Penn"], "created": "2022-12-25"}));
    w.source(json!({"title": "Hedges", "authors": ["Ivo Penn", "M. J. Penn"]}));
    w.with(|s| collect(s, false));
    let pairs = w.with(suggest);
    let kept: Vec<&str> = pairs.iter().map(|p| p.name.as_str()).collect();
    assert_eq!((pairs.len(), kept[0]), (2, kept[1]));
    let (keep, other) = (w.id("Mara Penn"), w.id("Mara J. Penn"));
    let archive = w.path("archive");
    assert_eq!(
        join(&keep, &other, &archive, false).unwrap().status,
        "joined"
    );
    let a = w.author(&other);
    assert_eq!(a.id.as_ref(), Some(&keep));
    assert_eq!(a.created.as_deref(), Some("2022-12-25"));
    assert_eq!(w.made(&keep), ["Frost", "The Orchard Ledger"]);
    assert_eq!(w.with(suggest).len(), 1);
    join(&keep, &w.id("M. J. Penn"), &archive, false).unwrap();
    assert_eq!(w.with(suggest), []);
    assert_eq!(
        join(&keep, &other, &archive, false).unwrap().status,
        "unchanged"
    );
    assert!(join(&keep, TALK, &archive, false).is_err());
    w.sound();
}

#[test]
fn two_authors_can_share_a_name() {
    let w = World::new();
    let frost = w.source(json!({"title": "Frost", "authors": ["Mara Penn"]}));
    let first = w.id("Mara Penn");
    let c = w.add(json!({"name": "Mara Penn", "new": true}));
    assert!(c.error.unwrap().contains("`sources`"));
    let c = w.add(json!({"name": "Mara Penn", "new": true, "kind": "channel", "sources": [frost]}));
    let second = c.id.unwrap();
    assert_ne!(first, second);
    assert_eq!(w.made(&first), ["The Orchard Ledger"]);
    assert_eq!(w.made(&second), ["Frost"]);
    assert_eq!(w.with(|s| collect(s, false)), []);
    w.sound();
}

#[test]
fn notes_that_link_to_an_author_are_found_and_keep_the_record() {
    let w = World::new();
    w.with(|s| collect(s, false));
    let mara = w.id("Mara Penn");
    let ivo = w.add(json!({"name": "Ivo Stone"})).id.unwrap();
    let note = format!(
        "I met [Ivo](flor:author/{ivo}).\n\n[Mara](flor:author/{}) wrote [it](flor:source/{LEDGER}).\n\n`flor:author/{mara}`\n",
        mara.to_uppercase()
    );
    fs::write(w.path("notes").join("People.md"), note).unwrap();
    let find = |id: &str, of_sources: bool| {
        let (notes, archive, library) = (w.path("notes"), w.path("archive"), w.path("library"));
        let r = references(id, &notes, &archive, Some(&library), of_sources).unwrap();
        let places = r.references.iter().map(|x| (x.line, x.kind));
        (r.kind, r.title.clone(), places.collect::<Vec<_>>())
    };
    let named = Some("Mara Penn".to_string());
    assert_eq!(
        find(&mara, false),
        (Kind::Author, named.clone(), vec![(3, Kind::Author)])
    );
    assert_eq!(
        find(&mara, true),
        (
            Kind::Author,
            named,
            vec![(3, Kind::Source), (3, Kind::Author)]
        )
    );
    assert_eq!(find(LEDGER, false).2, [(3, Kind::Source)]);

    let notes = w.path("notes");
    let r = w.with(|s| remove(&ivo, s, &notes, false));
    assert_eq!((r.status, r.references.len()), ("linked", 1));
    fs::write(notes.join("People.md"), "Nothing.").unwrap();
    assert_eq!(w.with(|s| remove(&ivo, s, &notes, false)).status, "removed");
    assert_eq!(w.with(|s| remove(&ivo, s, &notes, false)).status, "unknown");
    let stays = w.with(|s| Ok(remove(&mara, s, &notes, false).unwrap_err()));
    assert!(stays.contains("The Orchard Ledger"), "{stays}");
    w.sound();
}
