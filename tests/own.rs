//! What is written in the archive itself: notes that imports leave alone, and
//! quotes no reader recorded.

mod common;

use std::fs;
use std::path::PathBuf;

use common::epub;
use florilegium::add::{Added, add};
use florilegium::archive::{Archive, Entry};
use florilegium::check::check;
use florilegium::config::Config;
use florilegium::derive::{DeriveConfig, derive_calibre};
use florilegium::ingest::{ingest_calibre, ingest_clippings};
use florilegium::note::{Change, NoteReport, note};
use rusqlite::Connection;
use serde_json::{Value, json};

const ORCHARD: &str = "11111111-0000-4000-8000-000000000007";
const TALK: &str = "11111111-0000-4000-8000-000000000009";
const SCAN: &str = "11111111-0000-4000-8000-000000000010";
const NOWHERE: &str = "11111111-0000-4000-8000-000000000099";

struct World(tempfile::TempDir);

impl World {
    /// calibre has the Orchard Ledger as an EPUB and a talk in Markdown; the
    /// archive is empty.
    fn new() -> World {
        let w = World(tempfile::tempdir().unwrap());
        fs::create_dir_all(w.library().join("orchard")).unwrap();
        fs::create_dir(w.archive()).unwrap();
        w.db().execute_batch(&format!(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, path TEXT, uuid TEXT);
             CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE books_authors_link (id INTEGER PRIMARY KEY, book INTEGER, author INTEGER);
             CREATE TABLE identifiers (id INTEGER PRIMARY KEY, book INTEGER, type TEXT, val TEXT);
             CREATE TABLE data (id INTEGER PRIMARY KEY, book INTEGER, format TEXT, name TEXT);
             CREATE TABLE annotations (id INTEGER PRIMARY KEY, book INTEGER, format TEXT, user_type TEXT, user TEXT,
                 timestamp REAL, annot_id TEXT, annot_type TEXT, annot_data TEXT, searchable_text TEXT);
             INSERT INTO books VALUES (7, 'The Orchard Ledger', 'orchard', '{ORCHARD}'), (9, 'A Talk on Trees', 'talk', '{TALK}');
             INSERT INTO authors VALUES (1, 'Mara Penn');
             INSERT INTO books_authors_link VALUES (1, 7, 1);
             INSERT INTO data VALUES (1, 7, 'EPUB', 'book'), (2, 9, 'MD', 'talk');"
        ))
        .unwrap();
        w.index(
            9,
            "MD",
            "Trees talk slowly.\nNobody\nlistens. They wait\u{2014}as trees do.",
        );
        epub(
            &w.library().join("orchard/book.epub"),
            &[
                "<p>The orchard keeps two ledgers.</p><p>Early on, she wrote: Echo of the hills. Then rain came.</p>",
                "<p>Frost settles first in the low corners.</p><p>In short: Echo of the hills. That was all.</p>",
            ],
        );
        w
    }

    /// Give calibre's full-text index this text for a book's format.
    fn index(&self, book: i64, format: &str, text: &str) {
        let db = Connection::open(self.library().join("full-text-search.db")).unwrap();
        db.execute_batch("CREATE TABLE IF NOT EXISTS books_text (book INTEGER, format TEXT, searchable_text TEXT)")
            .unwrap();
        db.execute(
            "INSERT INTO books_text VALUES (?1, ?2, ?3)",
            rusqlite::params![book, format, text],
        )
        .unwrap();
    }

    fn library(&self) -> PathBuf {
        self.0.path().join("library")
    }

    fn archive(&self) -> PathBuf {
        self.0.path().join("archive")
    }

    fn db(&self) -> Connection {
        Connection::open(self.library().join("metadata.db")).unwrap()
    }

    fn add_all(&self, quotes: &[Value], dry_run: bool) -> Vec<Added> {
        let input: String = quotes.iter().map(|q| format!("{q}\n")).collect();
        add(
            &input,
            &self.archive(),
            Some(&self.library()),
            &Config::default(),
            dry_run,
        )
        .unwrap()
        .quotes
    }

    fn add(&self, quote: Value) -> Added {
        self.add_all(&[quote], false).remove(0)
    }

    fn note(&self, id: &str, change: Change) -> NoteReport {
        note(&self.archive(), id, Some(&change), false).unwrap()
    }

    fn entries(&self) -> Vec<Entry> {
        let books = Archive::load(&self.archive()).unwrap().books;
        books.into_iter().flat_map(|b| b.data.entries).collect()
    }

    fn entry(&self, id: &str) -> Entry {
        self.entries().into_iter().find(|e| e.id == id).unwrap()
    }

    /// Every file's content, to see that nothing changed.
    fn bytes(&self) -> Vec<Vec<u8>> {
        let mut files: Vec<_> = fs::read_dir(self.archive())
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        files.sort();
        files.iter().map(|f| fs::read(f).unwrap()).collect()
    }

    /// Import a Kindle highlight with this note; gives the warnings.
    fn kindle(&self, note: Option<&str>) -> Vec<String> {
        let clip = |kind: &str, loc: &str, text: &str| {
            format!(
                "The Orchard Ledger (Penn, Mara)\n- Your {kind} at location {loc} | Added on Sunday, 4 January 2026 10:01:00\n\n{text}\n==========\n"
            )
        };
        let mut input = clip("Highlight", "10-11", "The orchard keeps two ledgers.");
        if let Some(n) = note {
            input += &clip("Note", "11", n);
        }
        ingest_clippings(&input, &self.archive(), &Config::default(), false)
            .unwrap()
            .warnings
    }

    /// Import a calibre highlight with this note; gives the warnings.
    fn calibre(&self, id: &str, note: Option<&str>) -> Vec<String> {
        let mut data = json!({"type": "highlight", "uuid": id, "timestamp": "2026-04-12T03:43:39.157Z",
            "start_cfi": "/2/4/2/1:0", "end_cfi": "/2/4/2/1:30", "highlighted_text": "The orchard keeps two ledgers.",
            "spine_name": "OEBPS/ch0.xhtml", "spine_index": 0});
        if let Some(n) = note {
            data["notes"] = json!(n);
        }
        let db = self.db();
        db.execute("DELETE FROM annotations", []).unwrap();
        db.execute(
            "INSERT INTO annotations (book, format, user_type, user, timestamp, annot_id, annot_type, annot_data, searchable_text)
             VALUES (7, 'EPUB', 'local', 'viewer', 0, ?1, 'highlight', ?2, '')",
            [id, &data.to_string()],
        )
        .unwrap();
        ingest_calibre(&self.library(), &self.archive(), &[], false)
            .unwrap()
            .warnings
    }
}

