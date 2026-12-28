use std::path::Path;
use std::process::{Command, Output};

use florilegium::archive::Archive;
use florilegium::config::Config;
use florilegium::highlights::{Highlights, highlights};
use florilegium::ingest::ingest_clippings;
use florilegium::period::{Period, parse_day};
use florilegium::stats::{Day, Stats, stats};

fn clip(kind: &str, loc: &str, date: &str, text: &str) -> String {
    format!(
        "The Orchard Ledger (Penn, Mara)\n- Your {kind} at location {loc} | Added on {date}\n\n{text}\n==========\n"
    )
}

/// Two highlights late on the 4th (one noted), one on the 6th, one undated,
/// one orphan note and one tombstone. The highlight on the 6th is in a second
/// book.
fn archive(dir: &Path) {
    let clippings = [
        clip(
            "Highlight",
            "10-11",
            "Sunday, 4 January 2026 00:30:00",
            "The orchard keeps two ledgers.",
        ),
        clip(
            "Note",
            "11",
            "Sunday, 4 January 2026 00:31:00",
            "Ledger metaphor.",
        ),
        clip(
            "Highlight",
            "30-31",
            "Sunday, 4 January 2026 23:50:00",
            "Pruning is a conversation with next year.",
        ),
        clip(
            "Highlight",
            "50-51",
            "Tuesday, 6 January 2026 09:00:00",
            "Frost reads the ledger first.",
        )
        .replace(
            "The Orchard Ledger (Penn, Mara)",
            "Zebra Field Notes (Stone, Abel)",
        ),
        clip(
            "Highlight",
            "70-71",
            "some day",
            "Windfalls are counted twice.",
        ),
        clip(
            "Highlight",
            "90-91",
            "Friday, 9 January 2026 09:00:00",
            "Struck from the record.",
        ),
        clip(
            "Note",
            "999",
            "Saturday, 10 January 2026 09:00:00",
            "An orphan thought.",
        ),
    ]
    .concat();
    ingest_clippings(&clippings, dir, &Config::default(), false).unwrap();
    let mut a = Archive::load(dir).unwrap();
    for e in a.books.iter_mut().flat_map(|b| &mut b.data.entries) {
        e.deleted = e.text.as_deref().is_some_and(|t| t.starts_with("Struck"));
    }
    a.save(false).unwrap();
}

fn day(day: &str, highlights: usize, with_note: usize) -> Day {
    Day {
        day: day.into(),
        highlights,
        with_note,
    }
}

fn count(dir: &Path, timezone: &str) -> Result<Stats, String> {
    stats(dir, &Period::new(timezone, None, None)?)
}

fn period(since: &str, until: &str) -> Period {
    let day = |d: &str| (!d.is_empty()).then(|| parse_day(d).unwrap());
    Period::new("Africa/Johannesburg", day(since), day(until)).unwrap()
}

fn texts(h: &Highlights) -> Vec<&str> {
    let all = h.books.iter().flat_map(|b| &b.highlights);
    all.map(|e| e.text.as_deref().unwrap()).collect()
}

fn flor(dir: &Path, args: &[&str]) -> Output {
    run(dir, "stats", args)
}

fn run(dir: &Path, command: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flor"))
        .arg(command)
        .args(args)
        .env("FLOR_ARCHIVE", dir)
        .output()
        .unwrap()
}

#[test]
fn counts_highlights_by_local_day() {
    let dir = tempfile::tempdir().unwrap();
    archive(dir.path());
    let s = count(dir.path(), "Africa/Johannesburg").unwrap().total;
    // 00:30 local is the previous day in UTC, and still counts on the 4th.
    assert_eq!(
        s.days.unwrap(),
        [day("2026-01-04", 2, 1), day("2026-01-06", 1, 0)]
    );
    assert_eq!((s.highlights, s.with_note), (4, 1));
    assert_eq!((s.undated, s.orphan_notes), (1, 1));
    // Neither the tombstone nor the orphan note is the newest highlight.
    assert_eq!(s.newest.as_deref(), Some("2026-01-06T07:00:00.000Z"));
    assert_eq!(s.newest_day.as_deref(), Some("2026-01-06"));

    let utc = count(dir.path(), "UTC").unwrap();
    assert_eq!(utc.total.days.unwrap()[0], day("2026-01-03", 1, 1));
}

