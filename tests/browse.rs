//! The page to read highlights in: its order, its citations and its file.

use std::fs;
use std::path::Path;

use florilegium::browse::{Browse, browse, page, write};
use florilegium::period::Period;
use serde_json::{Value, json};

const ORCHARD: &str = "11111111-2222-4333-8444-555555555555";

fn id(n: u32) -> String {
    format!("Entry{n:017}")
}

/// An entry with the given place, e.g. `{"epub": [2, "/2/4/1:0"], "location": 30}`.
fn entry(n: u32, text: &str, place: Value) -> Value {
    let calibre = match &place["epub"] {
        Value::Null => json!({}),
        at => json!({"EPUB": {"match": "exact", "spine_index": at[0], "start_cfi": at[1]}}),
    };
    let range = |v: &Value| {
        if v.is_null() {
            json!(null)
        } else {
            json!([v, v])
        }
    };
    let kindle = match (&place["location"], &place["page"]) {
        (Value::Null, Value::Null) => json!(null),
        (l, p) => json!({"location": range(l), "page": range(p), "raw_added_on": ""}),
    };
    json!({"id": id(n), "aliases": [format!("Alias{n:017}")], "type": "highlight", "text": text, "note": null,
        "created": format!("2026-01-{n:02}T23:30:00.000Z"), "deleted": false, "sources": ["kindle"],
        "kindle": kindle, "calibre": calibre})
}

fn archive(dir: &Path, entries: Vec<Value>) {
    let book = json!({"title": "The Orchard Ledger", "short_title": "Orchard", "authors": ["Mara Penn"],
        "kindle_titles": [], "calibre_uuid": ORCHARD});
    let file = json!({"schema_version": 2, "book": book, "entries": entries});
    fs::write(dir.join("orchard.json"), file.to_string()).unwrap();
}

fn made(archive: &Path, notes: Option<&Path>) -> Browse {
    let period = Period::new("Africa/Johannesburg", None, None).unwrap();
    browse(
        archive,
        notes,
        (None, None),
        &period,
        "2026-02-01T10:00:00Z".parse().unwrap(),
    )
    .unwrap()
}

fn texts(b: &Browse) -> Vec<(&str, bool)> {
    let entries = b.books.iter().flat_map(|b| &b.entries);
    entries
        .map(|e| (e.text.as_deref().unwrap(), e.placed))
        .collect()
}

#[test]
fn entries_are_in_the_order_of_the_book_whatever_says_where_they_are() {
    let dir = tempfile::tempdir().unwrap();
    archive(
        dir.path(),
        vec![
            entry(1, "last", json!({"epub": [3, "/2/2/1:0"], "location": 50})),
            entry(
                2,
                "tenth step",
                json!({"epub": [2, "/2/10/1:0"], "page": 9}),
            ),
            entry(
                3,
                "first",
                json!({"epub": [2, "/2/4[x9]/1:7"], "location": 10}),
            ),
            entry(4, "before all", json!({"location": 2})),
            entry(5, "after first", json!({"location": 12})),
            entry(6, "then this", json!({"location": 13})),
            entry(7, "by page", json!({"page": 11})),
            entry(8, "nowhere", json!({})),
            entry(9, "sixth step", json!({"epub": [2, "/2/6/1:0"]})),
            entry(10, "very last", json!({"epub": [3, "/2/2/1:5"]})),
        ],
    );
    assert_eq!(
        texts(&made(dir.path(), None)),
        [
            ("before all", true),
            ("first", true),
            ("after first", true),
            ("then this", true),
            ("sixth step", true),
            ("tenth step", true),
            ("by page", true),
            ("last", true),
            ("very last", true),
            ("nowhere", false),
        ]
    );
}

#[test]
fn a_place_that_cannot_be_compared_with_the_others_is_not_guessed() {
    let dir = tempfile::tempdir().unwrap();
    archive(
        dir.path(),
        vec![
            entry(1, "b", json!({"epub": [2, "/2/4/1:0"]})),
            entry(2, "a", json!({"epub": [1, "/2/4/1:0"]})),
            entry(3, "page only", json!({"page": 3})),
        ],
    );
    assert_eq!(
        texts(&made(dir.path(), None)),
        [("a", true), ("b", true), ("page only", false)]
    );
}

#[test]
fn every_citation_is_found_in_one_pass() {
    let dir = tempfile::tempdir().unwrap();
    let notes = tempfile::tempdir().unwrap();
    let mut deleted = entry(3, "gone", json!({}));
    deleted["deleted"] = json!(true);
    archive(
        dir.path(),
        vec![
            entry(1, "one", json!({})),
            entry(2, "two", json!({})),
            deleted,
        ],
    );
    let note = format!(
        "Before.\n\n```flor\n{} Orchard\nAlias{:017} Orchard\n{} Orchard\n```\n\nSee [Orchard](flor:source/{}) twice: [it](flor:source/{ORCHARD}).\n\n`flor:source/{ORCHARD}`\n\n```text\n{}\n```\n",
        id(1),
        2,
        id(3),
        ORCHARD.to_uppercase(),
        id(1)
    );
    fs::write(notes.path().join("Note.md"), note).unwrap();

    let b = made(dir.path(), Some(notes.path()));
    let book = &b.books[0];
    let cited: Vec<_> = book
        .entries
        .iter()
        .map(|e| (e.text.as_deref().unwrap(), e.references.len()))
        .collect();
    assert_eq!(cited, [("one", 1), ("two", 1)]);
    let r = &book.entries[1].references[0];
    assert_eq!(
        (r.file.as_str(), r.line, r.before.as_deref()),
        ("Note.md", 5, Some("Before."))
    );
    assert!(r.after.as_deref().unwrap().starts_with("See ["));
    assert_eq!(
        book.references.iter().map(|r| r.line).collect::<Vec<_>>(),
        [9]
    );
    assert_eq!(book.entries[0].citation, format!("{} Orchard", id(1)));
    // The day is the archive's, not UTC's.
    assert_eq!(book.entries[0].day.as_deref(), Some("2026-01-02"));
    assert!(!b.notes.as_ref().unwrap().obsidian);
    fs::create_dir(notes.path().join(".obsidian")).unwrap();
    assert!(made(dir.path(), Some(notes.path())).notes.unwrap().obsidian);
}

