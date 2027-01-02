// Draws the highlights cited in a `flor` code block, one per line: the ID, then
// the book's title or short title. Only the ID counts; the title is for people, and is checked.
// A link to `flor:source/ID` or `flor:author/ID` cites a whole source or its author; a
// click on it shows that, and every note that refers to it, in a side panel. Everything comes from running
// `flor`; the archive and the calibre library are never read here.

const { execFile } = require("child_process");
const { homedir } = require("os");
const { FuzzySuggestModal, ItemView, Keymap, Notice, Plugin, PluginSettingTab, Setting } = require("obsidian");

const DEFAULT_SETTINGS = { florPath: "~/.cargo/bin/flor", archivePath: "", libraryPath: "" };
/** The version of flor's JSON shapes this plugin reads; the same for all of them. */
const JSON_VERSION = 1;
const PANEL = "florilegium-references";

const expandHome = (path) => path.trim().replace(/^~(?=\/|$)/, homedir());
const tidy = (title) => title.normalize().replace(/\s+/g, " ").trim();

/** The citations in a block: `[{ id, title }]`, where the title may be empty. */
function parseBlock(source) {
  return source
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const [, id, title] = line.match(/^(\S+)\s*(.*)$/);
      return { id, title };
    });
}

/** What is wrong with a citation, or null. */
function problemWith({ id, title }, clipping) {
  switch (clipping.status) {
    case "found": {
      const { title: actual, short_title: short } = clipping.book;
      if (!title || [actual, short ?? actual].some((t) => tidy(title) === tidy(t))) return null;
      return `This note says “${title}”, but the ID is for a highlight in “${actual}”. It may be the wrong ID.`;
    }
    case "deleted":
      return `This highlight was deleted from the archive: ${id} ${title}`;
    case "ambiguous":
      return `More than one highlight has this ID; run “flor check”: ${id} ${title}`;
    default:
      return `No highlight has this ID: ${id} ${title}`;
  }
}

/** The ID in a link to a whole source or an author, or null for any other link. */
function linkedIn(url) {
  return String(url).match(/^flor:(?:source|author)\/([0-9a-f-]{36})$/i)?.[1].toLowerCase() ?? null;
}

const LEAD = 120;
const unescape = (text) => text.replace(/\\(.)/g, "$1");
/** Markdown with its links reduced to their text. */
const withoutLinks = (text) => text.replace(/!?\[((?:\\.|[^\]\\])*)\]\([^()\s]*\)/g, (_, title) => unescape(title));
const shorten = (text) => (text.length > 2 * LEAD ? `${text.slice(0, 2 * LEAD)}…` : text);

/** A line cut down to what surrounds its link to a source or author: `[before, title, after]`. */
function aroundLink(line, id) {
  const link = new RegExp(`\\[((?:\\\\.|[^\\]\\\\])*)\\]\\(<?flor:(?:source|author)/${id}[^)]*\\)`, "i").exec(line);
  if (!link) return [shorten(withoutLinks(line)), "", ""];
  const before = withoutLinks(line.slice(0, link.index));
  const after = withoutLinks(line.slice(link.index + link[0].length));
  return [
    before.length > LEAD ? `…${before.slice(-LEAD)}` : before,
    unescape(link[1]),
    after.length > LEAD ? `${after.slice(0, LEAD)}…` : after,
  ];
}

class FlorilegiumPlugin extends Plugin {
  async onload() {
    this.settings = { ...DEFAULT_SETTINGS, ...(await this.loadData()) };
    this.addSettingTab(new FlorilegiumSettings(this.app, this));
    this.registerMarkdownCodeBlockProcessor("flor", (source, el) => this.draw(source, el));
    this.registerView(PANEL, (leaf) => new ReferencesPanel(leaf, this));
    this.catchLinks(window);
    this.registerEvent(this.app.workspace.on("window-open", (_, win) => this.catchLinks(win)));
    this.addCommand({
      id: "show-references",
      name: "Show notes that refer to a source or author",
      callback: () => this.pick(),
    });
  }

