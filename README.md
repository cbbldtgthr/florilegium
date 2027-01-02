# florilegium

**A permanent, plain-text archive of every highlight and note you make while
reading, with an ID for each one that you can cite for years.**

*Florilegium*, Latin for "a gathering of flowers": the medieval book of
passages copied out of other books. The command is `flor`.

It gathers highlights from your Kindle and from calibre's viewer into one
archive of JSON files in a git repository of your own, places every highlight
in the book's EPUB, and writes them back into calibre so you can browse them
all in one place and read each one in context.

```mermaid
flowchart LR
    K["Kindle<br/>My Clippings.txt"] -->|ingest-clippings| A
    C1["calibre viewer highlights<br/>(EPUB, AZW3, MOBI)"] -->|ingest-calibre| A
    A[("Archive<br/>per-book JSON<br/>in your private git repo")]
    A -->|derive-calibre| A
    A -->|push-calibre| C2["calibre EPUBs<br/>Browse annotations, viewer"]
    A -->|find, resolve| T["Your notes, blog,<br/>other tools"]
```

## Why

Reading leaves highlights scattered across devices. The Kindle appends them to
`My Clippings.txt`, a noisy, append-only file in which every edit of a
highlight becomes another entry. calibre keeps its own in a database. Neither is
a record you can build on.

The point of the archive is the **identifier**. Each highlight gets an ID once,
and that ID never changes, so a note in Obsidian or a blog post can cite the
passage instead of copy-pasting it, and the citation still resolves after
re-reads, edits, device resets and library rebuilds.

calibre is not a second record but a **reading interface** onto the archive:
"Browse annotations" lists every highlight under its book and chapter, and the
viewer shows each one in the context of the text around it, including the ones
you made on the Kindle.

## How it works

### One ID per highlight, for good

On a Kindle, extending or trimming a highlight appends a new entry rather than
changing the old one. The archive folds such edit chains into a single entry:
the ID of the first version stays, and every later version's ID becomes an
alias, so a citation made against any of them still lands.

```mermaid
flowchart LR
    subgraph clippings["My Clippings.txt (append-only)"]
        direction TB
        c1["10:01 · loc 10-11<br/>The orchard keeps two ledgers"]
        c2["10:05 · loc 10-12<br/>The orchard keeps two ledgers, one in ink"]
        c3["10:09 · loc 10-12<br/>The orchard keeps two ledgers, one in ink and one in rings"]
    end
    subgraph archive["Archive entry"]
        direction TB
        e["id: <b>Q3x…</b> (from the first version)<br/>aliases: Rk8…, Vb2…<br/>text: the latest version"]
    end
    c1 & c2 & c3 --> e
```

Two highlights count as one edited passage only when their locations touch or
overlap **and** they share a substantial run of text, so neighbouring
highlights that merely share a boundary stay separate. Kindle IDs are
deterministic hashes, so the same clippings file always yields the same IDs;
highlights made in calibre keep calibre's own. Either way an ID is frozen once
written: fixing a bug in the tool never moves one.

### Highlights move between formats

An entry does not belong to the format it came from. It keeps an **anchor** per
book format: calibre's own where calibre holds the highlight, and one the tool
derives for the EPUB by finding the passage's text in the book. That is how a
Kindle highlight, or one made on a book's AZW3 copy, shows up in its EPUB too.

```mermaid
flowchart LR
    KI["Kindle highlight"] --> E
    AZ["Highlight made on<br/>a book's AZW3 copy"] --> E
    E["Archive entry<br/>text, note, date, ID<br/>an anchor per format"] --> D{{"derive-calibre<br/>finds the text in the EPUB"}}
    D --> P["EPUB anchor<br/>CFIs and chapter titles"]
    P -->|push-calibre| EP["The highlight in<br/>the book's EPUB"]
```

The derived positions (EPUB CFIs) are generated exactly as calibre's viewer
generates them, and chapter titles come from the book's own table of contents,
the same data calibre's viewer uses. Both are checked against highlights made in
calibre itself.

### Every change is a reviewable diff

