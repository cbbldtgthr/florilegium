//! Sources the archive keeps itself: added before calibre has them, and
//! connected later. On a made-up library, archive and folder of notes.

use std::fs;
use std::path::PathBuf;

use florilegium::archive::Archive;
use florilegium::browse::browse;
use florilegium::check::check;
use florilegium::config::Config;
use florilegium::derive::{DeriveConfig, derive_calibre};
use florilegium::ingest::{IngestReport, ingest_clippings};
use florilegium::period::Period;
use florilegium::references::references;
use florilegium::resolve::{Clipping, Resolver};
use florilegium::short_title::{self, short_title};
use florilegium::source::connect::{connect, disconnect, suggest};
use florilegium::source::remove::remove;
use florilegium::source::{Change, Stores, add::add, edit::edit};
use florilegium::sources::{Source, Sources};
use rusqlite::Connection;
use serde_json::{Value, json};

const LEDGER: &str = "11111111-2222-4333-8444-555555555555";
const TODAY: jiff::civil::Date = jiff::civil::date(2026, 2, 1);
const TALK: &str = "22222222-2222-4333-8444-555555555555";

struct World(tempfile::TempDir);

impl World {
    /// calibre has a book with an ISBN and a talk without any identifier.
    fn new() -> World {
        let w = World(tempfile::tempdir().unwrap());
        for d in ["library", "archive", "notes"] {
            fs::create_dir(w.path(d)).unwrap();
        }
        w.sql(&format!(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, path TEXT, uuid TEXT);
             CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE books_authors_link (id INTEGER PRIMARY KEY, book INTEGER, author INTEGER);
             CREATE TABLE identifiers (id INTEGER PRIMARY KEY, book INTEGER, type TEXT, val TEXT);
             CREATE TABLE data (id INTEGER PRIMARY KEY, book INTEGER, format TEXT, name TEXT);
             CREATE TABLE custom_columns (id INTEGER PRIMARY KEY, label TEXT, datatype TEXT, is_multiple BOOL, normalized BOOL);
             CREATE TABLE custom_column_3 (id INTEGER PRIMARY KEY, value TEXT);
             CREATE TABLE books_custom_column_3_link (id INTEGER PRIMARY KEY, book INTEGER, value INTEGER);
             INSERT INTO custom_columns VALUES (3, 'kind', 'enumeration', 0, 1), (4, 'score', 'rating', 0, 1);
             INSERT INTO custom_column_3 VALUES (1, 'Video');
             INSERT INTO books_custom_column_3_link VALUES (1, 8, 1);
             INSERT INTO books VALUES (7, 'The Orchard Ledger', 'a', '{LEDGER}'), (8, 'How Trees Talk', 'b', '{TALK}');
             INSERT INTO authors VALUES (1, 'Mara Penn'), (2, 'Ivo Stone');
             INSERT INTO books_authors_link VALUES (1, 7, 1), (2, 8, 2);
             INSERT INTO identifiers VALUES (1, 7, 'isbn', '0-306-40615-2');"
        ));
        w
    }

    fn sql(&self, sql: &str) {
        let db = Connection::open(self.path("library").join("metadata.db")).unwrap();
        db.execute_batch(sql).unwrap();
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn with<T>(&self, run: impl FnOnce(Stores) -> Result<T, String>) -> Result<T, String> {
        let (archive, library) = (self.path("archive"), self.path("library"));
        run(Stores {
            archive: &archive,
            library: Some(&library),
            kind_column: Some("#kind"),
            threshold: 0.85,
        })
    }

    fn add(&self, lines: &[Value]) -> Vec<Change> {
        self.with(|s| add(&jsonl(lines), s, TODAY, false)).unwrap()
    }

    /// Adds one source, which has to work, and gives its ID.
    fn added(&self, line: Value) -> String {
        let c = self.add(&[line]).remove(0);
        assert_eq!(c.status, "added", "{c:?}");
        c.id.unwrap()
    }

    fn edit(&self, line: Value) -> Change {
        self.with(|s| edit(&jsonl(&[line]), s, false))
            .unwrap()
            .remove(0)
    }

    fn connect(&self, id: &str, to: &str) -> Result<Option<String>, String> {
        self.with(|s| connect(id, to, s, false)).map(|c| {
            assert_eq!((c.status, c.id.as_str()), ("connected", id));
            c.joined
        })
    }

    fn sources(&self) -> Sources {
        let archive = Archive::load(&self.path("archive")).unwrap();
        Sources::of(&archive, Some(&self.path("library")), Some("kind")).unwrap()
    }

    fn source(&self, id: &str) -> Source {
        self.sources().lookup(id)
    }

    fn inbox(&self) -> Vec<String> {
        let all = self.sources().all().into_iter();
        all.filter(|s| !s.in_calibre)
            .filter_map(|s| s.title)
            .collect()
    }

    fn note(&self, text: &str) {
        fs::write(self.path("notes/Note.md"), text).unwrap();
    }

    fn linked(&self, id: &str) -> Vec<String> {
        let r = references(id, &self.path("notes"), &self.path("archive"), None, false).unwrap();
        r.references.into_iter().map(|r| r.id).collect()
    }

    fn kindle(&self, title_line: &str) -> IngestReport {
        let input = format!(
            "{title_line}\n- Your Highlight at location 10-11 | Added on Sunday, 4 January 2026 10:01:00\n\nThe orchard keeps two ledgers.\n==========\n"
        );
        ingest_clippings(&input, &self.path("archive"), &Config::default(), false).unwrap()
    }

    fn files(&self) -> usize {
        Archive::load(&self.path("archive")).unwrap().books.len()
    }

    fn sound(&self) {
        assert_eq!(check(&self.path("archive")), []);
    }
}