  /** Obsidian opens every outside link with `window.open`, in all its views. */
  catchLinks(win) {
    const open = win.open;
    let on = true;
    const caught = (url, ...rest) => {
      const id = on && linkedIn(url);
      if (!id) return open.call(win, url, ...rest);
      this.showReferences(id);
      return null;
    };
    win.open = caught;
    this.register(() => {
      on = false;
      if (win.open === caught) win.open = open;
    });
  }

  async pick() {
    try {
      const [sources, authors] = await Promise.all([this.sources(), this.authors()]);
      new Picker(this, [...sources, ...authors]).open();
    } catch (e) {
      new Notice(e.message);
    }
  }

  /** Shows what refers to a source, an author or a highlight, in the side panel. */
  async showReferences(id) {
    const { workspace } = this.app;
    const leaf = workspace.getLeavesOfType(PANEL)[0] ?? workspace.getRightLeaf(false);
    await leaf.setViewState({ type: PANEL, active: true, state: { id } });
    await workspace.revealLeaf(leaf);
  }

  drawCitation(parent, citation, clipping) {
    const problem = problemWith(citation, clipping);
    const box = parent.createDiv({ cls: "flor-highlight" });
    if (problem) box.createDiv({ cls: "flor-problem", text: problem });
    if (clipping.status !== "found") return;
    if (clipping.text) box.createEl("blockquote", { text: clipping.text });
    if (clipping.note) box.createDiv({ cls: "flor-note", text: clipping.note });
    const { title, id: sourceId } = clipping.book;
    const from = box.createDiv({ cls: "flor-source" });
    if (sourceId) this.addAction(from, title, "Notes that refer to this source", () => this.showReferences(sourceId));
    else from.createSpan({ text: title });
    from.createSpan({ text: [...clipping.chapter.map((c) => ` › ${c}`), " · "].join("") });
    this.addAction(from, "cited in", "Notes that cite this highlight", () => this.showReferences(clipping.id));
  }

  addAction(parent, text, tooltip, onClick) {
    const link = parent.createEl("a", { cls: "flor-action", text, attr: { "aria-label": tooltip } });
    link.addEventListener("click", (event) => {
      // Not a click on the block, which would open it for editing.
      event.preventDefault();
      event.stopPropagation();
      onClick(event);
    });
  }

  async draw(source, el) {
    const citations = parseBlock(source);
    const block = el.createDiv({ cls: "flor-block" });
    try {
      if (!citations.length) throw new Error("This block has no highlight IDs.");
      const clippings = await this.resolve(citations.map((c) => c.id));
      citations.forEach((c, i) => this.drawCitation(block, c, clippings[i]));
    } catch (e) {
      block.empty();
      block.createDiv({ cls: "flor-problem", text: e.message });
      block.createEl("pre", { text: source });
    }
  }

  /** Looks up all the IDs in one run; the clippings come back in the same order. */
  async resolve(ids) {
    // `--`, so that nothing written in a note can be taken for an option.
    return this.read("resolve", ["--", ...ids], ids.length);
  }

  /** The sources with these IDs, or every source without any. */
  async sources(ids = []) {
    return this.read("sources", [...this.library(), "--", ...ids], ids.length);
  }

  /** The same for authors. */
  async authors(ids = []) {
    return this.read("authors", [...this.library(), "--", ...ids], ids.length);
  }

  async references(id) {
    const notes = this.app.vault.adapter.getBasePath();
    return (await this.read("references", [...this.library(), "--notes", notes, "--", id], 1))[0];
  }

  /** Without this setting, flor looks in the archive's config.toml. */
  library() {
    const { libraryPath } = this.settings;
    return libraryPath.trim() ? ["--library", expandHome(libraryPath)] : [];
  }

  /** The JSON objects a command prints, one per line; `count` is how many to expect, if known. */
  async read(command, args, count) {
    const { error, stdout, stderr } = await this.flor(command, ["--json", ...args]);
    // An ID that doesn't resolve also makes the exit code non-zero, so judge by the output.
    const lines = stdout.split("\n").filter(Boolean);
    if (count ? lines.length !== count : error) {
      throw new Error(`flor failed: ${stderr.trim() || error?.message || "unexpected output"}`);
    }
    const objects = lines.map((line) => JSON.parse(line));
    if (objects.some((o) => o.version !== JSON_VERSION)) {
      throw new Error("This version of flor doesn't match the plugin. Update both.");
    }
    return objects;
  }