fn quote(text: &str) -> Value {
    json!({"source": ORCHARD, "text": text, "date": "2021-03-04"})
}

#[test]
fn a_note_written_in_the_archive_survives_every_import() {
    let w = World::new();
    w.kindle(None);
    let id = w.entries()[0].id.clone();
    assert_eq!(w.note(&id, Change::Add("Mine.".into())).status, "added");
    let written = w.bytes();
    assert!(w.kindle(None).is_empty());
    assert_eq!(w.bytes(), written, "importing again changes nothing");

    // The Kindle's copy gets a note later: ours stays, and we hear of it once.
    let warnings = w.kindle(Some("From the Kindle."));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("From the Kindle.") && warnings[0].contains("Mine."));
    assert!(w.kindle(Some("From the Kindle.")).is_empty());
    assert_eq!(w.entry(&id).note.as_deref(), Some("Mine."));
    // And again when it changes again.
    assert_eq!(w.kindle(None).len(), 1);
    assert_eq!(w.entry(&id).note.as_deref(), Some("Mine."));
}

#[test]
fn a_note_removed_in_the_archive_stays_removed() {
    let w = World::new();
    const ID: &str = "Orchard0Highlight00001";
    w.calibre(ID, Some("Old thought."));
    let r = w.note(ID, Change::Remove);
    assert_eq!(
        (r.status, r.previous.as_deref(), r.note),
        ("removed", Some("Old thought."), None)
    );
    assert!(w.calibre(ID, Some("Old thought.")).is_empty());
    assert_eq!(w.entry(ID).note, None);
    assert_eq!(w.calibre(ID, Some("New thought.")).len(), 1);
    assert_eq!(w.entry(ID).note, None);
}