#[test]
fn every_book_has_its_own_figures() {
    let dir = tempfile::tempdir().unwrap();
    archive(dir.path());
    let s = count(dir.path(), "Africa/Johannesburg").unwrap();
    let books = s.books;
    let titles: Vec<&str> = books.iter().map(|b| b.book.title.as_str()).collect();
    assert_eq!(titles, ["The Orchard Ledger", "Zebra Field Notes"]);
    let (orchard, zebra) = (&books[0].figures, &books[1].figures);
    assert_eq!((orchard.highlights, orchard.with_note), (3, 1));
    assert_eq!((orchard.undated, orchard.orphan_notes), (1, 1));
    assert_eq!(orchard.newest_day.as_deref(), Some("2026-01-04"));
    assert_eq!(orchard.days.clone().unwrap(), [day("2026-01-04", 2, 1)]);
    assert_eq!((zebra.highlights, zebra.with_note), (1, 0));
    assert_eq!(zebra.days.clone().unwrap(), [day("2026-01-06", 1, 0)]);

    let out = flor(dir.path(), &["--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["highlights"], 4);
    assert_eq!(v["books"][1]["title"], "Zebra Field Notes");
    assert_eq!(v["books"][1]["days"][0]["day"], "2026-01-06");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("ledgers"), "highlight text leaked: {text}");
}

#[test]
fn a_missing_empty_or_broken_archive_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(count(&dir.path().join("nowhere"), "UTC").is_err());
    let e = count(dir.path(), "UTC").unwrap_err();
    assert!(e.contains("no book files"), "{e}");
    archive(dir.path());
    assert!(count(dir.path(), "Mars/Olympus").is_err());

    let mut a = Archive::load(dir.path()).unwrap();
    a.books[0].data.entries[0].created = Some("yesterday".into());
    a.save(false).unwrap();
    assert!(count(dir.path(), "UTC").is_err());
    std::fs::write(dir.path().join("broken.json"), "{").unwrap();
    assert!(count(dir.path(), "UTC").is_err());
}

