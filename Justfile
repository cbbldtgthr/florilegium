# Paths come from a gitignored .env (see .env.example); flags still override them.
set dotenv-load := true

[private]
default:
    @just --list

# Compile the flor binary in debug mode
build:
    cargo build --workspace --all-targets

# Run the full test suite (needs no calibre and no Python)
test:
    cargo test --workspace --all-targets

# Run the tests that need calibre installed (they drive calibre-debug)
test-calibre:
    cargo test --workspace --all-targets -- --ignored

# Test the page that `browse` makes (needs Node, not a browser)
test-browse:
    node --test src/browse/test.js

# Test the Obsidian plugin (needs Node, not Obsidian)
test-obsidian:
    node --test integrations/obsidian/test.js

# Lint with clippy, treating every warning as an error
lint:
    cargo clippy --workspace --all-targets -- --deny warnings

# Rewrite all Rust sources to rustfmt style
fmt:
    cargo fmt --all

# Fail if any Rust source is not rustfmt-formatted
fmt-check:
    cargo fmt --all -- --check

# Summarise My Clippings.txt ($FLOR_CLIPPINGS) without writing anything; add `--book TEXT` to list one book
[positional-arguments]
inspect-clippings *args:
    cargo run --quiet -- inspect-clippings "$@"

# Replay My Clippings.txt ($FLOR_CLIPPINGS) into the archive ($FLOR_ARCHIVE); add `--dry-run` to only report
[positional-arguments]
ingest-clippings *args:
    cargo run --quiet -- ingest-clippings "$@"

# Dump one calibre book's raw annotation rows as JSON, read-only (library: $FLOR_CALIBRE_LIBRARY)
inspect-calibre book:
    cargo run --quiet -- inspect-calibre --book "{{book}}"

# Read calibre's viewer highlights into the archive; add `--book ID` or `--dry-run`
[positional-arguments]
ingest-calibre *args:
    cargo run --quiet -- ingest-calibre "$@"

# Place highlights in calibre's EPUBs; add `--rederive`, `--book FILE` or `--dry-run`
[positional-arguments]
derive-calibre *args:
    cargo run --quiet --release -- derive-calibre "$@"

# Write highlights into calibre's EPUBs; needs `--calibre-closed` (or `--dry-run`), optionally `--include approximate,ambiguous`
[positional-arguments]
push-calibre *args:
    cargo run --quiet --release -- push-calibre "$@"

# Join two book files that are one book: KEEP gains ABSORB's entries; add `--dry-run` to only report
[positional-arguments]
merge-books keep absorb *args:
    cargo run --quiet -- merge-books "$@"

# Print every live entry on one tab-separated line: ID, book, chapter, text, note
list:
    cargo run --quiet -- list

# Fuzzy-find an entry with fzf; prints and copies a block that cites it, or only its ID with `--id` first
[positional-arguments]
find *query:
    ./just_scripts/find.sh "$@"

# Count highlights per day and per book; add `--since DAY`, `--until DAY`, `--no-days` or `--json` for the versioned shape other tools read
[positional-arguments]
stats *args:
    cargo run --quiet -- stats "$@"

# List the highlights behind the counts; add `--since DAY`, `--until DAY`, `--book BOOK`, `--with-note` or `--json`
[positional-arguments]
highlights *args:
    cargo run --quiet -- highlights "$@"

# Install the Obsidian plugin into the vault at the path VAULT, or update it there
install-obsidian vault:
    ./just_scripts/install_obsidian.sh "{{vault}}"

# Validate the archive; fails if anything is wrong
check:
    cargo run --quiet -- check

# Look up an entry by ID or alias; add `--json` or `--show-deleted`
[positional-arguments]
resolve id *args:
    cargo run --quiet -- resolve "$@"

# Make a page to read your highlights in, with the notes that cite them ($FLOR_NOTES), and show it in the browser
[positional-arguments]
browse *args:
    cargo run --quiet --release -- browse --open "$@"

# Add quotes no reader recorded, from FILE or standard input, one JSON object per line; add `--dry-run` or `--json`
[positional-arguments]
add *args:
    cargo run --quiet --release -- add "$@"

# Show an entry's note, or change it with `--add TEXT`, `--replace TEXT`, `--join TEXT` or `--remove`
[positional-arguments]
note id *args:
    cargo run --quiet -- note "$@"

# List every source, those calibre doesn't have (`--inbox`), one kind (`--kind book`), or look up IDs; add `--json` for other tools
[positional-arguments]
sources *args:
    cargo run --quiet -- sources "$@"

# Keep sources calibre doesn't have yet: `add`, `edit`, `connect`, `disconnect` or `remove` (see `just source --help`)
[positional-arguments]
source *args:
    cargo run --quiet -- source "$@"

# Show a source's short title for citations, or change it with `--set TEXT` or `--remove`
[positional-arguments]
short-title id *args:
    cargo run --quiet -- short-title "$@"

# Fuzzy-find a source with fzf; prints and copies a Markdown link that cites it
[positional-arguments]
find-source *query:
    ./just_scripts/find_source.sh "$@"

# List every author with a record, one kind (`--kind channel`), or look up IDs; add `--json` for other tools
[positional-arguments]
authors *args:
    cargo run --quiet -- authors "$@"

# Keep a record of each author: `collect` them from the sources, `add`, `edit`, `join` or `remove` (see `just author --help`)
[positional-arguments]
author *args:
    cargo run --quiet -- author "$@"

# Fuzzy-find an author with fzf; prints and copies a Markdown link to them
[positional-arguments]
find-author *query:
    ./just_scripts/find_author.sh "$@"

# Find the notes that refer to a source, an author (`--sources`: also to what they made) or a highlight, by ID (notes: $FLOR_NOTES); add `--json`
[positional-arguments]
references id *args:
    cargo run --quiet -- references "$@"

# Dev-only: regenerate a real library's EPUB highlight CFIs from their text and compare with calibre's
cfi-selfcheck library=env("FLOR_CALIBRE_LIBRARY", ""):
    cargo run --quiet --release --example cfi_selfcheck -- "{{library}}"

# Dev-only: compute chapter titles of a real library's EPUB highlights and compare with calibre's
toc-selfcheck library=env("FLOR_CALIBRE_LIBRARY", ""):
    cargo run --quiet --release --example toc_selfcheck -- "{{library}}"

# Run flor with the given arguments, e.g. `just run --help`
run *args:
    cargo run --quiet -- {{args}}