#[test]
fn notes_nobody_wrote_in_the_archive_still_follow_their_source() {
    let w = World::new();
    w.kindle(Some("First."));
    w.kindle(Some("Second."));
    let e = &w.entries()[0];
    assert_eq!((e.note.as_deref(), &e.own_note), (Some("Second."), &None));
}

#[test]
fn a_different_note_is_only_changed_by_an_explicit_choice() {
    let w = World::new();
    w.kindle(Some("First."));
    let id = w.entries()[0].id.clone();
    let before = w.bytes();
    let r = w.note(&id, Change::Add("Second.".into()));
    assert_eq!((r.status, r.note.as_deref()), ("conflict", Some("First.")));
    assert_eq!(w.bytes(), before);

    assert_eq!(
        w.note(&id, Change::Join("Second.".into())).note.as_deref(),
        Some("First.\n\nSecond.")
    );
    assert_eq!(
        w.note(&id, Change::Join("Second.".into())).status,
        "unchanged"
    );
    let r = w.note(&id, Change::Replace(" Third. ".into()));
    assert_eq!((r.status, r.note.as_deref()), ("replaced", Some("Third.")));
    assert_eq!(
        w.note(&id, Change::Add("Third.".into())).status,
        "unchanged"
    );
    assert!(check(&w.archive()).is_empty());

    assert_eq!(
        w.note("Unknown000000000000001", Change::Remove).status,
        "unknown"
    );
    assert!(note(&w.archive(), &id, Some(&Change::Add(" ".into())), false).is_err());
}

#[test]
fn an_absorbed_entry_leaves_its_own_note_behind() {
    let w = World::new();
    w.kindle(None);
    // Two entries turn out to be one: a later import knows both IDs.
    let mut a = Archive::load(&w.archive()).unwrap();
    let entries = &mut a.books[0].data.entries;
    let mut twin = entries[0].clone();
    let kindle_id = twin.id.clone();
    twin.id = "Another00000000000001x".into();
    twin.aliases = vec![kindle_id];
    twin.own_note = Some(Default::default());
    twin.note = Some("Mine.".into());
    entries.push(twin);
    a.save(false).unwrap();
    w.kindle(None);
    let e = w.entries();
    assert_eq!((e.len(), e[0].note.as_deref()), (1, Some("Mine.")));
}

#[test]
fn a_quote_added_by_hand_is_a_highlight_like_any_other() {
    let w = World::new();
    let mut q = quote("  The orchard\nkeeps two ledgers. ");
    q["note"] = json!("So true.");
    let dry = w.add_all(&[q.clone()], true);
    assert!(w.entries().is_empty(), "a dry run writes nothing");
    let r = w.add(q.clone());
    assert_eq!(r, dry[0], "and says what will happen, ID included");
    assert_eq!(
        (r.status, r.note, r.title.as_deref()),
        ("created", Some("added"), Some("The Orchard Ledger"))
    );
    let place = r.place.unwrap();
    assert_eq!(
        (place.matched.as_str(), place.chapter),
        ("exact", vec!["Part One".to_string(), "Chapter 1".into()])
    );

    let e = w.entry(r.id.as_deref().unwrap());
    assert_eq!(e.sources, ["hand"]);
    // Noon in the archive's time zone, on the day given.
    assert_eq!(e.created.as_deref(), Some("2021-03-04T10:00:00.000Z"));
    assert_eq!(e.hand.unwrap().date.as_deref(), Some("2021-03-04"));
    assert!(check(&w.archive()).is_empty());

    // Adding it again gives the same ID and changes nothing.
    let before = w.bytes();
    let again = w.add(q);
    assert_eq!(
        (again.status, again.note, &again.id),
        ("exists", Some("unchanged"), &r.id)
    );
    assert_eq!(w.bytes(), before);
}