The archive is plain JSON with a single canonical form: running a command twice
with nothing new changes zero bytes, and syncing new highlights changes only the
entries they touch. There are no prompts or conflict dialogs; you review what
the tool did with `git diff`, and commit it or not.

## Quick start

You need [Rust](https://rustup.rs) and [just](https://github.com/casey/just).
The calibre commands need [calibre](https://calibre-ebook.com) installed, and
`just find` needs [fzf](https://github.com/junegunn/fzf).

1. Give the archive a folder of its own in a **private** git repository (next to
   a backup of your clippings file works well).
2. Copy `.env.example` to `.env` (it is gitignored) and set three paths: the
   archive folder, your `My Clippings.txt` and your calibre library.
3. Build the archive from your Kindle, then check it:

   ```bash
   just ingest-clippings --dry-run   # see what would be written
   just ingest-clippings
   just check
   ```

4. Bring in calibre and put everything into calibre's EPUBs:

   ```bash
   just ingest-calibre
   just derive-calibre
   just push-calibre --dry-run
   just push-calibre --calibre-closed   # with calibre quit
   ```

After the next Kindle sync, run the same commands again: only what changed
shows up in the diff. Run `just` to list every recipe and
`flor <command> --help` for each command's options (`cargo install --path .`
puts `flor` on your PATH).

### If the Kindle's clock was wrong

A Kindle's clock can jump back, for example after a flat battery, and everything
highlighted until it is set again gets a wrong date. The Kindle only ever adds to
the end of its file, so `inspect-clippings` and `ingest-clippings` notice dates that
run backwards. They warn with the dates affected and how far off the clock can have
been.

The exact error isn't in the file, so you supply it in the archive's `config.toml`:

```toml
[[kindle.clock_corrections]]
since = "2021-03-01 04:00:00"   # first and last wrong "Added on" dates,
until = "2021-03-20"            # as the Kindle wrote them, both included
shift = "400d 5h"               # added to each; negative if the clock ran ahead
```

Older copies of the clippings file narrow the shift down: nothing in a copy can have
been highlighted after the copy was made. The right shift also puts the highlights
at hours when you normally read. Run `ingest-clippings` again to correct
entries already in the archive. Only their date changes: IDs and the Kindle's own
`Added on` text stay as they were.

## Writing in the archive yourself

### Notes

`flor note` shows the note on a highlight, or changes it, straight in the archive:

```bash
flor note Q3xk9w2LmT7vPq1aZr5sYb --add "The rings are the honest one."
```

If the highlight has a different note already, nothing changes and you see both. Say
what you want with `--replace TEXT` or `--join TEXT`, which puts the new one below the
old. `--remove` takes the note away. With `-` as the text it reads standard input.

What you write here is the archive's own: later imports leave it alone, also when you
removed the note. If the copy on the Kindle or in calibre changes after that, the import
tells you once and keeps yours. `push-calibre` shows your note in calibre.

With `--json`, the answer has a stable, versioned shape. `status` is `added`, `replaced`,
`joined`, `removed`, `unchanged`, `conflict` or `found`, or `unknown`, `deleted` or
`ambiguous` for the ID. `note` is what the archive has now and `previous` what it had:

```json
{"version":1,"queried":"Q3xk9w2LmT7vPq1aZr5sYb","status":"conflict","id":"Q3xk9w2LmT7vPq1aZr5sYb",
 "note":"An older thought.","previous":"An older thought."}
```

### Short titles

A citation carries the book's title, which can be long. Give a source a shorter one and
every new citation uses it instead:

```bash
flor short-title 11111111-2222-4333-8444-555555555555 --set "Orchard"
```

Without `--set` it shows the short title there is, and `--remove` goes back to the full
one. The archive keeps it, also for a source without highlights, which then gets a file
of its own with its title and authors. Everything that shows a book still shows its full
title, and you can search by either.

A name that is another source's title or short title is refused, whatever its capitals.
With `--json`, `status` is `set`, `removed`, `unchanged`, `found`, `unknown` or `conflict`,
and `conflict` is then the full title of that other source:

```json
{"version":1,"queried":"11111111-…","status":"set","id":"11111111-…","title":"The Orchard Ledger: A Year of Trees",
 "short_title":"Orchard","previous":null,"conflict":null}
```

Citations you wrote earlier keep working, with whichever title they have. `sources`,
`resolve`, `stats`, `highlights` and `add` give the short title as `short_title`.

### Quotes no reader recorded

`flor add` takes quotes you copied by hand, from a file or standard input, one JSON
object per line. It looks each one up in its source, and gives it an ID that lasts
like any other:

```json
{"source":"11111111-2222-4333-8444-555555555555","text":"The orchard keeps two ledgers","date":"2021-03-04","note":"So true."}
{"source":"11111111-2222-4333-8444-555555555555","text":"Echo of the hills","date":null,"before":"In short:"}
```

- `source` is the ID `flor sources` gives.
- `text` has to be in the source word for word. Only spacing and the style of quote
  marks and dashes may differ, and the archive keeps the source's own words.
  A quote can run across a page of a PDF, without the page number.
- `date` is a day or a full timestamp. It can't be left out: give `null` if you don't
  know it. A day is kept as noon in the archive's time zone.
- `note` is optional and follows the rules above.
- `before` and `after` are optional: the words right before or after the passage, for
  one that is in the book more than once.

```bash
flor add quotes.jsonl --dry-run          # what would happen, IDs included
flor add quotes.jsonl --json             # one result per quote
```

```json
{"version":1,"line":1,"status":"created","reason":null,"searched":[],"closest":null,"id":"Q3xk9w2LmT7vPq1aZr5sYb",
 "title":"The Orchard Ledger","short_title":null,"note":"added","current_note":"So true.","overlaps":[],
 "place":{"match":"exact","reason":null,"format":"EPUB","page":null,"occurrences":null,"chapter":["Part One","Rings"]},
 "error":null}
```

`status` is one of:

- `created`, or `exists` if the archive has the passage already: the ID is that
  highlight's. Adding the same quotes again changes nothing.
- `refused`, and nothing is added. The `reason` is `not-found` if the source doesn't have
  the text; `closest` then gives the most similar passage, if there is one, so that you
  can correct the quote. `no-text` means the source has no text to search, such as a
  scan, and `no-source` that calibre doesn't have it (yet).
- `deleted` if the archive has the passage, but it was deleted there.
- `error` if the line can't be used.

One bad line doesn't stop the others, but the exit code is then non-zero. It is too when
a `note` is a `conflict`. `overlaps` lists other highlights that share much of the text.

`place` says where the passage is. If its `match` is `ambiguous`, the source has it more
than once: add the quote again with `before` or `after`. A quote from an EPUB can be
pushed to calibre like any highlight, and one from a PDF gets its page.

The calibre library is only read. An EPUB is searched itself, and every other format
through calibre's full-text search, so turn on indexing there (the FT button beside
calibre's search bar) and let it finish.

## Citing a highlight from anywhere

`just find` opens a fuzzy search over every entry's book, chapter, text and note,
shows the full entry as you move, and copies a block that cites the chosen one to
the clipboard:

````
```flor
Q3xk9w2LmT7vPq1aZr5sYb The Orchard Ledger
```
````

Paste it into a Markdown note. A block can cite several highlights, one per line.
Only the ID counts; the book's title is there so that you can see what is cited.
`just find --id` copies the ID alone.

### A whole book, article or video

To mention a source without quoting from it, link to it. `just find-source` searches
every source in the archive and your calibre library, with or without highlights, and
copies the link:

```markdown
This is similar to what [The Orchard Ledger](flor:source/11111111-2222-4333-8444-555555555555) says.
```

It reads as the title everywhere, also where nothing knows about `flor`. The first ID a
source gets is its ID for good. One that calibre had first goes by the same ID as there,
and one that calibre doesn't have yet gets its ID from `flor source add`. Once the
archive has a file for a source, its links no longer depend on calibre, whatever library
software you use later.

`flor sources` lists every source, and `flor sources ID --json` looks one up:

```json
{"version":1,"queried":"11111111-…","status":"found","id":"11111111-…","kind":"book",
 "title":"The Orchard Ledger","subtitle":null,"short_title":null,"authors":["Mara Penn"],
 "author_ids":["33333333-…"],"published":"2019","first_published":null,"created":"2026-02-01","identifiers":{"isbn":"9780306406157"},
 "formats":["EPUB"],"highlights":2,"calibre_uuid":"11111111-…","in_calibre":true,
 "open":"calibre://show-book/My_Library/7","web":null,
 "link":"[The Orchard Ledger](flor:source/11111111-…)"}
```

`status` is `found` or `unknown`. `open` shows the book in calibre, and is null if
calibre doesn't have it. `web` is its address on the web. `created` is the day you first
noted the source, where known. `author_ids` has an ID for each of the `authors`, or null for
one without a record. `flor highlights --book ID`
lists its highlights.

### An author

An author has a link too, and can be a person, a channel or an organisation:

```markdown
I met [Mara Penn](flor:author/33333333-2222-4333-8444-555555555555) at the fair.
```

Each author has a record in the archive, in `authors.json`. This gives one to every author
your sources name who has none yet:

```bash
flor author collect
```

Run it again when calibre has new books. It leaves the records there are alone. Sources
added with `flor source add` bring their authors with them.

`just find-author` searches the authors and copies the link. `flor authors` lists them, and
`flor authors ID --json` looks one up:

```json
{"version":1,"queried":"33333333-…","status":"found","id":"33333333-…","name":"Mara Penn",
 "other_names":["Mara J. Penn"],"kind":"person","created":"2026-02-01",
 "sources":[{"id":"11111111-…","title":"The Orchard Ledger"}],
 "link":"[Mara Penn](flor:author/33333333-…)"}
```

`created` is the day you first noted the author, where known. Correct a record, or add an
author you have no source by, with one JSON object per line:

```bash
echo '{"id":"33333333-2222-4333-8444-555555555555","kind":"person","created":"2021-03-04"}' | flor author edit
echo '{"name":"Ivo Stone","other_names":["I. Stone"],"kind":"person"}' | flor author add
```

The ID stays when the name changes, and the old name still leads to the same author. Your
sources are not changed.

Books often spell one author in several ways. `flor author join` lists the names that may
be one author's, and gives the command that joins them. It joins none by itself. Links to
either author keep working:

```bash
flor author join
flor author join 33333333-2222-4333-8444-555555555555 44444444-2222-4333-8444-555555555555
```

A source names its authors, so the same name means the same author everywhere. If two
authors share a name, say in which sources it is the second one:

```bash
echo '{"name":"Mara Penn","new":true,"kind":"channel","sources":["22222222-2222-4333-8444-555555555555"]}' | flor author add
```

`flor author remove ID` takes out an author that no source names and no note links to.

### Sources calibre doesn't have yet

`flor source add` gives a book, video or article an ID and a link before it is in
calibre. It reads one JSON object per line, from a file or standard input. Only `title`
is needed:

```json
{"kind":"book","title":"Echoes of Frost","subtitle":"A Winter","authors":["Ana Vell"],"published":2019,"isbn":"978-0-8044-2957-3"}
{"kind":"video","title":"Why Hedges Move","authors":["Field Channel"],"youtube":"abcDEF_-123","url":"https://youtu.be/abcDEF_-123"}
```

There is also `first_published`, and `created`: the day you first noted it, such as
`2022-12-25`. Without one that is today, and null says you don't know. Try it with `--dry-run` first. Each line gets a
`status`:

- `added`, with its `id` and `link`.
- `exists`: a source has that ISBN, video or web address already, in the archive or in
  calibre. The `id` and `link` are that source's.
- `possible`: only the name is like another source's. Nothing is added, and `matches`
  says which. Use that source's ID, or add `"new": true` to the line if it is another.
- `ambiguous`: its identifiers belong to several sources, listed in `matches`.
- `error`, with the reason.

Together these sources are the inbox. List it, or a part of it:

```bash
flor sources --inbox --kind book
```

Once calibre has some of them, connect them. Without IDs, `connect` suggests what each
source in the inbox could be, and gives the command that connects it:

```bash
flor source connect
flor source connect 22222222-2222-4333-8444-555555555555 11111111-2222-4333-8444-555555555555
```

The source keeps its ID, and calibre's now leads to it too, so links with either keep
working. `flor source disconnect ID` undoes it, as long as there are no highlights.
Highlights from your Kindle go to a book in the inbox by themselves if its title and
authors match. If only the title does, the import says so.

To correct a source, give its `id` and what changes, one JSON object per line; null takes
a field away. This works for sources in calibre too. A title or authors given here then
win over calibre's:

```bash
echo '{"id":"22222222-2222-4333-8444-555555555555","title":"Echoes of Frost","kind":"book"}' | flor source edit
```

`flor source remove ID` takes out one added by mistake. It searches your notes first
(`--notes` or `FLOR_NOTES`), and a source that a note links to stays.

calibre has no field for what something is. If you add a column for it there
(Preferences → Add your own columns, with text or fixed values), name it in the archive's
`config.toml`, and `--kind` works for those sources too. A kind in the archive wins over
it:

```toml
[calibre]
kind_column = "#kind"
```

### Which notes refer to it

`flor references` takes a source's ID and a folder of Markdown notes, and finds every
link to the source and every highlight cited from it. Give it a highlight's ID to find
only that one. Give it an author's to find the links to the author, or with `--sources` also
every reference to what they made:

```bash
flor references 11111111-2222-4333-8444-555555555555 --notes /path/to/notes --json
```

```json
{"version":1,"queried":"11111111-…","kind":"source","status":"found","title":"The Orchard Ledger","count":2,
 "references":[{"file":"journal/2026-01-04.md","line":3,"kind":"source","id":"11111111-…",
                "text":"This is similar to what [The Orchard Ledger](flor:source/11111111-…) says.",
                "before":"# Sunday","after":"This one stuck with me:"},
               {"file":"journal/2026-01-04.md","line":8,"kind":"highlight","id":"Q3xk9w2LmT7vPq1aZr5sYb",
                "text":"Q3xk9w2LmT7vPq1aZr5sYb The Orchard Ledger",
                "before":"This one stuck with me:","after":null}]}
```

It reads the notes as they are now, so there is no index to keep up to date. `before`
and `after` are the nearest lines of text outside code. Examples in other code blocks
and in inline code don't count, and hidden folders are skipped. The exit code is zero
even when nothing refers to the ID.

### In Obsidian

The plugin in [`integrations/obsidian`](integrations/obsidian) shows the highlights
in place of the block, each with its note, book and chapter, when reading and in
Live Preview. It says so when an ID isn't in the archive, or when the title next to
it is another book's. It runs `flor`, so it works on desktop only.

Click a link to a source, or a book's title under a highlight, and a side panel shows
every note that refers to it, with a link to open it in calibre or on the web. "Cited in" under a
highlight does the same for that highlight. A link to an author shows what they made and every note
that links to them. The command "Show notes that refer to a source or author" lets you search
for one instead.

1. Install `flor` with `cargo install --path .`.
2. Copy the plugin into your vault with `just install-obsidian /path/to/vault`.
   Run both steps again to update.
3. Restart Obsidian and turn on Florilegium under Settings → Community plugins.
4. In the plugin's settings, enter the full paths to your archive folder and your
   calibre library. Change the path to `flor` if it isn't in `~/.cargo/bin`.

### In Hugo

Hugo makes an ordinary link of `flor:source/…`, which leads nowhere on a website. To
show only the title, save this as `layouts/_default/_markup/render-link.html`:

```go-html-template
{{- if hasPrefix .Destination "flor:" -}}
<cite>{{ .Text }}</cite>
{{- else -}}
<a href="{{ .Destination | safeURL }}"{{ with .Title }} title="{{ . }}"{{ end }}>{{ .Text }}</a>
{{- end -}}
```

### In other tools

Any tool can turn IDs back into clippings with `resolve`, which takes any number
of IDs, current or old aliases, and prints one JSON object per line in a stable,
versioned shape:

```bash
flor resolve Q3xk9w2LmT7vPq1aZr5sYb --json
```

```json
{"version":1,"queried":"Q3xk9w2LmT7vPq1aZr5sYb","status":"found","id":"Q3xk9w2LmT7vPq1aZr5sYb",
 "book":{"title":"The Orchard Ledger","authors":["Mara Penn"],"calibre_uuid":"…"},
 "chapter":["Part One","Rings"],"type":"highlight",
 "text":"The orchard keeps two ledgers, one in ink and one in rings","note":null,
 "created":"2026-01-04T08:09:00.000Z","location":[10,12],"page":null,"claimants":[]}
```

`status` is `found`, `deleted`, `unknown` or `ambiguous`, and the exit code is
non-zero if any ID did not resolve cleanly. How a clipping is displayed, as a
quote, a link or Markdown, is up to the tool that asked.

## Browsing your highlights

`flor browse` makes a page to read your highlights in, together with what you wrote
about them and about each source:

```bash
flor browse --notes /path/to/notes --open
```

- One tab lists your sources and another your authors, each with its figures. Filter a list by
  name or kind, and click the head of a column to sort by it.
- A source's highlights are in the order of the book, under its chapters.
- What a source says is quoted in italics. Your own words are in plain text.
- The copy icon by a highlight copies the `flor` block that cites it. The one by the title
  copies a link to the whole source, `[](flor:source/ID)`, for you to put your text in.
- The book icon by a highlight opens the book in calibre's viewer at that place, and the
  one by the title shows the source in calibre. A highlight whose place isn't known opens
  the book without one.
  calibre's links name a library only by its folder, so they can open the wrong one if it
  knows two whose folders have the same name.
- A note about a source can be read in full above its highlights. That is any note with
  the source in its front matter:

  ```yaml
  source: flor:source/ID
  pos: Chp 3, 13min
  ```

  `pos` is optional free text. The notes are in order of the chapter in it and of what
  follows; those without a chapter number come last.
- After those comes a list of every other note that links to the source or cites a
  highlight from it.
- Below each highlight is every note that cites it, with the text around the citation.
  A click opens the note, in Obsidian if the folder is a vault.
- Click an author's name to see what they made, your notes about them and the notes that
  link to them. A note is about an author if its front matter says `about: flor:author/ID`.
  `authors` and the like say who made something, so those only count as links.
- At the top, search the text of all highlights and notes, also those about a source or an
  author, or show only highlights with a note, those cited, or those whose note isn't cited
  anywhere yet. Both tabs then list only what matches, and count that.
- Next to a source, the contents list the chapters of what is shown, not of the whole book.

It is a single HTML file, which opens without a server. It holds your highlights, your
notes about sources and parts of other notes, so it is made in your cache folder where only
you can read it, and it neither loads nor sends anything. You can't change anything in it either. It shows how
things were when you made it, so run the command again after an import or after writing.
`--out FILE` puts it elsewhere, and `--json` prints what it shows for another program.
Set `FLOR_NOTES` to leave out `--notes`.

Some highlights only have a Kindle location, and others a place in the EPUB. They are
ordered together through the highlights that have both. Where that isn't possible, they
come last, under "Place in the book unknown".

## Charting your reading

`flor stats` counts highlights per day and per book, and how many of them have a
note. With `--json` it prints one object in a stable, versioned shape for charts
and other tools. It names your books but never includes a highlight or a note:

```json
{"version":1,"timezone":"Africa/Johannesburg","since":null,"until":null,"highlights":4,"with_note":1,"undated":1,
 "orphan_notes":1,"newest":"2026-01-06T07:00:00.000Z","newest_day":"2026-01-06",
 "days":[{"day":"2026-01-04","highlights":2,"with_note":1},
         {"day":"2026-01-06","highlights":1,"with_note":0}],
 "books":[{"file":"the-orchard-ledger-mara-penn--1a2b3c4d.json","title":"The Orchard Ledger","authors":["Mara Penn"],"calibre_uuid":"…",
           "highlights":3,"with_note":1,"undated":1,"orphan_notes":1,
           "newest":"2026-01-04T21:50:00.000Z","newest_day":"2026-01-04",
           "days":[{"day":"2026-01-04","highlights":2,"with_note":1}]},
          …]}
```

Books come most highlighted first, each with the same figures as the whole.

Days are calendar days in the zone set as `timezone` under `[kindle]` in the
archive's `config.toml`. Set it if you are not in South Africa: the default is
`Africa/Johannesburg`. A highlight edited later may count on the day of the edit,
since that is the date its source gives.

### From the counts to the highlights

`--since` and `--until` limit the counts to a range of days, both included, and
`flor highlights` lists what was counted. Both use the same rules, so a range
lists exactly as many highlights as it counts. Each step is a small answer that
says where to look next, which suits scripts and AI agents:

```bash
flor stats --since 2026-01-01 --until 2026-01-31 --no-days --json   # which books, how many
flor highlights --since 2026-01-01 --until 2026-01-31 --book "The Orchard Ledger" --json
flor resolve Q3xk9w2LmT7vPq1aZr5sYb --json                      # one highlight in full
```

`--book` takes a book's `file` from the counts, its source's ID or its whole
title, and can be repeated; without it every book is listed. `--with-note` keeps
only highlights that have a note. The JSON groups highlights by book:

```json
{"version":1,"timezone":"Africa/Johannesburg","since":"2026-01-01","until":"2026-01-31","count":1,
 "books":[{"file":"the-orchard-ledger-mara-penn--1a2b3c4d.json","title":"The Orchard Ledger",
           "authors":["Mara Penn"],"calibre_uuid":"…",
           "highlights":[{"id":"Q3xk9w2LmT7vPq1aZr5sYb","day":"2026-01-04",
                          "chapter":["Part One","Rings"],
                          "text":"The orchard keeps two ledgers, one in ink and one in rings",
                          "note":null}]}]}
```

A highlight without a date is in no range; it is listed only when neither
`--since` nor `--until` is given.

## Principles

- **The archive is the source of truth.** The Kindle file and calibre feed it;
  calibre and everything downstream read from it.
- **Identity is minted once and frozen.** Text, positions and match quality may
  change; an ID may not. When two entries turn out to be the same passage, the
  loser's ID is kept as an alias, so no citation ever breaks.
  The same goes for sources: the archive names them, and calibre is only where one is kept.
- **Review by diff.** Same inputs give byte-identical output. The tool can
  afford to be opinionated because every change it makes is visible in
  `git diff`.
- **Derived data never touches identity.** Anything recomputable (the calibre
  book match, CFIs, chapter titles) can be regenerated without moving an ID.
- **Judgment lives in one place.** Only the Kindle file needs overlap-based
  deduplication, because only it records edits as new entries. Everywhere else
  matches by ID alone.
- **Careful with calibre's library.** Read freely; write rarely, with a backup,
  only with calibre closed, and only what the tool is confident about.
  Ambiguous or approximate placements are pushed only when you ask.
- **Public tool, private data.** This repository never contains real clippings,
  book text or notes, including in test fixtures. Your archive lives in a
  private repository of your own.

## Scope and limits

- The Kindle and calibre come first. Other readers (Kobo, for example) are meant
  to plug in later as further sources of the same archive.
- calibre is only ever written to on **EPUB**. Convert a book to EPUB in calibre
  to see its highlights there; the tool never converts or modifies a book.
- No GUI, no syncing back to the Kindle, and no automatic detection of deleted
  highlights: mark a deletion in the archive by hand and review it in the diff.
- English Kindle clippings work out of the box; other languages need their
  keywords and date format in the archive's `config.toml`.

## Development

Everything runs through `just`: `just test` runs the test suite, which needs
neither calibre nor Python, and `just test-calibre` the tests that drive a real
calibre install. `just test-obsidian` tests the Obsidian plugin and needs only
Node. The tool is written in Rust; the one piece of Python is the short script
that writes annotations through calibre's own code, run by calibre's bundled
interpreter. Planned work lives in [BACKLOG.md](BACKLOG.md), and the reasons
behind past decisions in the commit history.

## Licence

GPL-3.0-or-later; see [LICENSE](LICENSE). The CFI generator and the
table-of-contents reader follow calibre's own code closely so that their
output matches calibre's exactly, and calibre is GPLv3, so this project uses
the same licence.
