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
  book.found = fold([book.title, book.short_title, ...book.authors].filter(Boolean).join("\n"));
  return book;
}

/** Whether something has every word of a query. */
function matches({ found }, query) {
  return fold(query)
    .split(/\s+/)
    .every((word) => found.includes(word));
}

/** Each book with the entries that pass the filter and the search. */
function select(books, filter, query) {
  const keeps = (e) => FILTERS[filter].keeps(e) && matches(e, query);
  // A source that only has links to it shows when those could be meant.
  const onlyLinks = ({ entries }) => !entries.length && !query.trim() && ["all", "cited"].includes(filter);
  return books
    .map((book) => ({ book, entries: book.entries.filter(keeps) }))
    .filter(({ book, entries }) => entries.length || onlyLinks(book));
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
  const state = { file: null, filter: "all", query: "" };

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

  async function copy(entry) {
    try {
      await navigator.clipboard.writeText(block(entry));
    } catch {
      // A browser can refuse this to a page opened from disk.
      const box = el("textarea", { class: "hidden" });
      box.value = block(entry);
      document.body.append(box);
      box.select();
      const copied = document.execCommand("copy");
      box.remove();
      if (!copied) return say("The browser didn't allow copying");
    }
    say("Citation copied");
  }

  function drawReferences(title, references) {
    if (!references.length) return null;
    const items = references.map((r) => {
      const name = r.file.replace(/\.(md|markdown)$/i, "");
      const own = r.kind === "source";
      return el(
        "li",
        {},
        el("a", { href: noteLink(data.notes, r.file), title: `${r.file}, line ${r.line}` }, name),
        r.before && el("p", {}, tail(plain(r.before))),
        own ? el("p", {}, head(plain(r.text))) : el("p", { class: "here" }, "[this highlight]"),
        r.after && el("p", {}, head(plain(r.after))),
      );
    });
    return el("section", { class: "cited" }, el("h3", {}, title), el("ul", {}, ...items));
  }

  function drawEntry(entry) {
    const passage = el(
      "div",
      {
        class: "passage",
        title: "Click to copy its citation",
        // Not when the click ends a selection of some words.
        onclick: () => getSelection().isCollapsed && copy(entry),
      },
      entry.text && el("blockquote", { class: "text" }, entry.text),
      hasNote(entry) ? el("p", { class: "note" }, entry.note) : null,
    );
    const files = new Set(entry.references.map((r) => r.file)).size;
    return el(
      "article",
      { class: "entry" },
      passage,
      el(
        "div",
        { class: "meta" },
        el("span", {}, entry.day ?? "No date"),
        entry.type === "note" ? el("span", {}, "Note without a highlight") : null,
        el("button", { type: "button", onclick: () => copy(entry) }, "Copy citation"),
      ),
      drawReferences(`Cited in ${count(files, "note")}`, entry.references),
    );
  }

  function drawBook({ book, entries }) {
    const notes = entries.filter(hasNote).length;
    const facts = [book.authors.join(", "), count(entries.length, "highlight"), notes && `${notes} with a note`];
    return el(
      "header",
      { class: "book" },
      el("h1", {}, book.title),
      el("p", { class: "by" }, facts.filter(Boolean).join(" · ")),
      drawReferences("Notes that link to the whole source", book.references),
    );
  }

  const row = (title, n, props) =>
    el(
      "button",
      { type: "button", ...props },
      el("span", {}, title),
      n == null ? null : el("span", { class: "count" }, n.toLocaleString("en")),
    );

  /** What to show when the chosen source has nothing that matches: the ones that do. */
  function drawElsewhere(selected) {
    const name = books.find((b) => b.file === state.file)?.title;
    if (!selected.length) return [el("p", { class: "empty" }, "No highlight in any source matches. Try fewer words or another filter.")];
    const items = selected.map(({ book, entries }) => {
      const label = `${book.short_title ?? book.title} (${entries.length.toLocaleString("en")})`;
      return el("li", {}, el("button", { type: "button", onclick: () => go(book.file) }, label));
    });
    return [
      el("h1", {}, name),
      el("p", { class: "empty" }, "Nothing in this source matches. These sources have matches:"),
      el("ul", { class: "elsewhere" }, ...items),
    ];
  }

  let headings = [];
  function drawMain(selected) {
    const chosen = selected.find((b) => b.book.file === state.file);
    headings = [];
    if (!chosen) {
      main.replaceChildren(...drawElsewhere(selected));
      $("contents").replaceChildren();
      return;
    }
    const parts = [drawBook(chosen)];
    const runs = sections(chosen.entries);
    for (const { heading, entries } of runs) {
      const within = heading?.slice(0, -1).join(" › ");
      const title = heading && el("h2", {}, within ? el("span", { class: "within" }, within) : null, heading.at(-1));
      headings.push(title);
      if (title) parts.push(title);
      parts.push(...entries.map(drawEntry));
    }
    main.replaceChildren(...parts);
    const rows = contents(runs).map(({ title, level, section, count: n }) =>
      row(title, n, {
        style: `--level: ${level}`,
        "data-section": section,
        "data-own": n == null ? null : "",
        onclick: () => headings[section].scrollIntoView(),
      }),
    );
    $("contents").replaceChildren(...(rows.length ? [el("h2", {}, "On this page"), ...rows] : []));
  }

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
      .map(({ book, entries }) =>
        row(book.short_title ?? book.title, entries.length, {
          "aria-current": state.file === book.file,
          "data-key": book.file,
          title: book.title,
          onclick: () => go(book.file),
        }),
      );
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
    document.title = books.find((b) => b.file === state.file)?.title ?? "Highlights";
  }

  function change(what) {
    Object.assign(state, what);
    draw();
  }

  /** The source is in the address, so Back works and a reload stays on it. */
  function go(file) {
    location.hash = encodeURIComponent(file);
  }
  function read() {
    const file = decodeURIComponent(location.hash.slice(1));
    change({ file: (books.find((b) => b.file === file) ?? books[0])?.file });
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
else module.exports = { prepare, select, matches, sections, contents, block, plain, noteLink };
