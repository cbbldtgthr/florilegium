// Draws the highlights cited in a `flor` code block, one per line: the ID, then
// the book's title. Only the ID counts; the title is for people, and is checked.
// Everything comes from `flor resolve --json`; the archive is never read here.

const { execFile } = require("child_process");
const { homedir } = require("os");
const { Plugin, PluginSettingTab, Setting } = require("obsidian");

const DEFAULT_SETTINGS = { florPath: "~/.cargo/bin/flor", archivePath: "" };
const CLIPPING_VERSION = 1;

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
      const actual = clipping.book.title;
      if (!title || tidy(title) === tidy(actual)) return null;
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

function drawCitation(parent, citation, clipping) {
  const problem = problemWith(citation, clipping);
  const box = parent.createDiv({ cls: "flor-highlight" });
  if (problem) box.createDiv({ cls: "flor-problem", text: problem });
  if (clipping.status !== "found") return;
  if (clipping.text) box.createEl("blockquote", { text: clipping.text });
  if (clipping.note) box.createDiv({ cls: "flor-note", text: clipping.note });
  const source = [clipping.book.title, ...clipping.chapter].join(" › ");
  box.createDiv({ cls: "flor-source", text: source });
}

class FlorilegiumPlugin extends Plugin {
  async onload() {
    this.settings = { ...DEFAULT_SETTINGS, ...(await this.loadData()) };
    this.addSettingTab(new FlorilegiumSettings(this.app, this));
    this.registerMarkdownCodeBlockProcessor("flor", (source, el) => this.draw(source, el));
  }

  async draw(source, el) {
    const citations = parseBlock(source);
    const block = el.createDiv({ cls: "flor-block" });
    try {
      if (!citations.length) throw new Error("This block has no highlight IDs.");
      const clippings = await this.resolve(citations.map((c) => c.id));
      citations.forEach((c, i) => drawCitation(block, c, clippings[i]));
    } catch (e) {
      block.empty();
      block.createDiv({ cls: "flor-problem", text: e.message });
      block.createEl("pre", { text: source });
    }
  }

  /** Looks up all the IDs in one run; the clippings come back in the same order. */
  async resolve(ids) {
    // `--`, so that nothing written in a note can be taken for an option.
    const { error, stdout, stderr } = await this.flor("resolve", ["--json", "--", ...ids]);
    // An ID that doesn't resolve also makes the exit code non-zero, so judge by the output.
    const lines = stdout.split("\n").filter(Boolean);
    if (lines.length !== ids.length) {
      throw new Error(`flor failed: ${stderr.trim() || error?.message || "unexpected output"}`);
    }
    const clippings = lines.map((line) => JSON.parse(line));
    if (clippings.some((c) => c.version !== CLIPPING_VERSION)) {
      throw new Error("This version of flor doesn't match the plugin. Update both.");
    }
    return clippings;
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

class FlorilegiumSettings extends PluginSettingTab {
  constructor(app, plugin) {
    super(app, plugin);
    this.plugin = plugin;
  }

  display() {
    this.containerEl.empty();
    this.addPath("florPath", "Path to flor", "The flor program itself. Obsidian doesn't use your shell's PATH.");
    this.addPath("archivePath", "Path to the archive", "The folder of JSON files that flor writes.");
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
