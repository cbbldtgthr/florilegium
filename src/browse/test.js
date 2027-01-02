// Tests the page's own logic, without a browser.
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { prepare, select, matches, sections, contents, referring, block, sourceLink, inline, markdown, plain, noteLink } = require("./script.js");

const entry = (extra = {}) => ({ chapter: [], text: "", note: null, placed: true, references: [], ...extra });
const book = (entries, extra = {}) => prepare({ title: "The Orchard Ledger", short_title: null, authors: [], entries, notes: [], references: [], ...extra });

test("a highlight without a chapter takes the one around it, if that is clear", () => {
  const [rings, bees] = [["Part One", "Rings"], ["Bees"]];
  const entries = [rings, [], rings, [], bees, []].map((chapter) => entry({ chapter }));
  const unplaced = entry({ placed: false });
  const unknown = ["Chapter unknown"];
  assert.deepEqual(
    book([...entries, unplaced]).entries.map((e) => e.heading),
    [rings, rings, rings, unknown, bees, unknown, ["Place in the book unknown"]],
  );
  assert.equal(book([entry()]).entries[0].heading, null);
});

test("a search needs every word, in any case and without accents", () => {
  const books = [book([entry({ text: "Un café d’hiver" }), entry({ note: "Winter cafe" })])];
  const found = (query) => select(books, "all", query).flatMap((b) => b.entries).length;
  assert.equal(found("CAFE"), 2);
  assert.equal(found("café d'hiver"), 1);
  // A source is found by its own title and author, not through its highlights.
  assert.equal(found("orchard"), 0);
  assert.equal(matches(book([], { authors: ["Mára Penn"] }), "penn mara orch"), true);
  assert.equal(matches(book([]), "penn"), false);
  assert.equal(found("nothing"), 0);
});

test("the filters tell what has a note and what is cited", () => {
  const cited = [{}];
  const books = [book([entry(), entry({ note: " " }), entry({ note: "n" }), entry({ note: "n", references: cited }), entry({ references: cited })])];
  const count = (filter) => select(books, filter, "").flatMap((b) => b.entries).length;
  assert.deepEqual(["all", "note", "cited", "todo"].map(count), [5, 2, 2, 1]);
  // One that notes link to, without highlights.
  const linked = book([], { references: [{ file: "A.md" }] });
  const shown = (filter, query = "") => select([linked], filter, query).length;
  assert.deepEqual([shown("all"), shown("note"), shown("cited"), shown("todo"), shown("all", "x")], [1, 0, 1, 0, 0]);
});

test("notes about a source are searched, and show without a filter on highlights", () => {
  const books = [book([entry()], { notes: [{ file: "Orchard/Frost.md", pos: null, text: "Pears fall" }] })];
  const notes = (filter, query) => select(books, filter, query).flatMap((b) => b.notes).length;
  assert.deepEqual([notes("all", ""), notes("all", "pears"), notes("all", "frost"), notes("all", "plum"), notes("note", "")], [1, 1, 1, 0, 0]);
});

test("every other note that refers to a source is listed once", () => {
  const at = (...files) => ({ references: files.map((file) => ({ file })) });
  const b = book([entry(at("B 10.md", "B 10.md")), entry(at("B 10.md", "B 2.md"))], { ...at("A.md", "B 2.md", "Own.md"), notes: [{ file: "Own.md", text: "" }] });
  assert.deepEqual(
    referring(b).map((r) => [r.file, r.links.length, r.cites]),
    [["A.md", 1, 0], ["B 2.md", 1, 1], ["B 10.md", 0, 2]],
  );
});

test("the contents list only what is shown, under the parts it is in", () => {
  const at = (...chapter) => entry({ chapter });
  const { entries } = book([at("One", "Rings"), at("One", "Rings"), at("One", "Frost"), at("Two"), at("Two", "Bees"), at("Two")]);
  const rows = (shown) => contents(sections(shown)).map((c) => [c.title, c.level, c.section, c.count]);
  assert.deepEqual(rows(entries), [
    ["One", 0, 0, null],
    ["Rings", 1, 0, 2],
    ["Frost", 1, 1, 1],
    ["Two", 0, 2, 1],
    ["Bees", 1, 3, 1],
    ["Two", 0, 4, 1],
  ]);
  assert.deepEqual(rows(entries.slice(2, 3)), [["One", 0, 0, null], ["Frost", 1, 0, 1]]);
  assert.deepEqual(rows(book([entry()]).entries), []);
});

test("a citation is a whole flor block", () => {
  assert.equal(block({ citation: "ID Orchard" }), "```flor\nID Orchard\n```\n");
});

test("a link to a source leaves its text to the writer", () => {
  assert.equal(sourceLink({ id: "ID" }), "[](flor:source/ID)");
});

test("a note reads as the Markdown it is", () => {
  const text = "# Rings\nOne\ntwo\n\n- a\n  - b\n- [x] c\n\n3. d\n\n> [!tip] Look\n> e\n\n```flor\nID1 Orchard\n\nID2 Orchard\n```\n| x |\n---";
  assert.deepEqual(markdown(text), [
    ["h4", {}, "Rings"],
    ["p", {}, "One", ["br", {}], "two"],
    ["ul", {}, ["li", {}, "a", ["ul", {}, ["li", {}, "b"]]], ["li", { class: "todo" }, ["span", { class: "task" }, "☑ "], "c"]],
    ["ol", { start: 3 }, ["li", {}, "d"]],
    ["blockquote", { class: "callout" }, ["p", {}, ["strong", {}, "Look"]], ["p", {}, "e"]],
    ["flor", {}, "ID1 Orchard", "ID2 Orchard"],
    ["pre", {}, "| x |"],
    ["hr", {}],
  ]);
  // Anything odd still ends, and loses nothing.
  for (const odd of ["```", "- ", "-", ">", "#", "1.", "|", "\t- x\n- y", "```flor\nID", "***", "- a\n\n\n  b\nc"]) markdown(odd);
});

test("marks inside a line are read, and other signs are left alone", () => {
  assert.deepEqual(inline("a **b *c*** `*d*` [[N|n]] 2 * 3 * 4 snake_case_name"), [
    "a ", ["strong", {}, "b ", ["em", {}, "c"]], " ", ["code", {}, "*d*"], " ", ["span", { class: "wiki" }, "n"], " 2 * 3 * 4 snake_case_name",
  ]);
  assert.deepEqual(inline("[](flor:source/X) https://example.org/a_b_c."), [
    ["a", { href: "flor:source/X" }], " ", ["a", { href: "https://example.org/a_b_c" }, "https://example.org/a_b_c"], ".",
  ]);
});

test("the text around a citation reads as it does in the note", () => {
  assert.equal(plain("## See [[On ink|ink]] and [a \\[b\\]](https://example.org)"), "See ink and a [b]");
  assert.equal(plain("> - [ ] a **bold** claim, 2 ** 3 and [[Plain]]"), "a bold claim, 2 ** 3 and Plain");
});

test("a note opens in Obsidian if it is in a vault", () => {
  const notes = { folder: "/my notes", obsidian: true };
  assert.equal(noteLink(notes, "a/b & c.md"), "obsidian://open?path=%2Fmy%20notes%2Fa%2Fb%20%26%20c.md");
  assert.equal(noteLink({ ...notes, obsidian: false }, "a/b.md"), "file:///my%20notes/a/b.md");
});
