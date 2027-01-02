//! Citing whole sources: `sources` and `references`, on a made-up calibre
//! library, archive and folder of notes.

use std::fs;
use std::path::Path;

use florilegium::archive::Archive;
use florilegium::config::Config;
use florilegium::ingest::ingest_clippings;
use florilegium::references::{Kind, References, references};
use florilegium::sources::Sources;
use rusqlite::Connection;

const ORCHARD: &str = "11111111-2222-4333-8444-555555555555";
const TALK: &str = "22222222-2222-4333-8444-555555555555";
const GONE: &str = "33333333-2222-4333-8444-555555555555";

struct World {
    dir: tempfile::TempDir,
    /// The orchard book's two highlights; the first has the alias `ALIAS`.
    ids: Vec<String>,
}

const ALIAS: &str = "-OldAlias0000000000001";

impl World {
    /// calibre has the orchard book and a talk; the archive has highlights
    /// from the orchard book only.
    fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        for d in ["My Library", "archive", "notes"] {
            fs::create_dir(dir.path().join(d)).unwrap();
        }
        Connection::open(dir.path().join("My Library/metadata.db"))
            .unwrap()
            .execute_batch(&format!(
                "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, path TEXT, uuid TEXT);
                 CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
                 CREATE TABLE books_authors_link (id INTEGER PRIMARY KEY, book INTEGER, author INTEGER);
                 CREATE TABLE identifiers (id INTEGER PRIMARY KEY, book INTEGER, type TEXT, val TEXT);
                 CREATE TABLE data (id INTEGER PRIMARY KEY, book INTEGER, format TEXT, name TEXT);
                 INSERT INTO books VALUES (7, 'The Orchard Ledger', 'a', '{ORCHARD}'), (8, 'A Talk [on trees]', 'b', '{TALK}');
                 INSERT INTO authors VALUES (1, 'Mara Penn');
                 INSERT INTO books_authors_link VALUES (1, 7, 1);
                 INSERT INTO data VALUES (1, 7, 'EPUB', 'x'), (2, 8, 'MD', 'y');"
            ))
            .unwrap();
        let archive = dir.path().join("archive");
        let clip = |loc: &str, text: &str| {
            format!(
                "The Orchard Ledger (Penn, Mara)\n- Your Highlight at location {loc} | Added on Sunday, 4 January 2026 10:01:00\n\n{text}\n==========\n"
            )
        };
        let clippings = clip("10-11", "The orchard keeps two ledgers.")
            + &clip("30-31", "Pruning is a conversation with next year.");
        ingest_clippings(&clippings, &archive, &Config::default(), false).unwrap();
        let mut a = Archive::load(&archive).unwrap();
        let book = &mut a.books[0].data;
        book.book.calibre_uuid = Some(ORCHARD.into());
        book.entries[0].aliases.push(ALIAS.into());
        let ids = book.entries.iter().map(|e| e.id.clone()).collect();
        a.save(false).unwrap();
        World { dir, ids }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn note(&self, name: &str, text: &str) {
        let file = self.path("notes").join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn sources(&self) -> Sources {
        Sources::load(&self.path("My Library"), &self.path("archive")).unwrap()
    }

    fn references(&self, id: &str) -> References {
        let library = self.path("My Library");
        references(
            id,
            &self.path("notes"),
            &self.path("archive"),
            Some(&library),
            false,
        )
        .unwrap()
    }

    /// Where `id` is referred to, as `file:line`.
    fn places(&self, id: &str) -> Vec<String> {
        let found = self.references(id).references;
        found
            .iter()
            .map(|r| format!("{}:{}", r.file, r.line))
            .collect()
    }
}

#[test]
fn everything_in_calibre_is_a_source_with_or_without_highlights() {
    let w = World::new();
    let all = w.sources().all();
    let titles: Vec<_> = all.iter().map(|s| s.title.as_deref().unwrap()).collect();
    assert_eq!(titles, ["A Talk [on trees]", "The Orchard Ledger"]);
    assert_eq!((all[0].highlights, all[1].highlights), (0, 2));
    assert_eq!(all[1].authors, ["Mara Penn"]);
    assert_eq!(all[1].formats, ["EPUB"]);
    assert_eq!(
        all[1].open.as_deref(),
        Some("calibre://show-book/My_Library/7")
    );
    assert_eq!(
        all[0].line(),
        format!("{TALK}\tA Talk [on trees]\t\t[A Talk \\[on trees\\]](flor:source/{TALK})\t\t")
    );
}

#[test]
fn a_source_that_left_calibre_resolves_from_the_archive() {
    let w = World::new();
    let mut a = Archive::load(&w.path("archive")).unwrap();
    a.books[0].data.book.calibre_uuid = Some(GONE.into());
    a.save(false).unwrap();
    let s = w.sources().lookup(&GONE.to_uppercase());
    assert_eq!((s.status, s.highlights), ("found", 2));
    assert_eq!(s.title.as_deref(), Some("The Orchard Ledger"));
    assert_eq!(s.open, None);

    let s = w.sources().lookup("44444444-2222-4333-8444-555555555555");
    assert_eq!((s.status, s.id, s.link), ("unknown", None, None));
}

#[test]
fn a_source_is_referred_to_by_links_and_by_its_highlights() {
    let w = World::new();
    let (one, two) = (&w.ids[0], &w.ids[1]);
    w.note(
        "journal/day.md",
        &format!(
            "Similar to [The Orchard Ledger](flor:source/{ORCHARD}).\n\nThis stuck with me:\n\n```flor\n{ALIAS} The Orchard Ledger\n{two} The Orchard Ledger\n```\n\nStill true.\n"
        ),
    );
    w.note("a.md", &format!("Only [a talk](flor:source/{TALK}).\n"));

    let r = w.references(ORCHARD);
    assert_eq!((r.kind, r.status, r.count), (Kind::Source, "found", 3));
    assert_eq!(r.title.as_deref(), Some("The Orchard Ledger"));
    assert_eq!(
        w.places(ORCHARD),
        ["journal/day.md:1", "journal/day.md:6", "journal/day.md:7"]
    );
    assert_eq!(r.references[0].kind, Kind::Source);
    assert_eq!(r.references[0].id, ORCHARD);
    assert_eq!(r.references[0].before, None);
    let cited = &r.references[1];
    assert_eq!((cited.kind, cited.id.as_str()), (Kind::Highlight, ALIAS));
    assert_eq!(cited.text, format!("{ALIAS} The Orchard Ledger"));
    assert_eq!(cited.before.as_deref(), Some("This stuck with me:"));
    assert_eq!(cited.after.as_deref(), Some("Still true."));

    // One highlight, by its ID or an alias, whichever the note has.
    assert_eq!(w.places(one), ["journal/day.md:6"]);
    assert_eq!(w.places(ALIAS), ["journal/day.md:6"]);
    assert_eq!(w.places(two), ["journal/day.md:7"]);
    // A source without highlights.
    assert_eq!(w.places(TALK), ["a.md:1"]);
}

#[test]
fn only_what_a_reader_sees_as_a_reference_counts() {
    let w = World::new();
    let id = &w.ids[0];
    let link = format!("[x](flor:source/{ORCHARD})");
    w.note(
        "a.md",
        &[
            "---",
            &format!("source: \"{link}\""),
            "---",
            &format!("`{link}` shows the form"),
            &format!("`code` then {link}, ``a ` b`` {link}"),
            "````",
            "```flor",
            id,
            "```",
            &link,
            "````",
            &format!("{id} on its own"),
            &format!("[x](flor:source/{ORCHARD}0)"),
            "> [!quote]",
            "> ```flor",
            &format!("> {id} The Orchard Ledger"),
            &link,
            "- ~~~flor",
            &format!("  {id}"),
            "  ~~~",
            &link.to_uppercase().replace("FLOR:SOURCE", "flor:source"),
        ]
        .join("\r\n"),
    );
    assert_eq!(
        w.places(ORCHARD),
        [
            "a.md:2", "a.md:5", "a.md:16", "a.md:17", "a.md:19", "a.md:21"
        ]
    );
}

#[test]
fn hidden_folders_and_other_files_are_not_notes() {
    let w = World::new();
    let link = format!("flor:source/{ORCHARD}");
    for name in [".trash/a.md", "b.txt", "sub/c.MD", "d.markdown"] {
        w.note(name, &link);
    }
    // A folder that links back to its parent is read once.
    #[cfg(unix)]
    std::os::unix::fs::symlink(w.path("notes"), w.path("notes/sub/loop")).unwrap();
    assert_eq!(w.places(ORCHARD), ["d.markdown:1", "sub/c.MD:1"]);
}

#[test]
fn an_unknown_id_is_still_searched_for() {
    let w = World::new();
    w.note("a.md", &format!("[Gone](flor:source/{GONE})\n"));
    let r = w.references(GONE);
    assert_eq!((r.status, r.title, r.count), ("unknown", None, 1));

    let err = |id: &str, notes: &Path| {
        references(id, notes, &w.path("archive"), None, false).unwrap_err()
    };
    assert!(err("The Orchard Ledger", &w.path("notes")).contains("neither"));
    assert!(err(GONE, &w.path("nowhere")).contains("nowhere"));
}
