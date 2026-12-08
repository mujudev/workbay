# Obsidian

An Obsidian vault is a folder of Markdown files, so agents can read and write it directly. Paste under `## Tools` in the workspace's `AGENTS.md` and replace the `<placeholders>`.

## Local vault

```markdown
- **Notes:** the Obsidian vault at `<~/path/to/vault>`. Notes for this project are in `<Projects/NAME>/`.
  - Read anything in the vault. Write only inside `<Projects/NAME>/`, and only new notes or additions to existing ones: don't rewrite or delete notes I wrote.
  - Link notes with `[[Note name]]` wikilinks, like the rest of the vault. Don't rename or move notes (that breaks links), and never touch the `.obsidian/` folder.
  - Durable findings go in the vault; working notes for a task stay in this workspace's `notes/`. Link one from the other when both matter.
```

If you track tasks in the vault (for example with the Tasks plugin), add a line saying which note holds them and the checkbox format to use, the way [markdown-tasks.md](markdown-tasks.md) does for a workspace file.
