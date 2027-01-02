// Tests the page's own logic, without a browser.
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { prepare, select, matches, sections, contents, block, plain, noteLink } = require("./script.js");

const entry = (extra = {}) => ({ chapter: [], text: "", note: null, placed: true, references: [], ...extra });
const book = (entries, extra = {}) => prepare({ title: "The Orchard Ledger", short_title: null, authors: [], entries, ...extra });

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
  const shown = (filter, query = "") => select([book([])], filter, query).length;
  assert.deepEqual([shown("all"), shown("note"), shown("cited"), shown("todo"), shown("all", "x")], [1, 0, 1, 0, 0]);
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

test("the text around a citation reads as it does in the note", () => {
  assert.equal(plain("## See [[On ink|ink]] and [a \\[b\\]](https://example.org)"), "See ink and a [b]");
  assert.equal(plain("> - [ ] a **bold** claim, 2 ** 3 and [[Plain]]"), "a bold claim, 2 ** 3 and Plain");
});

test("a note opens in Obsidian if it is in a vault", () => {
  const notes = { folder: "/my notes", obsidian: true };
  assert.equal(noteLink(notes, "a/b & c.md"), "obsidian://open?path=%2Fmy%20notes%2Fa%2Fb%20%26%20c.md");
  assert.equal(noteLink({ ...notes, obsidian: false }, "a/b.md"), "file:///my%20notes/a/b.md");
});
