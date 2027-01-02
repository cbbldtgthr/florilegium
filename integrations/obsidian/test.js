// Runs the plugin against a stand-in for Obsidian and a fake `flor`.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const Module = require("node:module");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");

class Plugin {}
class Any {}
const load = Module._load;
Module._load = (name, ...rest) =>
  name === "obsidian"
    ? { Plugin, FuzzySuggestModal: Any, ItemView: Any, Keymap: {}, Notice: Any, PluginSettingTab: Any, Setting: Any }
    : load(name, ...rest);
const FlorilegiumPlugin = require("./main.js");

/** The few element methods Obsidian adds that the plugin uses. */
class El {
  constructor(cls = "", text = "") {
    Object.assign(this, { cls, text, children: [] });
  }
  createEl(tag, { cls = tag, text } = {}) {
    this.children.push(new El(cls, text));
    return this.children.at(-1);
  }
  createDiv(options) {
    return this.createEl("div", options);
  }
  createSpan(options) {
    return this.createEl("span", options);
  }
  addEventListener(_, listener) {
    this.click = () => listener({ preventDefault() {}, stopPropagation() {} });
  }
  /** Every element of a class, at any depth. */
  all(cls) {
    return [...(this.cls === cls ? [this] : []), ...this.children.flatMap((c) => c.all(cls))];
  }
  empty() {
    this.children = [];
  }
  /** Every piece of text drawn, as [class, text]; a line of spans and links is one piece. */
  drawn() {
    if (this.cls === "flor-source") return [[this.cls, this.children.map((c) => c.text).join("")]];
    return [...(this.text ? [[this.cls, this.text]] : []), ...this.children.flatMap((c) => c.drawn())];
  }
}

const ORCHARD = "11111111-2222-4333-8444-555555555555";
const AUTHOR = "33333333-2222-4333-8444-555555555555";
const found = (id, extra = {}) => ({
  version: 1,
  queried: id,
  status: "found",
  id,
  book: { title: "The Orchard Ledger", id: ORCHARD },
  chapter: ["Part One", "Rings"],
  text: "The orchard keeps two ledgers",
  note: null,
  ...extra,
});
const missing = (id, status) => ({ version: 1, queried: id, status, book: null, chapter: [], text: null, note: null });

/** Draws a block with a flor that prints `clippings`, and returns what it drew and flor's arguments. */
async function draw(source, clippings, { exit = 0, stderr = "", settings = {} } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "flor-plugin-"));
  try {
    const out = clippings.map((c) => JSON.stringify(c) + "\n").join("");
    fs.writeFileSync(path.join(dir, "out"), out);
    fs.writeFileSync(path.join(dir, "err"), stderr);
    const flor = path.join(dir, "flor");
    fs.writeFileSync(
      flor,
      `#!/bin/sh\ncd "${dir}"\nprintf '%s\\n' "$@" > args\ncat out\ncat err >&2\nexit ${exit}\n`,
      { mode: 0o755 },
    );
    const plugin = new FlorilegiumPlugin();
    plugin.settings = { florPath: flor, archivePath: "/archive", libraryPath: "", ...settings };
    const shown = [];
    plugin.showReferences = (id) => shown.push(id);
    const el = new El();
    await plugin.draw(source, el);
    for (const action of el.all("flor-action")) action.click();
    const args = path.join(dir, "args");
    return { shown, drawn: el.drawn(), args: fs.existsSync(args) ? fs.readFileSync(args, "utf8").trim().split("\n") : null };
  } finally {
    fs.rmSync(dir, { recursive: true });
  }
}

test("draws the text, note, book and chapter of every cited highlight, from one run of flor", async () => {
  const { drawn, args } = await draw("-one The Orchard Ledger\n\n  two  The  Orchard Ledger \nthree\n", [
    found("-one"),
    found("two", { note: "Two books, one tree" }),
    found("three", { chapter: [] }),
  ]);
  assert.deepEqual(args, ["resolve", "--archive", "/archive", "--json", "--", "-one", "two", "three"]);
  assert.deepEqual(drawn, [
    ["blockquote", "The orchard keeps two ledgers"],
    ["flor-source", "The Orchard Ledger › Part One › Rings · cited in"],
    ["blockquote", "The orchard keeps two ledgers"],
    ["flor-note", "Two books, one tree"],
    ["flor-source", "The Orchard Ledger › Part One › Rings · cited in"],
    ["blockquote", "The orchard keeps two ledgers"],
    ["flor-source", "The Orchard Ledger · cited in"],
  ]);
});

test("IDs that don't resolve say so, and the others are still drawn", async () => {
  const { drawn } = await draw(
    "a Field Notes\nb\nc\nd The Orchard Ledger",
    [missing("a", "unknown"), missing("b", "deleted"), missing("c", "ambiguous"), found("d")],
    { exit: 1 },
  );
  assert.equal(drawn.length, 5);
  assert.match(drawn[0][1], /^No highlight has this ID: a Field Notes/);
  assert.match(drawn[1][1], /deleted.*: b/);
  assert.match(drawn[2][1], /More than one.*: c/);
  assert.equal(drawn[3][1], "The orchard keeps two ledgers");
});

test("a title that isn't the book's is reported next to the quote", async () => {
  const { drawn } = await draw("a Field Notes", [found("a")]);
  assert.equal(drawn[0][0], "flor-problem");
  assert.match(drawn[0][1], /“Field Notes”.*“The Orchard Ledger”/);
  assert.equal(drawn[1][0], "blockquote");
});