#[test]
fn the_command_uses_the_archives_timezone_and_prints_no_highlight_text() {
    let dir = tempfile::tempdir().unwrap();
    archive(dir.path());
    std::fs::write(
        dir.path().join("config.toml"),
        "[kindle]\ntimezone = \"UTC\"\n",
    )
    .unwrap();
    let out = flor(dir.path(), &["--json"]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["timezone"], "UTC");
    assert_eq!(v["days"][0]["day"], "2026-01-03");

    for args in [&["--json"][..], &[]] {
        let text = String::from_utf8(flor(dir.path(), args).stdout).unwrap();
        for private in ["two ledgers", "Ledger metaphor", "orphan thought"] {
            assert!(!text.contains(private), "{private} leaked: {text}");
        }
    }

    let empty = tempfile::tempdir().unwrap();
    let out = flor(empty.path(), &["--json"]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}

#[test]
fn a_range_lists_exactly_what_it_counts() {
    let dir = tempfile::tempdir().unwrap();
    archive(dir.path());
    // Both ends are included; an undated highlight is only in the open range.
    for (since, until, expected) in [
        ("", "", 4),
        ("2026-01-04", "2026-01-04", 2),
        ("2026-01-04", "2026-01-06", 3),
        ("2026-01-05", "", 1),
        ("", "2026-01-05", 2),
        ("2026-01-07", "2026-01-31", 0),
    ] {
        let p = period(since, until);
        let s = stats(dir.path(), &p).unwrap();
        assert_eq!(s.total.highlights, expected, "{since}..{until}");
        assert_eq!(
            s.total.undated,
            usize::from(since.is_empty() && until.is_empty())
        );
        let all = highlights(dir.path(), &p, &[], false).unwrap();
        assert_eq!(all.count, expected, "{since}..{until}");
        assert_eq!(texts(&all).len(), expected);
        let noted = highlights(dir.path(), &p, &[], true).unwrap();
        assert_eq!(noted.count, s.total.with_note, "{since}..{until}");
        for b in &s.books {
            let one =
                highlights(dir.path(), &p, std::slice::from_ref(&b.book.file), false).unwrap();
            assert_eq!(one.count, b.figures.highlights);
            assert_eq!(one.books[0].book, b.book);
        }
    }
    let january = stats(dir.path(), &period("2026-01-05", "")).unwrap();
    assert_eq!(january.total.orphan_notes, 1);
    let early = stats(dir.path(), &period("", "2026-01-05")).unwrap();
    assert_eq!(early.total.orphan_notes, 0);
}

#[test]
fn highlights_can_be_picked_by_book_and_note() {
    let dir = tempfile::tempdir().unwrap();
    archive(dir.path());
    let mut a = Archive::load(dir.path()).unwrap();
    for b in &mut a.books {
        if b.data.book.title.starts_with("Zebra") {
            b.data.book.calibre_uuid = Some("uuid-zebra".into());
        }
    }
    a.save(false).unwrap();
    let pick = |books: &[&str], noted| {
        let books: Vec<String> = books.iter().map(|b| b.to_string()).collect();
        highlights(dir.path(), &period("", ""), &books, noted)
    };
    let frost = "Frost reads the ledger first.";
    assert_eq!(texts(&pick(&["uuid-zebra"], false).unwrap()), [frost]);
    assert_eq!(
        texts(&pick(&["zebra field notes"], false).unwrap()),
        [frost]
    );
    let both = pick(&["Zebra Field Notes", "The Orchard Ledger"], false).unwrap();
    assert_eq!(
        texts(&both),
        [
            "The orchard keeps two ledgers.",
            "Pruning is a conversation with next year.",
            "Windfalls are counted twice.",
            frost
        ]
    );
    let noted = pick(&[], true).unwrap();
    assert_eq!(noted.books.len(), 1);
    let h = &noted.books[0].highlights[0];
    assert_eq!(h.note.as_deref(), Some("Ledger metaphor."));
    assert_eq!(h.day.as_deref(), Some("2026-01-04"));
    assert!(pick(&["No Such Book"], false).is_err());
}

#[test]
fn ranges_and_highlights_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    archive(dir.path());
    let january = ["--since", "2026-01-05", "--until", "2026-01-31", "--json"];
    let json = |out: Output| -> serde_json::Value { serde_json::from_slice(&out.stdout).unwrap() };

    let s = json(flor(dir.path(), &[&january[..], &["--no-days"]].concat()));
    assert_eq!(
        (&s["since"], &s["until"]),
        (&"2026-01-05".into(), &"2026-01-31".into())
    );
    assert!(s["days"].is_null() && s["books"][0]["days"].is_null());
    let file = s["books"][0]["file"].as_str().unwrap();

    let h = json(run(
        dir.path(),
        "highlights",
        &[&january[..], &["--book", file]].concat(),
    ));
    assert_eq!((&h["version"], &h["count"]), (&1.into(), &1.into()));
    let first = &h["books"][0]["highlights"][0];
    assert_eq!(first["text"], "Frost reads the ledger first.");
    let id = first["id"].as_str().unwrap();
    let r = json(run(dir.path(), "resolve", &[id, "--json"]));
    assert_eq!(r["status"], "found");

    let empty = tempfile::tempdir().unwrap();
    for (dir, args) in [
        (empty.path(), &[][..]),
        (
            dir.path(),
            &["--since", "2026-02-01", "--until", "2026-01-01"][..],
        ),
        (dir.path(), &["--since", "June"][..]),
        (dir.path(), &["--since", "2026-02-30"][..]),
    ] {
        for command in ["stats", "highlights"] {
            let out = run(dir, command, args);
            assert!(!out.status.success() && out.stdout.is_empty(), "{args:?}");
        }
    }
}