#[test]
fn a_note_with_the_source_in_its_front_matter_is_about_that_source() {
    let dir = tempfile::tempdir().unwrap();
    let notes = tempfile::tempdir().unwrap();
    archive(dir.path(), vec![entry(1, "one", json!({}))]);
    let note = |name: &str, front: &str, text: &str| {
        fs::write(
            notes.path().join(name),
            format!("---\n{front}\n---\n\n{text}\n"),
        )
        .unwrap();
    };
    let source = format!("source: flor:source/{ORCHARD}");
    for (name, pos) in [
        ("End", "Conclusion 12min"),
        ("Late", "Chapter 10"),
        ("Hour", "ch 3b, 1h5"),
        ("Half", "Chp3b: ~30min"),
        ("Third", "\"Chp 3\""),
        ("Nowhere 10", ""),
        ("Nowhere 9", ""),
    ] {
        note(&format!("{name}.md"), &format!("{source}\npos: {pos}"), "");
    }
    note(
        "First.md",
        &format!(
            "tags:\n  - a\nsource:\n  - '[Orchard](flor:source/{})'\npos: chp 1",
            ORCHARD.to_uppercase()
        ),
        "# Mine\n\nA thought.",
    );
    // These only mention it.
    note("Related.md", &format!("related: flor:source/{ORCHARD}"), "");
    note("Linked.md", "source: a talk", &source);

    let b = made(dir.path(), Some(notes.path()));
    let about = &b.books[0].notes;
    let names: Vec<_> = about.iter().map(|n| n.file.as_str()).collect();
    assert_eq!(
        names,
        [
            "First.md",
            "Third.md",
            "Half.md",
            "Hour.md",
            "Late.md",
            "Nowhere 9.md",
            "Nowhere 10.md",
            "End.md"
        ]
    );
    assert_eq!(about[0].text, "# Mine\n\nA thought.");
    assert_eq!(about[1].pos.as_deref(), Some("Chp 3"));
    assert_eq!(about[5].pos, None);
    assert_eq!(b.books[0].references.len(), 10);
}

#[test]
fn text_from_a_book_cannot_break_out_of_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let text = "{{data}} </script><script>alert(1)</script> <!-- {{script}}";
    archive(dir.path(), vec![entry(1, text, json!({}))]);
    let html = page(&made(dir.path(), None));
    assert!(!html.contains("<script>alert"));
    let data = html
        .split(r#"id="data">"#)
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap();
    let data: Value = serde_json::from_str(data).unwrap();
    assert_eq!(data["books"][0]["entries"][0]["text"], text);
    // Nothing is loaded from anywhere.
    assert!(
        html.contains("default-src 'none'") && !html.contains("src=") && !html.contains("http://")
    );
}

#[test]
fn only_a_page_made_earlier_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    archive(dir.path(), vec![entry(1, "one", json!({}))]);
    let html = page(&made(dir.path(), None));
    let out = dir.path().join("new folder/page.html");
    write(&out, &html).unwrap();
    write(&out, &html).unwrap();
    assert_eq!(fs::read_to_string(&out).unwrap(), html);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&out).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let other = dir.path().join("orchard.json");
    let before = fs::read(&other).unwrap();
    assert!(write(&other, &html).is_err());
    assert_eq!(fs::read(&other).unwrap(), before);
}

#[test]
fn an_author_has_their_sources_and_the_notes_about_them() {
    let dir = tempfile::tempdir().unwrap();
    let notes = tempfile::tempdir().unwrap();
    let (mara, old) = (
        "33333333-2222-4333-8444-555555555555",
        "44444444-2222-4333-8444-555555555555",
    );
    archive(dir.path(), vec![entry(1, "one", json!({}))]);
    let author = json!({"id": mara, "name": "Mara J. Penn", "other_names": ["Mara Penn"], "aliases": [old], "kind": "person"});
    let file = json!({"schema_version": 1, "authors": [author]});
    fs::write(dir.path().join("authors.json"), file.to_string()).unwrap();
    for (name, text) in [
        (
            "Mara.md",
            format!("---\nabout: \"[Mara](flor:author/{old})\"\n---\nKeeps bees."),
        ),
        // Says who made it, so it isn't about them.
        (
            "Talk.md",
            format!("---\nauthors:\n  - \"[Mara](flor:author/{mara})\"\n---\nOn trees."),
        ),
    ] {
        fs::write(notes.path().join(name), text).unwrap();
    }
    let b = made(dir.path(), Some(notes.path()));
    assert_eq!(b.books[0].author_ids, [Some(mara.to_string())]);
    assert_eq!(b.authors.len(), 1);
    let a = &b.authors[0];
    assert_eq!((a.id.as_str(), a.name.as_str()), (mara, "Mara J. Penn"));
    let about: Vec<&str> = a.notes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(about, ["Keeps bees."]);
    let linked: Vec<&str> = a.references.iter().map(|r| r.file.as_str()).collect();
    assert_eq!(linked, ["Mara.md", "Talk.md"]);
}