test("a book's short title will do too, and the full one is still shown", async () => {
  const book = { title: "The Orchard Ledger: A Year of Trees", short_title: "Orchard", id: ORCHARD };
  const { drawn } = await draw("a Orchard\nb The Orchard Ledger: A Year of Trees\nc The Orchard", [
    found("a", { book }),
    found("b", { book }),
    found("c", { book }),
  ]);
  assert.equal(drawn.filter(([cls]) => cls === "flor-problem").length, 1);
  assert.match(drawn.find(([cls]) => cls === "flor-problem")[1], /“The Orchard”/);
  assert.match(drawn[1][1], /^The Orchard Ledger: A Year of Trees/);
});

test("the panel says where a source can be opened", () => {
  const plugin = new FlorilegiumPlugin();
  const shown = (extra) => {
    const el = new El();
    const source = { authors: [], highlights: 1, open: null, web: null, calibre_uuid: null, ...extra };
    FlorilegiumPlugin.ReferencesPanel.prototype.drawSource.call({ plugin }, el, { status: "found", title: "Frost" }, source);
    return el.drawn().at(-1)[1];
  };
  assert.equal(shown({}), "1 highlight · not in calibre yet");
  assert.equal(shown({ calibre_uuid: ORCHARD }), "1 highlight · no longer in calibre");
  assert.equal(shown({ open: "calibre://x", calibre_uuid: ORCHARD }), "1 highlight · Open in calibre");
  assert.equal(shown({ web: "https://example.org" }), "1 highlight · not in calibre yet · Open on the web");
  assert.equal(shown({ web: "javascript:alert(1)" }), "1 highlight · not in calibre yet");
});

test("the panel shows an author with what they made, and a source leads to its authors", () => {
  const plugin = new FlorilegiumPlugin();
  const shown = [];
  plugin.showReferences = (id) => shown.push(id);
  const panel = { plugin };
  const { drawAuthor, drawSource } = FlorilegiumPlugin.ReferencesPanel.prototype;
  const el = new El();
  drawAuthor.call(panel, el, { name: "Mara Penn", kind: null, sources: [{ id: ORCHARD, title: "The Orchard Ledger" }] });
  assert.deepEqual(el.drawn(), [["h4", "Mara Penn"], ["flor-facts", "1 source"], ["flor-action", "The Orchard Ledger"]]);
  for (const action of el.all("flor-action")) action.click();
  const source = { authors: ["Mara Penn", "Ivo Stone"], author_ids: ["mara", null], highlights: 1 };
  const of = new El();
  drawSource.call(panel, of, { status: "found", title: "Frost" }, source);
  assert.equal(of.drawn()[1][1], "Mara Penn, Ivo Stone");
  for (const action of of.all("flor-action")) action.click();
  assert.deepEqual(shown, [ORCHARD, "mara"]);
});

test("when flor can't answer, the block shows why and what it cites", async () => {
  const problem = async (...args) => {
    const { drawn } = await draw(...args);
    assert.deepEqual(drawn.at(-1), ["pre", args[0]]);
    return drawn[0][1];
  };
  assert.match(await problem("a", [], { exit: 1, stderr: "cannot read /archive" }), /cannot read \/archive/);
  assert.match(await problem("a", [], { settings: { florPath: "/no/such/flor" } }), /ENOENT/);
  assert.match(await problem("a", [], { settings: { archivePath: "" } }), /settings/);
  assert.match(await problem("a", [found("a", { version: 2 })]), /version/);
});

test("a drawn highlight leads to the notes that refer to its source, and to it", async () => {
  const { shown } = await draw("old\nb", [
    found("old", { id: "new" }),
    found("b", { book: { title: "The Orchard Ledger" } }),
  ]);
  assert.deepEqual(shown, [ORCHARD, "new", "b"]);
});

test("only a click on a link to a source or author is caught, and only while the plugin is on", () => {
  const plugin = new FlorilegiumPlugin();
  const [shown, opened, cleanups] = [[], [], []];
  plugin.showReferences = (id) => shown.push(id);
  plugin.register = (cleanup) => cleanups.push(cleanup);
  const open = (...args) => opened.push(args);
  const win = { open };
  plugin.catchLinks(win);
  win.open(`flor:source/${ORCHARD.toUpperCase()}`, "_blank");
  win.open(`flor:author/${AUTHOR}`, "_blank");
  win.open("https://example.org", "_blank");
  win.open("flor:source/nonsense");
  assert.deepEqual(shown, [ORCHARD, AUTHOR]);
  assert.deepEqual(opened, [["https://example.org", "_blank"], ["flor:source/nonsense"]]);

  // Another plugin may have wrapped it since, and keeps calling ours.
  const ours = win.open;
  cleanups.forEach((c) => c());
  assert.equal(win.open, open);
  ours(`flor:source/${ORCHARD}`);
  assert.equal(shown.length, 2);
});

test("the panel shows a line around its link, with links reduced to their text", () => {
  const { aroundLink } = FlorilegiumPlugin;
  const link = `[Trees \\[2nd ed.\\]](flor:source/${ORCHARD})`;
  assert.deepEqual(aroundLink(`See ${link} and [a page](https://example.org).`, ORCHARD), [
    "See ",
    "Trees [2nd ed.]",
    " and a page.",
  ]);
  const [before, , after] = aroundLink("a".repeat(500) + link + "b".repeat(500), ORCHARD);
  assert.equal(before, `…${"a".repeat(120)}`);
  assert.equal(after, `${"b".repeat(120)}…`);
  assert.deepEqual(aroundLink(`I met [Mara](flor:author/${AUTHOR}).`, AUTHOR), ["I met ", "Mara", "."]);
  // Not a Markdown link, such as one in a note's properties.
  assert.deepEqual(aroundLink(`source: flor:source/${ORCHARD}`, ORCHARD), [`source: flor:source/${ORCHARD}`, "", ""]);
});
