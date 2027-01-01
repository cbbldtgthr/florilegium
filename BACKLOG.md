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

## Sources and authors

The archive should name every source and author without calibre, in case the library
software is ever replaced. It keeps a reference to each, not a copy of calibre's metadata.

### Keep every source in the archive
A source with highlights or a short title has a file in the archive with its title,
authors and calibre UUID. For any other, only calibre knows which title belongs to an ID,
so a link to it would lose its meaning along with the library. Give every source in the
library such a file, from a command that can be run again: with nothing new it changes no
bytes. `Archive`, `check` and linking already handle a file without entries, and a short
title is stored in the same file, so neither has to move. To settle:

- What happens when calibre's title or authors change, or a book leaves calibre. The
  record should outlive the book.
- A file whose short title is removed is deleted today if nothing else is in it. It has
  to stay once it is the source's record.
- `sources` lists only what calibre has. It should also work from the archive alone.

### Link to an author
`flor:author/ID` should cite an author the way `flor:source/ID` cites a source, with
lookup, `find`, the Obsidian panel and `references` to match. `references` for an author
finds links to the author and, on request, notes that refer to any of their sources.
Needs the item above, since a source's record is what names its authors.

- calibre gives an author only a row number, which a rebuilt library can change, so the
  ID is the archive's own. Once given it never moves, also when the name is corrected.
- One author can go by several names ("Mara Penn", "Mara J. Penn"), so an author keeps
  its other names, and all lead to one ID. Joining two authors keeps both IDs working, as
  an entry's aliases do. Two people can share a name, so names alone must not join them.
- "Unknown" and an empty name are not authors.
- Kindle files write "Penn, Mara" where calibre has "Mara Penn".
- The author records can't be `.json` files beside the books, since each is read as one.

By default, a video's authors are the channel or channels that published it, as YouTube
lists them, whoever speaks in it. More can be added by hand: someone whose books are in
the library and who speaks in a video on another channel can be an author of that video
too, under the same ID as for the books. An author added by hand stays when the channels
are read again. Still to decide: is a channel named after a person the same author as that
person?

### Correct videos that have the speaker as author
calibre's author for a video is now sometimes the speaker instead of the channel, and
nothing says which. Make the channel or channels from the video's page its authors. The
speaker stays one only where the user wants that, so show those videos and ask. Who speaks
belongs in the transcript, as speaker labels, so make sure a transcript has those before a
speaker is taken off, or the name is lost. Do this before authors get IDs, so that no
speaker gets one just for that.

---

## Browsing highlights

### A web app to browse highlights and what was written about them
A note on a highlight is made in the moment, while reading, to be processed later.
Processing means going through highlights and notes, and writing about the chosen ones in a
folder of Markdown notes: a summary, or a note of its own that takes the thought further.
The app is where the user reads, chooses, and sees what they already did with a highlight.
The writing and thinking stay in the notes, with their links and git history.

What it does:

1. **Browse** every highlight with its note, by book, in the order of the book and under
   its chapter headings.
2. **Copy** a highlight's `flor` block with a click on it or its note, ready to paste.
3. **Show the links back.** At each highlight, which notes cite it, with the text around
   the citation. This is the key part: a thought written down elsewhere shows up again
   beside what led to it, so the user doesn't forget that the link exists. Links to the
   whole source belong with the book.

Together, 1 and 3 can show what is left to process: highlights with a note that nothing
cites yet. That is a suggestion, not a request.

What `flor` still needs for it:

- `highlights` lists oldest first and gives no position. It needs the order of the book:
  from the EPUB anchor, or else the Kindle location, the page or the offset in the indexed
  text. These scales can't be mixed without care, and some highlights have none, so decide
  where those go. It leaves out notes attached to no highlight, which the app should show.
- `references` searches the notes for one ID per run. The app needs every reference in one
  pass. Old IDs must lead to the current highlight, as they do now.
- The app should use the same JSON as other tools, with no second way to read the archive.

Decided against:

- **Creating files in the notes**, with everything from a book or one per chapter. Only
  what the user chooses goes there.
- **A date for a note, or a list of dated notes on a highlight.** A note is metadata on
  its highlight. A thought that develops over time belongs in the notes, where git keeps
  its history.

To settle first:

- Does the app only read, or can it also change a note, as `flor note` does?
- Does it only run locally? It shows private notes and passages from books, so assume so:
  reachable from this computer only, and nothing sent elsewhere.

Later: filter by a shorthand for notes made while reading, such as "a heuristic" or
"refers to another book", once there is one. Whether AI helps with processing is open and
doesn't change the design.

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
A note written in the archive stays there, whatever a source says. Between two
sources, each still overwrites the fields it supplies (last ingest wins): once an
entry lives in both Kindle and calibre, editing its note in calibre makes the
calibre ingest bring the edit in and the next Kindle ingest put the Kindle
version back: two diff hunks every cycle, not a one-off review. An own note
remembers what each source last said; the same memory for every entry would let
a source overwrite a field only when its own copy changed. The same applies to a
pushed highlight's colour: a read-back of our own anchor keeps the archive's
`style`, so re-colouring it in calibre is undone by the next push.