fn jsonl(lines: &[Value]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

fn statuses(changes: &[Change]) -> Vec<&str> {
    changes.iter().map(|c| c.status).collect()
}

#[test]
fn a_source_gets_a_link_before_calibre_has_it() {
    let w = World::new();
    let book = json!({"kind": "Book", "title": "Echoes  of Frost", "subtitle": "A Winter", "authors": ["Ana Vell"],
        "published": 2019, "first_published": "2001-05", "isbn": "978-0-8044-2957-3"});
    let video = json!({"kind": "video", "title": "Why Hedges Move", "authors": ["Field Channel"],
        "youtube": "https://youtu.be/abcDEF_-123", "url": "https://youtu.be/abcDEF_-123"});
    let lines = [book, video, json!({"title": "Only a Title"})];
    // A dry run writes nothing, and gives the same IDs.
    let dry = w.with(|s| add(&jsonl(&lines), s, TODAY, true)).unwrap();
    assert_eq!(w.files(), 0);
    let added = w.add(&lines);
    assert_eq!((&dry, statuses(&added)), (&added, vec!["added"; 3]));
    w.sound();

    let id = added[0].id.as_deref().unwrap();
    assert_eq!(
        added[0].link.as_deref().unwrap(),
        format!("[Echoes of Frost](flor:source/{id})")
    );
    let s = w.source(&id.to_uppercase());
    assert_eq!(s.id.as_deref(), Some(id));
    assert_eq!(
        (s.kind.as_deref(), s.subtitle.as_deref()),
        (Some("book"), Some("A Winter"))
    );
    assert_eq!(
        (s.published.as_deref(), s.first_published.as_deref()),
        (Some("2019"), Some("2001-05"))
    );
    assert_eq!(s.identifiers["isbn"], "9780804429573");
    assert!(!s.in_calibre && s.open.is_none() && s.calibre_uuid.is_none() && s.web.is_none());
    let v = w.source(added[1].id.as_deref().unwrap());
    assert_eq!(v.web.as_deref(), Some("https://youtu.be/abcDEF_-123"));
    assert_eq!(v.identifiers["youtube"], "abcDEF_-123");
    assert_eq!(
        w.inbox(),
        ["Echoes of Frost", "Only a Title", "Why Hedges Move"]
    );

    // Adding them again gives what is there, and changes no bytes.
    let before = fs::read_dir(w.path("archive"))
        .unwrap()
        .map(|f| fs::read(f.unwrap().path()).unwrap());
    let before: Vec<_> = before.collect();
    let again = w.add(&lines);
    assert_eq!(statuses(&again), ["exists", "exists", "possible"]);
    assert_eq!((&again[0].id, &again[1].id), (&added[0].id, &added[1].id));
    assert_eq!(again[2].matches[0].id, *added[2].id.as_ref().unwrap());
    let after = fs::read_dir(w.path("archive"))
        .unwrap()
        .map(|f| fs::read(f.unwrap().path()).unwrap());
    assert_eq!(before, after.collect::<Vec<_>>());
}

#[test]
fn a_source_calibre_has_already_is_found_by_identifier_and_only_suggested_by_name() {
    let w = World::new();
    let changes = w.add(&[
        json!({"title": "Another title", "isbn": "9780306406157"}),
        json!({"title": "The Orchard Ledger: A Year of Trees", "authors": ["Penn, Mara"]}),
        // By its channel here, and by its speaker in calibre.
        json!({"title": "How trees talk", "authors": ["Field Channel"], "kind": "video"}),
        json!({"title": "How trees talk", "authors": ["Ivo Stone"], "kind": "book"}),
        json!({"title": "The Orchard Ledger", "authors": ["Mara Penn"], "new": true}),
        json!({"title": "[Untitled]"}),
        json!({"title": "[Untitled]"}),
    ]);
    assert_eq!(
        statuses(&changes),
        [
            "exists", "possible", "possible", "added", "added", "added", "possible"
        ]
    );
    assert_eq!(changes[0].id.as_deref(), Some(LEDGER));
    assert_eq!(changes[0].matches[0].by, "isbn");
    let m = &changes[1].matches[0];
    assert_eq!(
        (m.id.as_str(), m.by.as_str(), m.in_calibre),
        (LEDGER, "name", true)
    );
    assert_eq!(changes[2].matches[0].id, TALK);
    assert!(changes[1].id.is_none() && changes[1].link.is_none());

    let two = w.add(&[
        json!({"title": "A Walk", "url": "https://example.org/walk"}),
        json!({"title": "Mixed up", "url": "http://www.example.org/walk/", "isbn": "0306406152"}),
    ]);
    assert_eq!(statuses(&two), ["added", "ambiguous"]);
    assert_eq!(two[1].matches.len(), 2);
}

#[test]
fn two_videos_of_one_series_are_two_sources() {
    let w = World::new();
    let video = |id: &str| json!({"title": "Hedge Hour: part one", "authors": ["Field Channel"], "youtube": id});
    assert_eq!(
        statuses(&w.add(&[
            video("aaaaaaaaaa1"),
            video("aaaaaaaaaa2"),
            video("aaaaaaaaaa1")
        ])),
        ["added", "added", "exists"]
    );
}

#[test]
fn a_line_that_cannot_be_used_says_why_and_stops_no_other() {
    let w = World::new();
    let input = [
        "nonsense",
        "[]",
        r#"{"kind": "book"}"#,
        r#"{"title": " "}"#,
        r#"{"title": "x", "author": "y"}"#,
        r#"{"title": "x", "authors": "y"}"#,
        r#"{"title": "x", "isbn": "9780306406158"}"#,
        r#"{"title": "x", "youtube": "https://example.org"}"#,
        r#"{"title": "x", "url": "javascript:alert(1)"}"#,
        r#"{"title": "x", "published": "2019-13"}"#,
        r#"{"title": "x", "published": 19}"#,
        "",
        r#"{"title": "fine", "isbn": null, "authors": null, "kind": ""}"#,
    ];
    let changes = w.with(|s| add(&input.join("\n"), s, TODAY, false)).unwrap();
    assert_eq!(changes.len(), 12);
    let (last, wrong) = changes.split_last().unwrap();
    assert!(
        wrong
            .iter()
            .all(|c| c.status == "error" && c.error.is_some()),
        "{wrong:#?}"
    );
    assert_eq!((last.status, last.line, w.files()), ("added", 13, 1));
}

#[test]
fn a_source_keeps_its_id_when_it_is_connected_to_calibre() {
    let w = World::new();
    let id = w.added(
        json!({"title": "The Orchard Ledger", "authors": ["M. Penn"], "kind": "book", "new": true}),
    );
    // calibre's item was linked to as well, and has a short title.
    let name = short_title::Change::Set("Orchard".into());
    short_title(
        &w.path("archive"),
        Some(&w.path("library")),
        LEDGER,
        Some(&name),
        false,
    )
    .unwrap();
    w.note(&format!(
        "[a](flor:source/{id})\n\n[b](flor:source/{})\n",
        LEDGER.to_uppercase()
    ));
    assert_eq!(w.linked(&id), [id.as_str()]);

    let s = w.with(suggest).unwrap();
    assert_eq!((s.len(), s[0].matches[0].id.as_str()), (1, LEDGER));
    w.with(|s| connect(&id, LEDGER, s, true)).unwrap();
    assert_eq!(w.files(), 2, "a dry run");
    assert!(w.connect(&id, LEDGER).unwrap().is_some());
    w.sound();
    assert_eq!(w.files(), 1);
    for asked in [&id, LEDGER] {
        let s = w.source(asked);
        assert_eq!((s.id.as_deref(), s.in_calibre), (Some(id.as_str()), true));
        assert_eq!(s.calibre_uuid.as_deref(), Some(LEDGER));
        // What was given here wins over calibre.
        assert_eq!(s.authors, ["M. Penn"]);
        assert_eq!(s.link.unwrap(), format!("[Orchard](flor:source/{id})"));
        assert_eq!(w.linked(asked), [id.as_str(), LEDGER]);
    }
    assert!(w.inbox().is_empty());
    assert_eq!(w.sources().all().len(), 2);
    assert_eq!(
        w.with(|s| connect(&id, LEDGER, s, false)).unwrap().status,
        "unchanged"
    );
    assert!(w.connect(&id, TALK).unwrap_err().contains("already"));

    // The library is replaced: every link still means the same.
    w.sql(&format!(
        "UPDATE books SET uuid = '33333333-2222-4333-8444-555555555555' WHERE uuid = '{LEDGER}'"
    ));
    assert_eq!(w.inbox(), ["The Orchard Ledger"]);
    w.connect(&id, "33333333-2222-4333-8444-555555555555")
        .unwrap();
    assert_eq!(w.source(LEDGER).id, Some(id.clone()));
    assert_eq!(w.linked(&id).len(), 2);
    w.sound();
}

#[test]
fn a_wrong_connection_can_be_undone_while_there_are_no_highlights() {
    let w = World::new();
    let id = w.added(json!({"title": "Frost"}));
    w.connect(&id, TALK).unwrap();
    w.with(|s| disconnect(&id, s, false)).unwrap();
    assert_eq!(w.inbox(), ["Frost"]);
    assert_eq!(w.source(TALK).id.as_deref(), Some(TALK));
    w.connect(&id, LEDGER).unwrap();
    w.kindle("Zebra (Stone, Abel)");
    let zebra = w.source(&w.inbox_id("Zebra"));
    w.connect(zebra.id.as_deref().unwrap(), TALK).unwrap();
    assert!(
        w.with(|s| disconnect(TALK, s, false))
            .unwrap_err()
            .contains("highlights")
    );
}

impl World {
    fn inbox_id(&self, title: &str) -> String {
        let all = self.sources().all().into_iter();
        let mut found = all.filter(|s| s.title.as_deref() == Some(title) && !s.in_calibre);
        found.next().unwrap().id.unwrap()
    }
}

#[test]
fn kindle_highlights_of_a_waiting_book_go_to_it() {
    let w = World::new();
    let id = w.added(json!({"kind": "book", "title": "Echoes of Frost", "authors": ["Ana Vell"]}));
    w.added(json!({"kind": "video", "title": "Hedges", "authors": ["Ivo Stone"]}));
    let r = w.kindle("Echoes of Frost: A Winter (Vell, Ana)");
    assert_eq!(
        (r.joined_sources.len(), r.warnings.len(), w.files()),
        (1, 0, 2)
    );
    assert_eq!(w.source(&id).highlights, 1);
    assert_eq!(w.source(&id).title.as_deref(), Some("Echoes of Frost"));
    // Again, nothing changes.
    assert!(
        w.kindle("Echoes of Frost: A Winter (Vell, Ana)")
            .saved
            .updated
            .is_empty()
    );
    // A video isn't on a Kindle, and a name alone isn't enough.
    w.added(json!({"title": "Ledgers"}));
    let r = w.kindle("Hedges (Stone, Ivo)");
    assert_eq!((r.joined_sources.len(), r.warnings.len()), (0, 0));
    let r = w.kindle("Ledgers (Stone, Ivo)");
    assert_eq!((r.joined_sources.len(), r.warnings.len()), (0, 1));
    assert!(r.warnings[0].contains("merge-books"));
}

#[test]
fn a_kindle_book_can_be_linked_to_and_keeps_that_id_in_calibre() {
    let w = World::new();
    w.kindle("The Orchard Ledger (Penn, Mara)");
    let id = w.inbox_id("The Orchard Ledger");
    derive_calibre(
        &w.path("library"),
        &w.path("archive"),
        &DeriveConfig::default(),
        false,
        &[],
        false,
    )
    .unwrap();
    let s = w.source(LEDGER);
    assert_eq!((s.id, s.in_calibre, s.highlights), (Some(id), true, 1));
    // The Kindle's way of writing a name doesn't win over calibre's.
    assert_eq!(s.authors, ["Mara Penn"]);
    w.sound();
}

#[test]
fn an_archive_from_before_gives_each_source_the_id_it_was_linked_by() {
    let w = World::new();
    w.kindle("The Orchard Ledger (Penn, Mara)");
    let file = fs::read_dir(w.path("archive"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut old: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let given = old["book"].as_object_mut().unwrap().remove("id").unwrap();
    fs::write(&file, old.to_string()).unwrap();
    assert_eq!(json!(w.inbox_id("The Orchard Ledger")), given);
    old["book"]["calibre_uuid"] = json!(LEDGER.to_uppercase());
    fs::write(&file, old.to_string()).unwrap();
    assert_eq!(w.source(LEDGER).id.as_deref(), Some(LEDGER));
}

#[test]
fn details_can_be_corrected_and_the_id_stays() {
    let w = World::new();
    let id = w.added(json!({"title": "Frsot", "authors": ["Ana Vell"], "published": 2019}));
    let c = w.edit(json!({"id": id, "title": "Frost", "published": null, "kind": "essay"}));
    assert_eq!(
        (c.status, c.id.as_deref(), c.title.as_deref()),
        ("changed", Some(id.as_str()), Some("Frost"))
    );
    let s = w.source(&id);
    assert_eq!(
        (s.kind.as_deref(), s.published, s.authors.len()),
        (Some("essay"), None, 1)
    );
    assert_eq!(
        w.edit(json!({"id": id, "title": "Frost"})).status,
        "unchanged"
    );
    assert_eq!(
        w.edit(json!({"id": id, "isbn": "0306406152"})).status,
        "conflict"
    );
    assert_eq!(
        w.edit(json!({"id": "44444444-2222-4333-8444-555555555555", "title": "x"}))
            .status,
        "unknown"
    );
    assert_eq!(w.edit(json!({"id": id, "title": null})).status, "error");
    assert_eq!(w.edit(json!({"title": "x"})).status, "error");
    assert!(!w.source(&id).identifiers.contains_key("isbn"));

    // One only calibre has: what is given here wins, the rest stays calibre's.
    assert_eq!(w.source(TALK).kind.as_deref(), Some("video"));
    w.edit(json!({"id": TALK, "kind": "lecture"}));
    w.sql("UPDATE books SET title = 'How Trees Speak' WHERE id = 8");
    let s = w.source(TALK);
    assert_eq!(
        (s.kind.as_deref(), s.title.as_deref()),
        (Some("lecture"), Some("How Trees Speak"))
    );
    w.edit(json!({"id": TALK, "kind": null}));
    assert_eq!(
        (w.files(), w.source(TALK).kind.as_deref()),
        (1, Some("video"))
    );
    w.sound();
}

#[test]
fn a_source_knows_the_day_it_was_first_noted() {
    let w = World::new();
    let day = |id: &str| w.source(id).created;
    let frost = w.added(json!({"title": "Frost", "created": "2022-12-25"}));
    assert_eq!(day(&frost).as_deref(), Some("2022-12-25"));
    let hedges = w.added(json!({"title": "Hedges"}));
    assert_eq!(day(&hedges).as_deref(), Some("2026-02-01"));
    assert_eq!(
        day(&w.added(json!({"title": "Bees", "created": null}))),
        None
    );
    for wrong in [
        json!("2022"),
        json!("2022-12"),
        json!("2022-02-30"),
        json!(5),
    ] {
        let line = json!({"title": "Wasps", "created": wrong});
        let c = w.add(&[line]).remove(0);
        assert!(c.error.unwrap().contains("has to be a day"), "{wrong}");
    }
    // Adding it again doesn't move the day, but it can be corrected.
    let isbn = json!({"id": frost, "isbn": "978-0-8044-2957-3"});
    w.edit(isbn);
    let again = w.add(&[json!({"title": "Frost", "isbn": "978-0-8044-2957-3"})]);
    assert_eq!(statuses(&again), ["exists"]);
    assert_eq!(day(&frost).as_deref(), Some("2022-12-25"));
    w.edit(json!({"id": hedges, "created": "2023-03-04"}));
    assert_eq!(day(&hedges).as_deref(), Some("2023-03-04"));

    // calibre's book gets one too, and the earlier day stays when they join.
    assert_eq!(day(TALK), None);
    w.edit(json!({"id": TALK, "created": "2021-01-02"}));
    assert_eq!(day(TALK).as_deref(), Some("2021-01-02"));
    w.connect(&frost, TALK).unwrap();
    assert_eq!(day(&frost).as_deref(), Some("2021-01-02"));
    w.sound();
}

#[test]
fn notes_about_a_source_that_is_only_in_calibre_show_too() {
    let w = World::new();
    w.added(json!({"title": "Frost"}));
    w.note(&format!("---\nsource: flor:source/{TALK}\n---\nA thought."));
    let period = Period::new("Africa/Johannesburg", None, None).unwrap();
    let titles = |library: Option<&std::path::Path>| -> Vec<(String, usize)> {
        let (archive, notes) = (w.path("archive"), w.path("notes"));
        let now = jiff::Timestamp::UNIX_EPOCH;
        let page = browse(&archive, Some(&notes), (library, None), &period, now).unwrap();
        let books = page.books.into_iter();
        books.map(|b| (b.book.title, b.notes.len())).collect()
    };
    // Every source is there, and one that only calibre has if calibre is asked.
    let waiting = ("Frost".to_string(), 0);
    assert_eq!(titles(None), std::slice::from_ref(&waiting));
    let all = titles(Some(&w.path("library")));
    assert!(all.contains(&waiting) && all.contains(&("How Trees Talk".to_string(), 1)));
}

#[test]
fn only_a_source_nothing_refers_to_can_be_taken_out() {
    let w = World::new();
    let id = w.added(json!({"title": "Frost"}));
    let take_out = |id: &str| remove(id, &w.path("archive"), &w.path("notes"), false);
    w.note(&format!("See [Frost](flor:source/{id})."));
    let r = take_out(&id).unwrap();
    assert_eq!((r.status, r.references.len(), w.files()), ("linked", 1, 1));
    // The page shows it with the note, though it has no highlights.
    let period = Period::new("Africa/Johannesburg", None, None).unwrap();
    let page = browse(
        &w.path("archive"),
        Some(&w.path("notes")),
        (None, None),
        &period,
        jiff::Timestamp::UNIX_EPOCH,
    );
    let page = page.unwrap();
    assert_eq!(
        (page.books[0].entries.len(), page.books[0].references.len()),
        (0, 1)
    );

    w.note("Nothing.");
    assert_eq!(take_out(&id).unwrap().status, "removed");
    assert_eq!((w.files(), take_out(&id).unwrap().status), (0, "unknown"));
    w.kindle("Zebra (Stone, Abel)");
    assert!(
        take_out(&w.inbox_id("Zebra"))
            .unwrap_err()
            .contains("highlights")
    );
}

#[test]
fn a_highlight_names_its_source_by_the_sources_own_id() {
    let w = World::new();
    w.kindle("Zebra (Stone, Abel)");
    let archive = Archive::load(&w.path("archive")).unwrap();
    let entry = archive.books[0].data.entries[0].id.clone();
    let found = Resolver::new(&w.path("archive")).unwrap().lookup(&entry);
    assert_eq!(
        Clipping::of(&entry, &found, false).book.unwrap().id,
        w.inbox_id("Zebra")
    );
}

#[test]
fn a_kind_column_has_to_exist_and_hold_one_text() {
    let w = World::new();
    let archive = Archive::load(&w.path("archive")).unwrap();
    let with = |column| Sources::of(&archive, Some(&w.path("library")), Some(column)).err();
    assert!(with("#nothing").unwrap().contains("no column"));
    assert!(with("#score").unwrap().contains("one text"));
}
