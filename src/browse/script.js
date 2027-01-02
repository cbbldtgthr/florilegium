// The page `flor browse` makes. It shows the JSON in #data and changes nothing.
// Text from books and notes only ever goes in as text, never as HTML.

const LEAD = 240;

const hasNote = (e) => Boolean(e.note?.trim());
const FILTERS = {
  all: { label: "All", keeps: () => true },
  note: { label: "With note", keeps: hasNote },
  cited: { label: "Cited", keeps: (e) => e.references.length > 0, needsNotes: true },
  todo: { label: "Uncited notes", keeps: (e) => hasNote(e) && !e.references.length, needsNotes: true },
};

/** Text as it is searched: without case or accents. */
const fold = (text) => text.normalize("NFD").replace(/\p{M}/gu, "").replace(/[‘’]/g, "'").toLowerCase();

/** Gives each entry its `heading` (chapter titles, or null) and the text it is found by. */
function prepare(book) {
  const { entries } = book;
  const known = entries.map((e) => (e.chapter.length ? JSON.stringify(e.chapter) : null));
  const hasChapters = known.some(Boolean);
  entries.forEach((e, i) => {
    let chapter = known[i];
    // Between two highlights of one chapter, it is in that chapter too.
    if (!chapter && e.placed) {
      const before = known.slice(0, i).findLast(Boolean);
      if (before && before === known.slice(i + 1).find(Boolean)) chapter = before;
    }
    if (!e.placed) e.heading = ["Place in the book unknown"];
    else if (chapter) e.heading = JSON.parse(chapter);
    else e.heading = hasChapters ? ["Chapter unknown"] : null;
    e.found = fold([e.text, e.note, ...e.chapter].filter(Boolean).join("\n"));
  });
  for (const note of book.notes) note.found = fold(`${noteName(note.file)}\n${note.text}`);
  book.found = fold([book.title, book.short_title, book.kind, ...book.authors].filter(Boolean).join("\n"));
  return book;
}

/** Gives an author, and each note about them, the text it is found by. */
function prepareAuthor(author) {
  for (const note of author.notes) note.found = fold(`${noteName(note.file)}\n${note.text}`);
  author.found = fold([author.name, author.kind, ...author.other_names].filter(Boolean).join("\n"));
  return author;
}

/** Whether something has every word of a query. */
function matches({ found }, query) {
  return fold(query)
    .split(/\s+/)
    .every((word) => found.includes(word));
}

/**
 * Each book with what passes the filter and the search. The filters are about highlights, so
 * the notes about a source only show without one, and its references only without a search too.
 * Without either, a source with nothing to show is there as well.
 */
function select(books, filter, query) {
  const keeps = (e) => FILTERS[filter].keeps(e) && matches(e, query);
  return books
    .map((book) => ({
      book,
      entries: book.entries.filter(keeps),
      notes: filter === "all" ? book.notes.filter((n) => matches(n, query)) : [],
      referring: !query.trim() && ["all", "cited"].includes(filter) ? referring(book) : [],
    }))
    .filter((b) => (filter === "all" && !query.trim()) || b.entries.length || b.notes.length || b.referring.length);
}

/**
 * Every other note that refers to a source or cites a highlight from it, besides the notes about
 * it: `[{ file, links, cites }]`, with its links to the whole source and how many highlights it cites.
 */
function referring(book) {
  const files = new Map();
  const at = (file) => files.get(file) ?? files.set(file, { file, links: [], cites: 0 }).get(file);
  for (const r of book.references) at(r.file).links.push(r);
  for (const e of book.entries) for (const file of new Set(e.references.map((r) => r.file))) at(file).cites++;
  for (const note of book.notes) files.delete(note.file);
  return [...files.values()].sort((a, b) => a.file.localeCompare(b.file, "en", { numeric: true }));
}

/** What was selected, by the author who made it: a map from the author's ID to `[{ book, ... }]`. */
function byAuthor(selected) {
  const made = new Map();
  for (const found of selected) {
    for (const id of new Set(found.book.author_ids)) if (id) made.set(id, [...(made.get(id) ?? []), found]);
  }
  return made;
}

/** What to show of an author, as `select` does for a book. `made` is what `byAuthor` gave. */
function selectAuthor(author, made, filter, query) {
  return {
    author,
    notes: filter === "all" ? author.notes.filter((n) => matches(n, query)) : [],
    referring: filter === "all" && !query.trim() ? referring({ ...author, entries: [] }) : [],
    sources: made.get(author.id) ?? [],
  };
}

