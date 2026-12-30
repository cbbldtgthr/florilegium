// Runs the plugin against a stand-in for Obsidian and a fake `flor`.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const Module = require("node:module");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");

class Plugin {}
const load = Module._load;
Module._load = (name, ...rest) =>
  name === "obsidian" ? { Plugin, PluginSettingTab: class {}, Setting: class {} } : load(name, ...rest);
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
  empty() {
    this.children = [];
  }
  /** Every piece of text drawn, as [class, text]. */
  drawn() {
    return [...(this.text ? [[this.cls, this.text]] : []), ...this.children.flatMap((c) => c.drawn())];
  }
}

const found = (id, extra = {}) => ({
  version: 1,
  queried: id,
  status: "found",
  book: { title: "The Orchard Ledger" },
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
    plugin.settings = { florPath: flor, archivePath: "/archive", ...settings };
    const el = new El();
    await plugin.draw(source, el);
    const args = path.join(dir, "args");
    return { drawn: el.drawn(), args: fs.existsSync(args) ? fs.readFileSync(args, "utf8").trim().split("\n") : null };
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
    ["flor-source", "The Orchard Ledger › Part One › Rings"],
    ["blockquote", "The orchard keeps two ledgers"],
    ["flor-note", "Two books, one tree"],
    ["flor-source", "The Orchard Ledger › Part One › Rings"],
    ["blockquote", "The orchard keeps two ledgers"],
    ["flor-source", "The Orchard Ledger"],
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
