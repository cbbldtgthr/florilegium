# Backlog

Work specced far enough to start, not yet built. The commit that delivers an
item deletes it here; partial delivery trims it to what remains.

Terms used throughout: an **archive** is a folder of per-book JSON files in a
private git repo (never this one), a folder of its own since every `.json` in
it is read as a book. An **entry** is one highlight or orphan note in
it. An **ID** is the entry's identifier.

Extensibility: other readers (e.g. Kobo) will become sources later. Keep each
source behind its own module that turns raw input into clusters, keep
source-specific data in a per-source block on the entry (`kindle`, `calibre`,
later `kobo`), and keep `sources` an open set of names. Identity merge, the
archive writer, `check` and `resolve` must not special-case a source. Any
dedup a future source needs lives inside that source, as the Kindle replay
does.

---

## M3: derive CFIs for Kindle highlights

### Synthetic EPUB and golden samples
A small synthetic EPUB (repeated phrases, curly quotes, em dashes, nested
inline markup, a cross-paragraph passage, a non-BMP character, an XHTML
self-closing tag, an `&nbsp;`). The user highlights a handful of passages in
calibre's viewer and `inspect-calibre` dumps are committed as golden samples
the generator must reproduce.

---

## Highlights on Markdown, HTMLZ and PDF

### Prove they reach the archive
A calibre library also holds articles (HTMLZ), transcripts (Markdown) and PDFs, often
with no EPUB beside them. `ingest-calibre` reads annotations on any format, but this has
only been seen working on EPUB, AZW3 and MOBI. Make a small synthetic file in each of
the other three, highlight a passage in calibre's viewer, check that calibre stores it
and that it is archived with an ID that resolves, and commit the dumps as fixtures.
Highlights that another reader saves inside a PDF never reach calibre's database; decide
whether those matter.

---

## Citing highlights in notes

A note cites highlights with a fenced code block, one highlight per line: the ID, then the book's title.

````
```flor
Q3xk9w2LmT7vPq1aZr5sYb The Orchard Ledger
```
````

Only the ID counts. The title is there so that a person can see what is cited without looking it up. A
code block, because Obsidian and Hugo can both render one with a small hook, and because IDs can contain
`_` and `-`, which Markdown may read as formatting elsewhere.

### Add a highlight from inside Obsidian
A command in the Obsidian plugin that searches all highlights as you type, by book, chapter, text and note,
and puts the block for the chosen one at the cursor. `flor list` has what it needs to search.

---

## Reading statistics

### Tell a missed import from a quiet period
`flor stats` gives the newest highlight's date, but an old one means either that nothing was
highlighted or that nothing was imported. A program charting the numbers needs to know which.
The archive does not record when an import last ran, and an import with nothing new changes
zero bytes on purpose, so recording it there would break that rule. Decide where the answer
comes from: for example, comparing the archive with the clippings file and calibre's database,
or a record of the last import kept outside the archive.

---

## Later: two-way edits

### Fields edited on both sides
Each source overwrites the fields it supplies (last ingest wins). Once an
entry lives in both Kindle and calibre, editing its note in calibre makes the
calibre ingest bring the edit in and the next Kindle ingest put the Kindle
version back: two diff hunks every cycle, not a one-off review. Decide
between: `locked_fields` on an entry (the archive keeps those fields; no
source overwrites them), or overwriting a field only when that source's own
copy changed since its last ingest (needs the last-seen value per source,
e.g. in the source block). The same applies to a pushed highlight's colour: a read-back of
our own anchor keeps the archive's `style`, so re-colouring it in calibre is
undone by the next push.