#[test]
fn a_passage_the_archive_has_keeps_its_id() {
    let w = World::new();
    w.kindle(Some("From the Kindle."));
    let id = w.entries()[0].id.clone();
    // The Kindle's book isn't linked to calibre yet, but is the same one.
    let mut q = quote("the orchard keeps two ledgers");
    q["note"] = json!("Another thought.");
    let r = w.add(q);
    assert_eq!((r.status, r.id.as_deref()), ("exists", Some(id.as_str())));
    assert_eq!(
        (r.note, r.current_note.as_deref()),
        (Some("conflict"), Some("From the Kindle."))
    );
    assert_eq!(w.entries().len(), 1);

    // Part of it is another quote, and says so.
    let mut a = Archive::load(&w.archive()).unwrap();
    a.books[0].data.book.calibre_uuid = Some(ORCHARD.into());
    a.save(false).unwrap();
    let r = w.add(quote("orchard keeps two ledgers. Early on, she wrote:"));
    assert_eq!(r.status, "created");
    assert_eq!(r.overlaps.iter().map(|o| &o.id).collect::<Vec<_>>(), [&id]);

    // One deleted in the archive isn't brought back.
    let mut a = Archive::load(&w.archive()).unwrap();
    a.books[0]
        .data
        .entries
        .iter_mut()
        .find(|e| e.id == id)
        .unwrap()
        .deleted = true;
    a.save(false).unwrap();
    assert_eq!(
        w.add(quote("The orchard keeps two ledgers.")).status,
        "deleted"
    );
}

#[test]
fn the_words_around_it_say_which_place_is_meant() {
    let w = World::new();
    let r = w.add(quote("Echo of the hills."));
    let id = r.id.unwrap();
    let place = r.place.unwrap();
    assert_eq!(
        (place.matched.as_str(), place.occurrences),
        ("ambiguous", Some(2))
    );

    // Said afterwards, for the entry that is there.
    let mut q = quote("Echo of the hills.");
    q["before"] = json!("corners. In\n short:");
    let r = w.add(q);
    assert_eq!((r.status, r.id.as_deref()), ("exists", Some(id.as_str())));
    let place = r.place.unwrap();
    assert_eq!(
        (place.matched.as_str(), place.chapter[1].as_str()),
        ("exact", "Chapter 2")
    );

    // Working places out again gives the same one.
    let before = w.bytes();
    derive_calibre(
        &w.library(),
        &w.archive(),
        &DeriveConfig::default(),
        true,
        &[],
        false,
    )
    .unwrap();
    assert_eq!(w.bytes(), before);
}

#[test]
fn a_quote_that_is_not_in_its_source_is_refused() {
    let w = World::new();
    let refused = |q: Value| {
        let r = w.add(q);
        assert_eq!((r.status, &r.id, &r.place), ("refused", &None, &None));
        assert!(w.entries().is_empty() && w.bytes().is_empty());
        (r.reason.unwrap(), r.searched, r.closest)
    };
    let epub = vec!["EPUB".to_string()];
    assert_eq!(
        refused(quote("Words that nobody ever wrote anywhere.")),
        ("not-found", epub.clone(), None)
    );
    // Nearly right isn't right, but says what the source has.
    let (reason, searched, closest) = refused(quote("Frost settles first in the lowest corners."));
    assert_eq!((reason, searched), ("not-found", epub));
    let closest = closest.unwrap();
    assert!(
        closest.starts_with("Frost settles first in the low corners."),
        "{closest}"
    );
    let from = |source: &str| json!({"source": source, "text": "Trees talk slowly.", "date": null});
    assert_eq!(refused(from(NOWHERE)).0, "no-source");
    // A book without any text, such as a scan.
    w.db()
        .execute_batch(&format!(
            "INSERT INTO books VALUES (10, 'A Scan', 'scan', '{SCAN}'); INSERT INTO data VALUES (3, 10, 'PDF', 'scan');"
        ))
        .unwrap();
    assert_eq!(refused(from(SCAN)).0, "no-text");
    w.index(10, "PDF", " \n");
    assert_eq!(refused(from(SCAN)).0, "no-text");
}

