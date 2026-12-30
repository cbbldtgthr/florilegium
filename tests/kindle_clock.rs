use std::fs;
use std::path::Path;
use std::process::Command;

use florilegium::archive::{Archive, Entry};
use florilegium::config::Config;
use florilegium::ingest::ingest_clippings;
use florilegium::kindle::parse::{ParseConfig, parse};

fn clip(n: u32, date: &str) -> String {
    format!(
        "The Orchard Ledger (Penn, Mara)\n- Your Highlight at location {n}0-{n}1 | Added on {date}\n\nLedger entry number {n}, unlike the others.\n==========\n"
    )
}

/// The clock falls from May 2025 to March 2021 for two clippings, and is set
/// again before June 2026.
fn slow_clock() -> String {
    [
        clip(1, "Thursday, 1 May 2025 10:00:00"),
        clip(2, "Monday, 1 March 2021 04:00:00"),
        clip(3, "Tuesday, 2 March 2021 05:00:00"),
        clip(4, "Monday, 1 June 2026 10:00:00"),
    ]
    .concat()
}

const CORRECTION: &str = "[[kindle.clock_corrections]]\nsince = \"2021-03-01 04:00:00\"\nuntil = \"2021-03-02\"\nshift = \"1887d 6h\"\n";

fn config(dir: &Path, text: &str) -> Result<Config, String> {
    fs::write(dir.join("config.toml"), text).unwrap();
    Config::load(None, dir)
}

fn warnings(input: &str, config: &ParseConfig) -> Vec<(usize, String)> {
    let p = parse(input, config).unwrap();
    p.warnings
        .into_iter()
        .map(|w| (w.line, w.message))
        .collect()
}

fn entries(dir: &Path) -> Vec<Entry> {
    let a = Archive::load(dir).unwrap();
    let mut all: Vec<Entry> = a.books.into_iter().flat_map(|b| b.data.entries).collect();
    all.sort_by_key(|e| e.kindle.as_ref().unwrap().location);
    all
}

#[test]
fn dates_running_backwards_are_one_warning_with_the_bounds() {
    let w = warnings(&slow_clock(), &ParseConfig::default());
    assert_eq!(w.len(), 1, "{w:#?}");
    let (line, message) = &w[0];
    assert_eq!(*line, 6);
    for part in [
        "2 clipping(s) from here to line 11",
        "dated 2021-03-01 04:00 to 2021-03-02 05:00",
        "after one dated 2025-05-01 10:00",
        "before one dated 2026-06-01 10:00",
        "between 1522d 6h and 1917d 5h slow",
    ] {
        assert!(message.contains(part), "{part:?} not in {message}");
    }
}

#[test]
fn a_clock_still_wrong_at_the_end_and_a_second_fall_are_reported() {
    let input = [
        clip(1, "Thursday, 1 May 2025 10:00:00"),
        clip(2, "Monday, 1 March 2021 04:00:00"),
        clip(3, "Friday, 1 January 2016 04:00:00"),
    ]
    .concat();
    let w = warnings(&input, &ParseConfig::default());
    assert_eq!(w.len(), 2, "{w:#?}");
    assert!(w[0].1.contains("at least 1522d 6h slow"), "{}", w[0].1);
    assert_eq!(w[1].0, 11);
}

#[test]
fn bounds_that_contradict_each_other_are_not_given() {
    // Two months of dates cannot fit in the one day between their neighbours.
    let input = [
        clip(1, "Thursday, 1 May 2025 10:00:00"),
        clip(2, "Monday, 1 March 2021 04:00:00"),
        clip(3, "Saturday, 1 May 2021 04:00:00"),
        clip(4, "Friday, 2 May 2025 10:00:00"),
    ]
    .concat();
    let w = warnings(&input, &ParseConfig::default());
    assert_eq!(w.len(), 1, "{w:#?}");
    assert!(w[0].1.contains("at least 1522d 6h slow"), "{}", w[0].1);
}

#[test]
fn a_time_zone_change_is_not_a_wrong_clock() {
    let input = [
        clip(1, "Thursday, 1 May 2025 23:00:00"),
        clip(2, "Thursday, 1 May 2025 01:00:00"),
    ]
    .concat();
    assert_eq!(warnings(&input, &ParseConfig::default()), []);
}

#[test]
fn a_correction_moves_only_the_date_and_survives_the_next_ingest() {
    let dir = tempfile::tempdir().unwrap();
    let input = slow_clock();
    ingest_clippings(&input, dir.path(), &Config::default(), false).unwrap();
    let before = entries(dir.path());

    let c = config(dir.path(), CORRECTION).unwrap();
    let r = ingest_clippings(&input, dir.path(), &c, false).unwrap();
    assert!(r.parsed.warnings.is_empty(), "{:#?}", r.parsed.warnings);
    assert_eq!((r.books[0].updated, r.books[0].unchanged), (2, 2));
    let after = entries(dir.path());
    let dates: Vec<&str> = after
        .iter()
        .map(|e| e.created.as_deref().unwrap())
        .collect();
    assert_eq!(
        dates,
        [
            "2025-05-01T08:00:00.000Z",
            "2026-05-01T08:00:00.000Z",
            "2026-05-02T09:00:00.000Z",
            "2026-06-01T08:00:00.000Z",
        ]
    );
    for (mut b, a) in before.into_iter().zip(after) {
        b.created = a.created.clone();
        assert_eq!(b, a, "only created may change");
    }

    let again = ingest_clippings(&input, dir.path(), &c, false).unwrap();
    assert_eq!(again.books[0].unchanged, 4);
}

#[test]
fn a_shift_that_is_too_small_or_too_large_still_warns() {
    let dir = tempfile::tempdir().unwrap();
    for shift in ["100d", "3000d", "-2h"] {
        let c = config(dir.path(), &CORRECTION.replace("1887d 6h", shift)).unwrap();
        assert!(
            !warnings(&slow_clock(), &c.parse_config()).is_empty(),
            "{shift}"
        );
    }
}

#[test]
fn unusable_corrections_are_config_errors() {
    let dir = tempfile::tempdir().unwrap();
    for bad in [
        CORRECTION.replace("1887d 6h", "a while"),
        CORRECTION.replace("2021-03-02", "2020-03-02"),
        CORRECTION.replace("2021-03-02", "spring"),
        CORRECTION.replace("shift", "shfit"),
        format!("{CORRECTION}{CORRECTION}"),
    ] {
        assert!(config(dir.path(), &bad).is_err(), "{bad}");
    }
}

#[test]
fn inspect_reads_the_archives_correction() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("clippings.txt");
    fs::write(&file, slow_clock()).unwrap();
    let inspect = || {
        let out = Command::new(env!("CARGO_BIN_EXE_flor"))
            .arg("inspect-clippings")
            .arg(&file)
            .env("FLOR_ARCHIVE", dir.path())
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(inspect().contains("clock looks wrong"));
    config(dir.path(), CORRECTION).unwrap();
    assert!(!inspect().contains("clock looks wrong"));
}