  /** Runs one flor command on the archive. */
  flor(command, args) {
    const { florPath, archivePath } = this.settings;
    if (!florPath.trim() || !archivePath.trim()) {
      throw new Error("Set the paths to flor and to your archive in the Florilegium plugin's settings.");
    }
    return new Promise((done) => {
      execFile(
        expandHome(florPath),
        [command, "--archive", expandHome(archivePath), ...args],
        { maxBuffer: 64 * 1024 * 1024, timeout: 30_000 },
        (error, stdout, stderr) => done({ error, stdout, stderr }),
      );
    });
  }
}

/** A source, an author or a highlight, and every place in the vault that refers to it. */
class ReferencesPanel extends ItemView {
  constructor(leaf, plugin) {
    super(leaf);
    this.plugin = plugin;
    this.id = null;
    this.addAction("refresh-cw", "Search the notes again", () => this.draw());
  }

  getViewType() {
    return PANEL;
  }

  getDisplayText() {
    return "Florilegium references";
  }

  getIcon() {
    return "book-open";
  }

  getState() {
    return { ...super.getState(), id: this.id };
  }

  async setState(state, result) {
    await super.setState(state, result);
    this.id = state?.id ?? null;
    await this.draw();
  }

  async onOpen() {
    await this.draw();
  }

  async draw() {
    const { id, plugin } = this;
    const el = this.contentEl;
    el.addClass("flor-panel");
    if (!id) {
      el.empty();
      el.createEl("p", { text: "Click a link to a source or author, or run “Show notes that refer to a source or author”." });
      return;
    }
    try {
      const found = await plugin.references(id);
      const isSource = found.kind === "source";
      const isAuthor = found.kind === "author";
      const about = isAuthor
        ? await plugin.authors([id])
        : isSource
          ? await plugin.sources([id]).catch(() => [])
          : await plugin.resolve([id]);
      // For a source, show which of its highlights each note cites.
      const cited = isSource ? found.references.filter((r) => r.kind === "highlight").map((r) => r.id) : [];
      const ids = [...new Set(cited)];
      const clippings = ids.length ? await plugin.resolve(ids) : [];
      const quotes = new Map(clippings.map((c) => [c.queried, c.text ?? c.note]));
      // Something else was asked for in the meantime.
      if (id !== this.id) return;
      el.empty();
      if (isAuthor) this.drawAuthor(el, about[0]);
      else if (isSource) this.drawSource(el, found, about[0]);
      else this.drawHighlight(el, found, about[0]);
      this.drawReferences(el, found, quotes);
    } catch (e) {
      if (id !== this.id) return;
      el.empty();
      el.createDiv({ cls: "flor-problem", text: e.message });
    }
  }

  drawSource(el, found, source) {
    if (found.status !== "found") {
      el.createDiv({ cls: "flor-problem", text: `No source or author has this ID: ${found.queried}` });
      return;
    }
    el.createEl("h4", { text: found.title });
    if (!source) return;
    if (source.authors.length) {
      const by = el.createDiv({ cls: "flor-source" });
      source.authors.forEach((name, i) => {
        if (i) by.createSpan({ text: ", " });
        const author = source.author_ids?.[i];
        if (author) this.plugin.addAction(by, name, "Notes that refer to this author", () => this.plugin.showReferences(author));
        else by.createSpan({ text: name });
      });
    }
    const facts = el.createDiv({ cls: "flor-source" });
    facts.createSpan({ text: `${source.highlights} ${source.highlights === 1 ? "highlight" : "highlights"} · ` });
    const { open, web, calibre_uuid: known } = source;
    if (open) this.plugin.addAction(facts, "Open in calibre", "Show it in calibre", () => window.open(open));
    else facts.createSpan({ text: known ? "no longer in calibre" : "not in calibre yet" });
    if (/^https?:/i.test(web ?? "")) {
      facts.createSpan({ text: " · " });
      this.plugin.addAction(facts, "Open on the web", web, () => window.open(web));
    }
  }