#[test]
fn any_format_calibre_has_indexed_can_be_quoted() {
    let w = World::new();
    let text = "Nobody listens. They wait-as trees do.";
    let r = w.add(json!({"source": TALK.to_uppercase(), "text": text, "date": null}));
    assert_eq!(r.status, "created");
    let place = r.place.unwrap();
    assert_eq!(
        (place.matched.as_str(), place.format.as_deref()),
        ("exact", Some("MD"))
    );
    let e = w.entry(r.id.as_deref().unwrap());
    // The source's own words, on one line.
    assert_eq!(
        e.text.as_deref(),
        Some("Nobody listens. They wait\u{2014}as trees do.")
    );
    assert_eq!(e.created, None);
    let found = e.found_in.unwrap();
    assert_eq!(
        (found.format.as_str(), found.offset, found.page),
        ("MD", Some(19), None)
    );
    assert!(check(&w.archive()).is_empty());
}

#[test]
fn a_passage_that_runs_into_the_next_chapter_is_found_in_the_indexed_text() {
    let w = World::new();
    w.index(
        7,
        "EPUB",
        "Then rain came.\n\nFrost settles first in the low corners.",
    );
    let r = w.add(quote("Then rain came. Frost settles first"));
    assert_eq!(r.status, "created");
    assert_eq!(r.place.unwrap().format.as_deref(), Some("EPUB"));
}

#[test]
fn without_calibre_only_what_the_archive_has_is_accepted() {
    let w = World::new();
    let known = quote("The orchard keeps two ledgers.");
    let id = w.add(known.clone()).id;
    let input = format!(
        "{known}\n{}",
        quote("Frost settles first in the low corners.")
    );
    let r = add(&input, &w.archive(), None, &Config::default(), false).unwrap();
    assert_eq!((r.quotes[0].status, &r.quotes[0].id), ("exists", &id));
    assert_eq!(
        (r.quotes[1].status, r.quotes[1].reason),
        ("refused", Some("no-source"))
    );
    assert_eq!(r.warnings.len(), 1);
}

/// Needs calibre installed, for its `pdftotext`: `just test-calibre`.
#[test]
#[ignore]
fn a_quote_from_a_pdf_has_its_page() {
    let w = World::new();
    fs::create_dir(w.library().join("scan")).unwrap();
    w.db()
        .execute_batch(&format!(
            "INSERT INTO books VALUES (10, 'Two Pages', 'scan', '{SCAN}'); INSERT INTO data VALUES (3, 10, 'PDF', 'two');"
        ))
        .unwrap();
    let pages = [
        "Echo of the hills. First page.",
        "Rings are honest. Echo of the hills.",
    ];
    fs::write(w.library().join("scan/two.pdf"), pdf(&pages)).unwrap();
    w.index(10, "PDF", &pages.join("\n"));
    let add = |text: &str, before: Option<&str>| {
        let r = w.add(json!({"source": SCAN, "text": text, "date": null, "before": before}));
        let p = r.place.unwrap();
        (p.matched, p.page)
    };
    assert_eq!(add("Rings are honest.", None), ("exact".into(), Some(2)));
    assert_eq!(add("Echo of the hills.", None), ("ambiguous".into(), None));
    assert_eq!(
        add("Echo of the hills.", Some("honest.")),
        ("exact".into(), Some(2))
    );
}