const sum = (list, of) => list.reduce((total, x) => total + of(x), 0);
const notesOf = (found) => found.notes.length + found.referring.length;

/** A row of the list of sources. */
const sourceRow = (found) => ({
  item: found.book,
  name: found.book.title,
  by: found.book.authors.join(", "),
  highlights: found.entries.length,
  withNote: found.entries.filter(hasNote).length,
  cited: found.entries.filter((e) => e.references.length).length,
  notes: notesOf(found),
  latest: found.entries.reduce((last, e) => (e.day > (last ?? "") ? e.day : last), null),
});

/** A row of the list of authors. */
const authorRow = (found) => ({
  item: found.author,
  name: found.author.name,
  sources: found.sources.length,
  highlights: sum(found.sources, (s) => s.entries.length),
  notes: notesOf(found),
  created: found.author.created,
});

/** Rows by one of their fields, and by name where that is equal. What has none comes last. */
function sortRows(rows, key, down) {
  const compare = (a, b) => (typeof a === "number" ? a - b : a.localeCompare(b, "en", { numeric: true }));
  const none = (row) => row[key] == null || row[key] === "";
  return [...rows].sort(
    (a, b) => none(a) - none(b) || (!none(a) && (down ? -1 : 1) * compare(a[key], b[key])) || compare(a.name, b.name),
  );
}

/** The entries in runs under one heading: `[{ heading, entries }]`. */
function sections(entries) {
  const out = [];
  let last;
  for (const entry of entries) {
    const key = JSON.stringify(entry.heading);
    if (key !== last) out.push({ heading: entry.heading, entries: [] });
    last = key;
    out.at(-1).entries.push(entry);
  }
  return out;
}

/**
 * A table of contents of sections: `[{ title, level, section, count }]`. A part that only
 * holds chapters leads to the first of them, and has no count.
 */
function contents(sections) {
  const out = [];
  let above = [];
  sections.forEach(({ heading, entries }, section) => {
    if (!heading) return;
    const own = heading.length - 1;
    const shared = heading.findIndex((title, i) => title !== above[i]);
    for (let level = shared < 0 ? own : shared; level <= own; level++) {
      out.push({ title: heading[level], level, section, count: level === own ? entries.length : null });
    }
    above = heading;
  });
  return out;
}

