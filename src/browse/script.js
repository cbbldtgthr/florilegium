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
  book.found = fold([book.title, book.short_title, ...book.authors].filter(Boolean).join("\n"));
  return book;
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
    .filter((b) => b.entries.length || b.notes.length || b.referring.length);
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
  const $ = (id) => document.getElementById(id);
  const main = $("main");
  const state = { id: null, filter: "all", query: "" };

  // By every ID the notes use, old ones included.
  const [entryOf, bookOf] = [new Map(), new Map()];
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
      const book = bookOf.get(props.href.match(/^flor:source\/([0-9a-f-]{36})$/i)?.[1].toLowerCase());
      if (book) return el("a", { href: `#${book.id}` }, ...(children.length ? children.map(build) : [book.short_title ?? book.title]));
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

  /** The notes that refer to the source, with the text around their links to it. */
  function drawReferring(files) {
    const items = files.map(({ file, links, cites }) =>
      el(
        "li",
        {},
        el("a", { href: noteLink(data.notes, file), title: file }, file.replace(/\.(md|markdown)$/i, "")),
        cites ? el("span", { class: "facts" }, `cites ${count(cites, "highlight")}`) : null,
        ...links.map((r) => el("p", {}, head(around(r.text)))),
      ),
    );
    return el("section", { class: "cited" }, el("ul", {}, ...items));
  }

  /** A line of a note as it reads, where a link without text has the source's name. */
  const around = (line) =>
    plain(line.replace(/\[\]\(<?flor:source\/([0-9a-f-]{36})>?\)/gi, (link, id) => {
      const book = bookOf.get(id.toLowerCase());
      return book ? book.short_title ?? book.title : link;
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
    const facts = [
      book.authors.join(", "),
      count(entries.length, "highlight"),
      withNote && `${withNote} with a note`,
      notes.length && `${count(notes.length, "note")} about it`,
    ];
    return el(
      "header",
      { class: "book" },
      el("h1", {}, book.title, " ", copyButton(sourceLink(book), "Link to this source"), openLink(book.open, "Show in calibre")),
      el("p", { class: "by" }, facts.filter(Boolean).join(" · ")),
    );
  }

  const row = (title, n, props) =>
    el(
      "button",
      { type: "button", ...props },
      el("span", {}, title),
      n == null ? null : el("span", { class: "count" }, n.toLocaleString("en")),
    );

  const size = ({ entries, notes }) => entries.length + notes.length;

  /** What to show when the chosen source has nothing that matches: the ones that do. */
  function drawElsewhere(selected) {
    const name = books.find((b) => b.id === state.id)?.title;
    if (!selected.length) return [el("p", { class: "empty" }, "Nothing in any source matches. Try fewer words or another filter.")];
    const items = selected.map((found) => {
      const { book } = found;
      const label = `${book.short_title ?? book.title} (${size(found).toLocaleString("en")})`;
      return el("li", {}, el("button", { type: "button", onclick: () => go(book.id) }, label));
    });
    return [
      el("h1", {}, name),
      el("p", { class: "empty" }, "Nothing in this source matches. These sources have matches:"),
      el("ul", { class: "elsewhere" }, ...items),
    ];
  }

  let headings = [];
  function drawMain(selected) {
    const chosen = selected.find((b) => b.book.id === state.id);
    headings = [];
    if (!chosen) {
      main.replaceChildren(...drawElsewhere(selected));
      $("contents").replaceChildren();
      return;
    }
    const parts = [drawBook(chosen)];
    const rows = [];
    /** Adds something to read, and a row in the contents that leads to it. */
    const add = (part, title, level, n) => {
      const at = headings.push(part) - 1;
      parts.push(part);
      if (title) rows.push(contentsRow({ title, level, section: at, count: n }, true));
    };
    if (chosen.notes.length) {
      add(el("h2", {}, "Notes about this source"), "Notes about this source", 0, chosen.notes.length);
      for (const note of chosen.notes) add(drawNote(note), noteName(note.file), 1);
    }
    const files = chosen.referring;
    if (files.length) {
      const title = chosen.notes.length ? "Other notes that refer to it" : "Notes that refer to it";
      add(el("h2", {}, title), title, 0, files.length);
      parts.push(drawReferring(files));
    }
    const runs = sections(chosen.entries);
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

  function drawSide(selected) {
    const filters = Object.entries(FILTERS).filter(([, f]) => data.notes || !f.needsNotes);
    $("filters").replaceChildren(
      ...filters.map(([name, f]) => {
        const choose = () => change({ filter: name });
        return el("button", { type: "button", "aria-pressed": state.filter === name, "data-key": name, onclick: choose }, f.label);
      }),
    );
    const rows = selected
      .filter(({ book }) => matches(book, $("source").value))
      .map((found) => {
        const { book } = found;
        return row(book.short_title ?? book.title, size(found), {
          "aria-current": state.id === book.id,
          "data-key": book.id,
          title: book.title,
          onclick: () => go(book.id),
        });
      });
    $("books").replaceChildren(...(rows.length ? rows : [el("p", { class: "none" }, "No source matches.")]));
  }

  const chosen = () => select(books, state.filter, state.query);

  function draw() {
    const active = document.activeElement;
    const [list, key, top] = [active?.closest("#filters, #books")?.id, active?.dataset.key, $("books").scrollTop];
    const selected = chosen();
    drawSide(selected);
    drawMain(selected);
    $("books").scrollTop = top;
    // The button that was pressed has been drawn anew.
    if (list) [...$(list).children].find((b) => b.dataset.key === key)?.focus({ preventScroll: true });
    main.scrollTop = 0;
    follow();
    document.title = books.find((b) => b.id === state.id)?.title ?? "Highlights";
  }

  function change(what) {
    Object.assign(state, what);
    draw();
  }

  /** The source is in the address, so Back works and a reload stays on it. */
  function go(id) {
    location.hash = id;
  }
  function read() {
    const id = location.hash.slice(1);
    change({ id: (books.find((b) => b.id === id) ?? books[0])?.id });
  }

  $("search").addEventListener("input", (event) => change({ query: event.target.value }));
  $("source").addEventListener("input", () => drawSide(chosen()));
  $("source").addEventListener("keydown", (event) => {
    if (event.key === "Enter") $("books").querySelector("button")?.click();
  });
  for (const scrolled of [main, window]) scrolled.addEventListener("scroll", follow, { passive: true });
  addEventListener("keydown", (event) => {
    if (event.key === "/" && !event.target.closest("input")) {
      event.preventDefault();
      $("search").focus();
    }
  });
  addEventListener("hashchange", read);
  const made = new Date(data.made).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
  $("made").textContent = `As of ${made}. Run flor browse to bring it up to date.`;
  read();
}

if (typeof document !== "undefined") start();
else module.exports = { prepare, select, matches, sections, contents, referring, block, sourceLink, inline, markdown, plain, noteLink };