  drawAuthor(el, { name, kind, sources }) {
    el.createEl("h4", { text: name });
    const facts = [kind, `${sources.length} ${sources.length === 1 ? "source" : "sources"}`];
    el.createDiv({ cls: "flor-facts", text: facts.filter(Boolean).join(" · ") });
    const list = el.createEl("ul", { cls: "flor-sources" });
    for (const { id, title } of sources) {
      this.plugin.addAction(list.createEl("li"), title, "Notes that refer to this source", () => this.plugin.showReferences(id));
    }
  }

  drawHighlight(el, found, clipping) {
    this.plugin.drawCitation(el, { id: found.queried, title: "" }, clipping);
  }

  drawReferences(el, { count, references }, quotes) {
    const files = new Map();
    for (const r of references) files.set(r.file, [...(files.get(r.file) ?? []), r]);
    const notes = `${files.size} ${files.size === 1 ? "note" : "notes"}`;
    el.createEl("h5", { text: count ? `Referred to in ${notes}` : "No note refers to this" });
    for (const [file, places] of files) {
      const box = el.createDiv({ cls: "flor-file" });
      this.plugin.addAction(box, file.replace(/\.(md|markdown)$/i, ""), file, (e) => this.openNote(places[0], e));
      for (const place of places) this.drawPlace(box, place, quotes.get(place.id));
    }
  }

  drawPlace(box, place, quote) {
    const row = box.createDiv({ cls: "flor-place" });
    row.addEventListener("click", (event) => this.openNote(place, event));
    if (place.kind !== "highlight") {
      const [before, title, after] = aroundLink(place.text, place.id);
      row.createSpan({ text: before });
      if (title) row.createEl("strong", { text: title });
      row.createSpan({ text: after });
    } else {
      const near = place.before ?? place.after;
      if (near) row.createDiv({ text: shorten(withoutLinks(near)) });
      if (quote) row.createDiv({ cls: "flor-quote", text: shorten(quote) });
    }
  }

  async openNote({ file, line }, event) {
    const note = this.app.vault.getFileByPath(file);
    if (!note) return new Notice(`${file} is no longer there. Search the notes again.`);
    await this.app.workspace.getLeaf(Keymap.isModEvent(event)).openFile(note, { eState: { line: line - 1 } });
  }
}

class Picker extends FuzzySuggestModal {
  constructor(plugin, found) {
    super(plugin.app);
    this.plugin = plugin;
    this.found = found;
    this.setPlaceholder("Find a source or an author");
  }

  getItems() {
    return this.found;
  }

  getItemText({ name, other_names: others, kind, title, short_title: short, authors }) {
    if (name) return [name, ...others, kind ?? "author"].join(" · ");
    return [title, short, authors.join(", ")].filter(Boolean).join(" · ");
  }

  onChooseItem({ id }) {
    this.plugin.showReferences(id);
  }
}

class FlorilegiumSettings extends PluginSettingTab {
  constructor(app, plugin) {
    super(app, plugin);
    this.plugin = plugin;
  }

  display() {
    this.containerEl.empty();
    this.addPath("florPath", "Path to flor", "The flor program itself. Obsidian doesn't use your shell's PATH.");
    this.addPath("archivePath", "Path to the archive", "The folder of JSON files that flor writes.");
    this.addPath(
      "libraryPath",
      "Path to the calibre library",
      "The folder that holds metadata.db. Leave empty if the archive's config.toml has it.",
    );
    this.containerEl.createEl("p", { text: "Reopen a note to see the effect of a change." });
  }

  addPath(key, name, desc) {
    new Setting(this.containerEl)
      .setName(name)
      .setDesc(desc)
      .addText((text) =>
        text.setValue(this.plugin.settings[key]).onChange(async (value) => {
          this.plugin.settings[key] = value;
          await this.plugin.saveData(this.plugin.settings);
        }),
      );
  }
}

module.exports = FlorilegiumPlugin;
module.exports.aroundLink = aroundLink;
module.exports.ReferencesPanel = ReferencesPanel;