#[test]
fn a_quote_can_cross_a_page_of_a_pdf() {
    let w = World::new();
    w.db()
        .execute_batch(&format!(
            "INSERT INTO books VALUES (10, 'Two Pages', 'scan', '{SCAN}'); INSERT INTO data VALUES (3, 10, 'PDF', 'two');"
        ))
        .unwrap();
    let text = "A first page.\n5\n\nMost pears are picked, but some\n6\n\nfall on their own. We counted\n40\nof them.\n7\n";
    w.index(10, "PDF", text);
    let add = |text: &str| w.add(json!({"source": SCAN, "text": text, "date": null}));
    let r = add("but some fall on their own.");
    assert_eq!(r.status, "created");
    let archive = Archive::load(&w.archive()).unwrap();
    let mut entries = archive.books.iter().flat_map(|b| &b.data.entries);
    let e = entries.find(|e| Some(&e.id) == r.id.as_ref()).unwrap();
    assert_eq!(e.text.as_deref(), Some("but some fall on their own."));
    let offset = e.found_in.as_ref().unwrap().offset;
    assert_eq!(offset, text.find("but some"));
    // A number that is part of the sentence still counts.
    assert_eq!(add("We counted of them.").reason, Some("not-found"));
    assert_eq!(add("We counted 40 of them.").status, "created");
    // And so does one in a list, which looks like page numbers.
    let text = "Three rules:\n1\nPrune late.\n2\nWater early.\n3\nWait.";
    w.db()
        .execute_batch(&format!(
            "INSERT INTO books VALUES (11, 'Rules', 'rules', '{NOWHERE}'); INSERT INTO data VALUES (4, 11, 'PDF', 'r');"
        ))
        .unwrap();
    w.index(11, "PDF", text);
    let r = w.add(json!({"source": NOWHERE, "text": "Prune late. 2 Water early.", "date": null}));
    assert_eq!(r.status, "created");
}

/// A PDF with one line of text on each page.
fn pdf(pages: &[&str]) -> String {
    let kids: String = (0..pages.len())
        .map(|i| format!("{} 0 R ", 4 + 2 * i))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    for (i, text) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
            5 + 2 * i
        ));
        let stream = format!("BT /F1 12 Tf 50 700 Td ({text}) Tj ET");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
    }
    let mut out = "%PDF-1.4\n".to_string();
    let mut offsets = String::new();
    for (i, o) in objects.iter().enumerate() {
        offsets += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let (n, at) = (objects.len() + 1, out.len());
    out + &format!(
        "xref\n0 {n}\n0000000000 65535 f \n{offsets}trailer << /Size {n} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n"
    )
}

#[test]
fn a_line_that_cannot_be_used_does_not_stop_the_others() {
    let w = World::new();
    let input = [
        "nonsense".to_string(),
        json!({"source": ORCHARD, "text": "No date given."}).to_string(),
        String::new(),
        json!({"source": ORCHARD, "text": "x", "date": "4 March 2021"}).to_string(),
        json!({"source": NOWHERE, "text": "x", "date": null}).to_string(),
        json!({"source": ORCHARD, "text": " ", "date": null}).to_string(),
        json!({"source": ORCHARD, "text": "x", "date": null, "page": 3}).to_string(),
        quote("The orchard keeps two ledgers.").to_string(),
    ]
    .join("\n");
    let r = add(
        &input,
        &w.archive(),
        Some(&w.library()),
        &Config::default(),
        false,
    )
    .unwrap();
    let got: Vec<_> = r.quotes.iter().map(|q| (q.line, q.status)).collect();
    assert_eq!(
        got,
        [
            (1, "error"),
            (2, "error"),
            (4, "error"),
            (5, "refused"),
            (6, "error"),
            (7, "error"),
            (8, "created")
        ]
    );
    assert!(r.quotes[1].error.as_ref().unwrap().contains("`date`"));
    assert_eq!(w.entries().len(), 1);
}
