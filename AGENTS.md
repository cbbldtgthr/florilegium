---
source_sha: 71d30e3
marshalled_at: 2026-12-28T07:06:12Z
---

# AI Agent Instructions

<!-- context: this file is the single source for AGENTS.md in marshalled projects.
     Edit here — never edit the generated AGENTS.md in individual projects directly,
     as those changes will be lost on the next marshal. -->

At the start of every session, before writing any code or making any plan:

1. Read all files in `constitutions/` — rules that govern how to work on this project.
2. Read `README.md`, if there is one — the starting point for everything else.

Then go down only as far as the task needs: a README points to the next level, a listing
shows what is there, `--help` explains a command. Open what the task calls for, not whole
folders.

`skills/` holds procedures. Do not read them up front; list the names, and read one when a
constitution or the task calls for it.