const block = (entry) => `\`\`\`flor\n${entry.citation}\n\`\`\`\n`;
/** A link to a source, with its text left for the writer. */
const sourceLink = (book) => `[](flor:source/${book.id})`;
const authorLink = (author) => `[](flor:author/${author.id})`;
const noteName = (file) => file.replace(/^.*\//, "").replace(/\.(md|markdown)$/i, "");

/** What can be inside a line, each with what it becomes: `[tag, props, ...children]` or text. */
const INLINE = [
  [/(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)/, (m) => ["code", {}, m[2].trim()]],
  [/\\([!-/:-@[-`{-~])/, (m) => m[1]],
  [/!?\[\[(?:[^\]|]*\|)?([^\]]*)\]\]/, (m) => ["span", { class: "wiki" }, m[1]]],
  [/!?\[((?:\\.|[^\]\\])*)\]\(<?([^()\s>]*(?:\([^()\s]*\)[^()\s>]*)*)>?(?:\s+"[^"]*")?\)/, (m) => ["a", { href: m[2] }, ...inline(m[1])]],
  [/https?:\/\/[^\s<>]*[^\s<>.,;:!?)\]'"]/, (m) => ["a", { href: m[0] }, m[0]]],
  [/(\*\*|__)(?=\S)(.+?)(?<=\S)\1(?!\*)/, (m) => ["strong", {}, ...inline(m[2])]],
  [/==(?=\S)(.+?)(?<=\S)==/, (m) => ["mark", {}, ...inline(m[1])]],
  [/~~(?=\S)(.+?)(?<=\S)~~/, (m) => ["s", {}, ...inline(m[1])]],
  [/\*(?=[^\s*])(.+?)(?<=[^\s*])\*(?!\*)|(?<![\p{L}\p{N}_])_(?=[^\s_])(.+?)(?<=[^\s_])_(?![\p{L}\p{N}_])/u, (m) => ["em", {}, ...inline(m[1] ?? m[2])]],
];
function inline(text) {
  const out = [];
  while (text) {
    let first;
    for (const [pattern, make] of INLINE) {
      const m = pattern.exec(text);
      if (m && (!first || m.index < first.m.index)) first = { m, make };
    }
    if (!first) break;
    if (first.m.index) out.push(text.slice(0, first.m.index));
    out.push(first.make(first.m));
    text = text.slice(first.m.index + first.m[0].length);
  }
  if (text) out.push(text);
  return out;
}

const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(?:\[(.)\]\s+)?(.*)$/;
const FENCE = /^\s*(`{3,}|~{3,})\s*([^\s`]*)[^`]*$/;
const indent = (line) => line.match(/^\s*/)[0].replaceAll("\t", "    ").length;
const unindent = (line, by) => {
  let at = 0;
  for (let width = 0; width < by && /\s/.test(line[at] ?? ""); at++) width += line[at] === "\t" ? 4 : 1;
  return line.slice(at);
};

/**
 * The Markdown people write in notes, as elements: `[tag, props, ...children]`. A `flor` block
 * becomes `["flor", {}, ...ids]`. What it doesn't know, such as a table, stays as it is written.
 */
function markdown(text) {
  const lines = text.split("\n");
  const out = [];
  let i = 0;
  const starts = (line) => /^\s*(#{1,6}\s|>|([-*_])(\s*\2){2,}\s*$|\|)/.test(line) || ITEM.test(line) || FENCE.test(line);
  const take = (goes) => {
    const from = i;
    while (i < lines.length && goes(lines[i])) i++;
    return lines.slice(from, i);
  };
  while (i < lines.length) {
    const line = lines[i];
    const fence = line.match(FENCE);
    const heading = line.match(/^\s*(#{1,6})\s+(.*?)(?:\s+#+)?\s*$/);
    if (!line.trim()) i++;
    else if (fence) {
      i++;
      const closes = (l) => l.trim().length >= fence[1].length && [...l.trim()].every((c) => c === fence[1][0]);
      const code = take((l) => !closes(l));
      i++;
      if (fence[2] === "flor") out.push(["flor", {}, ...code.map((l) => l.trim()).filter(Boolean)]);
      else out.push(["pre", {}, code.join("\n")]);
    } else if (heading) {
      i++;
      out.push([`h${Math.min(6, heading[1].length + 3)}`, {}, ...inline(heading[2])]);
    } else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      i++;
      out.push(["hr", {}]);
    } else if (/^\s*>/.test(line)) {
      const inner = take((l) => /^\s*>/.test(l)).map((l) => l.replace(/^\s*> ?/, ""));
      const callout = inner[0].match(/^\[!([\w-]+)\][+-]?\s*(.*)$/);
      if (callout) inner[0] = `**${callout[2] || callout[1]}**\n`;
      out.push(["blockquote", callout ? { class: "callout" } : {}, ...markdown(inner.join("\n"))]);
    } else if (/^\s*\|/.test(line)) {
      out.push(["pre", {}, take((l) => /^\s*\|/.test(l)).join("\n")]);
    } else if (ITEM.test(line)) {
      const base = indent(line);
      const ordered = /\d/.test(line.match(ITEM)[2]);
      const items = [];
      while (i < lines.length) {
        const m = lines[i].match(ITEM);
        if (!m || indent(lines[i]) > base + 1 || indent(lines[i]) < base || /\d/.test(m[2]) !== ordered) break;
        i++;
        // What belongs to an item is indented, or goes on right below it.
        let blank = false;
        const more = take((l) => {
          if (!l.trim()) return (blank = true);
          return indent(l) > base + 1 || (!blank && !starts(l));
        });
        const by = indent(more.find((l) => l.trim() && indent(l) > base) ?? "");
        const inside = markdown([m[4], ...more.map((l) => unindent(l, by))].join("\n"));
        // A single line of text needs no paragraph.
        if (inside[0]?.[0] === "p") inside.splice(0, 1, ...inside[0].slice(2));
        const task = m[3] && ["span", { class: "task" }, m[3] === " " ? "☐ " : "☑ "];
        items.push(["li", task ? { class: "todo" } : {}, ...(task ? [task] : []), ...inside]);
      }
      const start = ordered ? Number.parseInt(line.match(ITEM)[2], 10) : 1;
      out.push([ordered ? "ol" : "ul", start === 1 ? {} : { start }, ...items]);
    } else {
      i++;
      const words = [line, ...take((l) => l.trim() && !starts(l))].map((l) => l.trim());
      out.push(["p", {}, ...words.flatMap((l, n) => (n ? [["br", {}], ...inline(l)] : inline(l)))]);
    }
  }
  return out;
}

/** Whether a line only names what it links to, as one in a note's properties does. */
const onlyLinks = (line) => /^(?:[\w-]+:|-)\s*["']?(?:\[[^\]]*\]\([^()\s]*\)|flor:\S+)["']?$/.test(line.trim());

/** A line of Markdown as it reads: links as their text, no heading, list or bold marks. */
function plain(line) {
  return line
    .replace(/^[\s>]*(?:#{1,6}\s+|[-*+]\s+(?:\[.\]\s+)?)?/, "")
    .replace(/!?\[\[(?:[^\]|]*\|)?([^\]]*)\]\]/g, "$1")
    .replace(/!?\[((?:\\.|[^\]\\])*)\]\([^()\s]*\)/g, (_, text) => text.replace(/\\(.)/g, "$1"))
    .replace(/(\*\*|__|==)(?=\S)(.+?)(?<=\S)\1/g, "$2");
}
const head = (text) => (text.length > LEAD ? `${text.slice(0, LEAD)}…` : text);
const tail = (text) => (text.length > LEAD ? `…${text.slice(-LEAD)}` : text);

/** Where a click on a note goes: to Obsidian if it is in a vault, or else to the file. */
function noteLink(notes, file) {
  const path = `${notes.folder}/${file}`;
  return notes.obsidian
    ? `obsidian://open?path=${encodeURIComponent(path)}`
    : `file://${path.split("/").map(encodeURIComponent).join("/")}`;
}

const count = (n, one, many = `${one}s`) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

function start() {
  const data = JSON.parse(document.getElementById("data").textContent);
  const books = data.books.map(prepare);
  const authors = data.authors.map(prepareAuthor);
  const $ = (id) => document.getElementById(id);
  const main = $("main");
  /** `view` is a tab, or the ID of the source or author shown. */
  const state = { view: "sources", filter: "all", query: "" };
  const TABS = {
    sources: {
      label: "Sources",
      find: "Filter by title, author or kind",
      columns: [["name", "Title"], ["by", "Author"], ["highlights", "Highlights"], ["notes", "Notes"], ["latest", "Last highlighted"]],
    },
    authors: {
      label: "Authors",
      find: "Filter by name or kind",
      columns: [["name", "Name"], ["sources", "Sources"], ["highlights", "Highlights"], ["notes", "Notes"], ["created", "First noted"]],
    },
  };
  /** What each tab is filtered and sorted by, and how far down it was read. */
  const lists = {};
  for (const tab of Object.keys(TABS)) lists[tab] = { find: "", sort: "highlights", down: true, top: 0 };

  // By every ID the notes use, old ones included.
  const [entryOf, bookOf, authorOf] = [new Map(), new Map(), new Map()];
  for (const author of authors) for (const id of [author.id, ...author.references.map((r) => r.id)]) authorOf.set(id.toLowerCase(), author);
  for (const book of books) {
    for (const id of [book.id, book.calibre_uuid, ...book.references.map((r) => r.id)]) {
      if (id) bookOf.set(id.toLowerCase(), book);
    }
    for (const e of book.entries) for (const id of [e.id, ...e.references.map((r) => r.id)]) entryOf.set(id, e);
  }

  function el(tag, props = {}, ...children) {
    const made = document.createElement(tag);
    for (const [name, value] of Object.entries(props)) {
      if (name.startsWith("on")) made.addEventListener(name.slice(2), value);
      else if (value != null) made.setAttribute(name, value);
    }
    made.append(...children.filter((c) => c != null));
    return made;
  }

  const nameOf = ({ name, short_title: short, title }) => name ?? short ?? title;
  /** The source or author on this page that a `flor:` link means. */
  function linked(href) {
    const [, kind, id] = href.match(/^flor:(source|author)\/([0-9a-f-]{36})$/i) ?? [];
    return id && (kind.toLowerCase() === "author" ? authorOf : bookOf).get(id.toLowerCase());
  }

  let quiet;
  function say(text) {
    $("said").textContent = text;
    clearTimeout(quiet);
    quiet = setTimeout(() => ($("said").textContent = ""), 1800);
  }

  async function copy(text, what) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const box = el("textarea", { class: "hidden" });
      box.value = text;
      document.body.append(box);
      box.select();
      const copied = document.execCommand("copy");
      box.remove();
      if (!copied) return say("The browser didn't allow copying");
    }
    say(`${what} copied`);
  }

  /** A small copy icon; `what` is what it copies, such as "Citation". */
  function copyButton(text, what) {
    const icon = $("copy-icon").content.cloneNode(true);
    const label = `Copy ${what.toLowerCase()}`;
    return el("button", { type: "button", class: "icon", title: label, "aria-label": label, onclick: () => copy(text, what) }, icon);
  }

  /** A small icon that opens the book in calibre; nothing if calibre doesn't have it. */
  const openLink = (href, label) =>
    href && el("a", { href, class: "icon", title: label, "aria-label": label }, $("open-icon").content.cloneNode(true));
  const openHere = ({ open }) => openLink(open, open?.includes("open_at=") ? "Open the book here, in calibre" : "Open the book in calibre");

  const quote = (text) => el("blockquote", { class: "text" }, text);

  /** Elements for what `markdown` gives. */
  function build(node) {
    if (typeof node === "string") return node;
    const [tag, props, ...children] = node;
    if (tag === "flor") {
      const cited = children.map((line) => {
        const entry = entryOf.get(line.split(/\s/)[0]);
        if (!entry) return el("p", { class: "unknown" }, line);
        const passage = entry.text ? quote(entry.text) : el("p", {}, entry.note);
        const open = openHere(entry);
        if (open) passage.append(" ", open);
        return passage;
      });
      return el("div", {}, ...cited);
    }
    if (tag === "a") {
      const to = linked(props.href);
      if (to) return el("a", { href: `#${to.id}` }, ...(children.length ? children.map(build) : [nameOf(to)]));
      // Nothing else may be opened, least of all a script.
      if (!/^(https?|mailto|obsidian|calibre):/i.test(props.href)) return el("span", {}, ...children.map(build));
    }
    return el(tag, props, ...children.map(build));
  }

  function drawNote(note) {
    const opens = data.notes.obsidian ? "Open in Obsidian" : "Open the file";
    return el(
      "article",
      { class: "own" },
      el("h3", {}, el("a", { href: noteLink(data.notes, note.file), title: `${opens}: ${note.file}` }, noteName(note.file)), note.pos && el("span", { class: "pos" }, note.pos)),
      el("div", { class: "prose" }, ...markdown(note.text).map(build)),
    );
  }

  /** The notes that refer to a source or an author, with the text around their links to it. */
  function drawReferring(files) {
    const items = files.map(({ file, links, cites }) =>
      el(
        "li",
        {},
        el("a", { href: noteLink(data.notes, file), title: file }, file.replace(/\.(md|markdown)$/i, "")),
        cites ? el("span", { class: "facts" }, `cites ${count(cites, "highlight")}`) : null,
        ...links.filter((r) => !onlyLinks(r.text)).map((r) => el("p", {}, head(around(r.text)))),
      ),
    );
    return el("section", { class: "cited" }, el("ul", {}, ...items));
  }

  /** A line of a note as it reads, where a link without text has the name of what it links to. */
  const around = (line) =>
    plain(line.replace(/\[\]\(<?(flor:[^()\s>]*)>?\)/gi, (link, href) => {
      const to = linked(href);
      return to ? nameOf(to) : link;
    }));

  function drawCiting(references) {
    if (!references.length) return null;
    const items = references.map((r) =>
      el(
        "li",
        {},
        el("a", { href: noteLink(data.notes, r.file), title: `${r.file}, line ${r.line}` }, r.file.replace(/\.(md|markdown)$/i, "")),
        r.before && el("p", {}, tail(around(r.before))),
        el("p", { class: "here" }, "[this highlight]"),
        r.after && el("p", {}, head(around(r.after))),
      ),
    );
    const files = new Set(references.map((r) => r.file)).size;
    return el("section", { class: "cited" }, el("h3", {}, `Cited in ${count(files, "note")}`), el("ul", {}, ...items));
  }

  function drawEntry(entry) {
    return el(
      "article",
      { class: "entry" },
      entry.text && quote(entry.text),
      hasNote(entry) ? el("p", { class: "note" }, entry.note) : null,
      el(
        "div",
        { class: "meta" },
        el("span", {}, entry.day ?? "No date"),
        entry.type === "note" ? el("span", {}, "Note without a highlight") : null,
        el("span", { class: "icons" }, copyButton(block(entry), "Citation"), openHere(entry)),
      ),
      drawCiting(entry.references),
    );
  }

  function drawBook({ book, entries, notes }) {
    const withNote = entries.filter(hasNote).length;
    const by = names(book);
    const facts = [
      count(entries.length, "highlight"),
      withNote && `${withNote} with a note`,
      notes.length && `${count(notes.length, "note")} about it`,
    ];
    return el(
      "header",
      { class: "book" },
      el("h1", {}, book.title, " ", copyButton(sourceLink(book), "Link to this source"), openLink(book.open, "Show in calibre")),
      el("p", { class: "by" }, ...by, by.length ? " · " : null, facts.filter(Boolean).join(" · ")),
    );
  }

  function drawAuthor({ author, sources, notes }) {
    const facts = [
      author.kind && author.kind[0].toUpperCase() + author.kind.slice(1),
      count(sources.length, "source"),
      notes.length && `${count(notes.length, "note")} about them`,
      author.created && `first noted ${author.created}`,
    ];
    return el(
      "header",
      { class: "book" },
      el("h1", {}, author.name, " ", copyButton(authorLink(author), "Link to this author")),
      el("p", { class: "by" }, facts.filter(Boolean).join(" · ")),
    );
  }

  /** What an author made. */
  function drawMade(sources) {
    const items = sources.map((found) => {
      const facts = [found.entries.length && count(found.entries.length, "highlight"), notesOf(found) && count(notesOf(found), "note")];
      return el(
        "li",
        {},
        el("a", { href: `#${found.book.id}` }, found.book.title),
        el("span", { class: "facts" }, facts.filter(Boolean).join(" · ")),
      );
    });
    return el("section", { class: "cited" }, el("ul", {}, ...items));
  }

  const row = (title, n, props) =>
    el(
      "button",
      { type: "button", ...props },
      el("span", {}, title),
      n == null ? null : el("span", { class: "count" }, n.toLocaleString("en")),
    );

  /** What to show when nothing in the chosen source or author matches: the sources that do. */
  function drawElsewhere(selected) {
    const author = authorOf.get(state.view);
    const name = author?.name ?? bookOf.get(state.view)?.title;
    if (!selected.length) return [el("h1", {}, name), el("p", { class: "empty" }, "Nothing in any source matches. Try fewer words or another filter.")];
    const items = selected.map(({ book, entries, notes }) =>
      el("li", {}, el("a", { href: `#${book.id}` }, `${book.short_title ?? book.title} (${(entries.length + notes.length).toLocaleString("en")})`)),
    );
    return [
      el("h1", {}, name),
      el("p", { class: "empty" }, `Nothing ${author ? "by this author" : "in this source"} matches. These sources have matches:`),
      el("ul", { class: "elsewhere" }, ...items),
    ];
  }

  const figure = ([label, n]) => el("div", {}, el("dt", {}, label), el("dd", {}, n.toLocaleString("en")));
  /** The figures above a list: of what it shows. */
  const FIGURES = {
    sources: (rows) => [
      ["Sources", rows.length],
      ["Highlights", sum(rows, (r) => r.highlights)],
      ["With a note", sum(rows, (r) => r.withNote)],
      ...(data.notes ? [["Cited in notes", sum(rows, (r) => r.cited)]] : []),
    ],
    authors: (rows) => [
      ["Authors", rows.length],
      ["With highlights", rows.filter((r) => r.highlights).length],
      ...(data.notes ? [["Linked from notes", rows.filter((r) => r.notes).length]] : []),
    ],
  };

  const MANY = 3;
  /** The names of a source's authors, each a link if they have a page. */
  function names(book, most = Infinity) {
    const shown = book.authors.slice(0, most).flatMap((name, i) => {
      const author = authorOf.get(book.author_ids[i]);
      return [...(i ? [", "] : []), author ? el("a", { href: `#${author.id}` }, author.name) : name];
    });
    const more = book.authors.length - most;
    return more > 0 ? [...shown, ` and ${more} more`] : shown;
  }

  function cell(key, value, item) {
    if (key === "name") {
      const kind = item.kind && el("span", { class: "facts" }, item.kind);
      return el("th", { scope: "row" }, el("a", { href: `#${item.id}` }, value), kind || null);
    }
    if (key === "by") return el("td", { class: "by" }, ...names(item, MANY));
    if (typeof value === "number") return el("td", { class: value ? "number" : "number zero" }, value.toLocaleString("en"));
    return el("td", { class: "day" }, value ?? "");
  }

  /** The whole list of a tab: figures, a filter and a table. Typing in the filter only draws the rest anew. */
  function drawList(tab, rows) {
    const list = lists[tab];
    const { label, find, columns } = TABS[tab];
    const figures = el("dl", { class: "figures" });
    const table = el("table");
    const fill = () => {
      const shown = sortRows(rows.filter((r) => matches(r.item, list.find)), list.sort, list.down);
      figures.replaceChildren(...FIGURES[tab](shown).map(figure));
      const heads = columns.map(([key, title]) => {
        const sorted = key === list.sort;
        const choose = () => {
          // Numbers and days start with the most, names with A.
          Object.assign(list, { sort: key, down: sorted ? !list.down : !["name", "by"].includes(key) });
          fill();
          table.querySelector(`[data-key="${key}"]`).focus({ preventScroll: true });
        };
        const props = { scope: "col", class: key, "aria-sort": sorted ? (list.down ? "descending" : "ascending") : null };
        return el("th", props, el("button", { type: "button", "data-key": key, onclick: choose }, title));
      });
      const body = shown.map((r) => el("tr", {}, ...columns.map(([key]) => cell(key, r[key], r.item))));
      table.replaceChildren(el("thead", {}, el("tr", {}, ...heads)), el("tbody", {}, ...body));
      table.hidden = !shown.length;
      none.hidden = Boolean(shown.length);
    };
    const none = el("p", { class: "empty" }, "Nothing matches. Try fewer words or another filter.");
    const input = el("input", {
      type: "search",
      placeholder: find,
      "aria-label": find,
      autocomplete: "off",
      spellcheck: "false",
      oninput: () => {
        list.find = input.value;
        fill();
      },
      onkeydown: (event) => {
        if (event.key === "Enter") table.querySelector("tbody a")?.click();
      },
    });
    input.value = list.find;
    fill();
    const made = new Date(data.made).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
    main.replaceChildren(
      el("section", { class: "list" }, el("h1", { class: "hidden" }, label), figures, el("div", { class: "field" }, input), table, none,
        el("p", { class: "made" }, `As of ${made}. Run flor browse to bring it up to date.`)),
    );
    $("contents").replaceChildren();
    headings = [];
  }

  let headings = [];
  function drawMain(selected, made) {
    const author = authorOf.get(state.view);
    const chosen = author
      ? selectAuthor(author, made, state.filter, state.query)
      : selected.find((b) => b.book.id === state.view);
    headings = [];
    const none = author && (state.query.trim() || state.filter !== "all") && !chosen.notes.length && !chosen.sources.length;
    if (!chosen || none) {
      main.replaceChildren(...drawElsewhere(selected));
      $("contents").replaceChildren();
      return;
    }
    const parts = [author ? drawAuthor(chosen) : drawBook(chosen)];
    const rows = [];
    /** Adds something to read, and a row in the contents that leads to it. */
    const add = (part, title, level, n) => {
      const at = headings.push(part) - 1;
      parts.push(part);
      if (title) rows.push(contentsRow({ title, level, section: at, count: n }, true));
    };
    if (chosen.notes.length) {
      const title = `Notes about this ${author ? "author" : "source"}`;
      add(el("h2", {}, title), title, 0, chosen.notes.length);
      for (const note of chosen.notes) add(drawNote(note), noteName(note.file), 1);
    }
    if (author && chosen.sources.length) {
      add(el("h2", {}, "Sources"), "Sources", 0, chosen.sources.length);
      parts.push(drawMade(chosen.sources));
    }
    const files = chosen.referring;
    if (files.length) {
      const title = `${chosen.notes.length ? "Other notes" : "Notes"} that refer to ${author ? "them" : "it"}`;
      add(el("h2", {}, title), title, 0, files.length);
      parts.push(drawReferring(files));
    }
    const runs = sections(chosen.entries ?? []);
    // Highlights without chapters still need to be set apart from what is above.
    if (parts.length > 1 && runs.length && !runs[0].heading) add(el("h2", {}, "Highlights"), "Highlights", 0, runs[0].entries.length);
    const first = headings.length;
    for (const { heading, entries } of runs) {
      const within = heading?.slice(0, -1).join(" › ");
      const title = heading && el("h2", {}, within ? el("span", { class: "within" }, within) : null, heading.at(-1));
      headings.push(title);
      if (title) parts.push(title);
      parts.push(...entries.map(drawEntry));
    }
    if (parts.length === 1) parts.push(el("p", { class: "empty" }, author ? "No sources or notes yet." : "No highlights or notes yet."));
    main.replaceChildren(...parts);
    rows.push(...contents(runs).map((c) => contentsRow({ ...c, section: first + c.section }, c.count != null)));
    $("contents").replaceChildren(...(rows.length ? [el("h2", {}, "On this page"), ...rows] : []));
  }

  const contentsRow = ({ title, level, section, count: n }, own) =>
    row(title, n, {
      style: `--level: ${level}`,
      "data-section": section,
      "data-own": own ? "" : null,
      onclick: () => headings[section].scrollIntoView(),
    });

  /** Marks the section being read in the contents. */
  function follow() {
    const top = main.getBoundingClientRect().top + 48;
    const now = headings.findLastIndex((h) => h && h.getBoundingClientRect().top <= Math.max(top, 48));
    for (const b of $("contents").querySelectorAll("button")) {
      const here = "own" in b.dataset && Number(b.dataset.section) === now;
      if (here === (b.getAttribute("aria-current") === "true")) continue;
      b.setAttribute("aria-current", here);
      if (here) b.scrollIntoView({ block: "nearest" });
    }
  }

  function drawTabs(sizes) {
    const open = TABS[state.view] ? state.view : authorOf.has(state.view) ? "authors" : "sources";
    $("tabs").replaceChildren(
      ...Object.entries(TABS).map(([tab, { label }]) =>
        el("a", { href: `#${tab}`, "aria-current": tab === open ? (tab === state.view ? "page" : "true") : null }, label, " ", el("span", { class: "count" }, sizes[tab].toLocaleString("en"))),
      ),
    );
    const filters = Object.entries(FILTERS).filter(([, f]) => data.notes || !f.needsNotes);
    $("filters").replaceChildren(
      ...filters.map(([name, f]) => {
        const choose = () => {
          change({ filter: name });
          $("filters").querySelector('[aria-pressed="true"]').focus({ preventScroll: true });
        };
        return el("button", { type: "button", "aria-pressed": state.filter === name, onclick: choose }, f.label);
      }),
    );
  }

  function draw() {
    const { view, filter, query } = state;
    const selected = select(books, filter, query);
    const made = byAuthor(selected);
    const all = filter === "all" && !query.trim();
    const people = authors.map((a) => selectAuthor(a, made, filter, query)).filter((a) => all || a.sources.length || a.notes.length);
    drawTabs({ sources: selected.length, authors: people.length });
    if (view === "sources") drawList(view, selected.map(sourceRow));
    else if (view === "authors") drawList(view, people.map(authorRow));
    else drawMain(selected, made);
    main.scrollTop = 0;
    follow();
    document.title = TABS[view]?.label ?? authorOf.get(view)?.name ?? bookOf.get(view)?.title;
  }

  function change(what) {
    Object.assign(state, what);
    draw();
  }

  /** What is shown is in the address, so Back works and a reload stays on it. */
  function read() {
    if (lists[state.view]) lists[state.view].top = main.scrollTop;
    const id = location.hash.slice(1);
    change({ view: Object.hasOwn(TABS, id) ? id : (authorOf.get(id) ?? bookOf.get(id))?.id ?? "sources" });
    main.scrollTop = lists[state.view]?.top ?? 0;
  }

  $("search").addEventListener("input", (event) => change({ query: event.target.value }));
  for (const scrolled of [main, window]) scrolled.addEventListener("scroll", follow, { passive: true });
  addEventListener("keydown", (event) => {
    if (event.key === "/" && !event.target.closest("input")) {
      event.preventDefault();
      $("search").focus();
    }
  });
  addEventListener("hashchange", read);
  read();
}

if (typeof document !== "undefined") start();
else module.exports = { prepare, prepareAuthor, select, byAuthor, selectAuthor, sourceRow, authorRow, sortRows, onlyLinks, matches, sections, contents, referring, block, sourceLink, inline, markdown, plain, noteLink };
