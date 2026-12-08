# Tools examples

workbay doesn't wire up any task tracker, wiki, notes app, or chat tool. Each workspace's `AGENTS.md` has a **Tools** section where you say which ones the project uses and how agents should reach them. Agents read it every session, and the Claude Code `/catchup` and `/wrap` commands follow it to list and update tasks.

These are ready-to-paste entries for that section. Pick the files for your tools, copy the variant that matches how you reach each one (an MCP server, a CLI, an API, or local files), and replace the `<placeholders>`.

| Tool | Variants |
|---|---|
| [Linear](linear.md) | MCP server, API |
| [Jira](jira.md) | MCP server, `jira` CLI, REST API |
| [GitHub Issues](github-issues.md) | `gh` CLI |
| [Notion](notion.md) | MCP server, API, exported files |
| [Obsidian](obsidian.md) | Local vault |
| [Confluence](confluence.md) | MCP server, REST API |
| [Slack](slack.md) | MCP server |
| [Markdown tasks](markdown-tasks.md) | A file in the workspace, no tracker |

You can also have your agent do it: "Fill in the Tools section of AGENTS.md: tasks are in Linear (team ENG, through the Linear MCP server) and specs in Notion. Use the examples at https://github.com/mujudev/workbay/tree/main/examples/tools."

## What a good entry says

An entry for a task tracker answers the questions `/catchup` and `/wrap` ask:

- **How to reach it:** which MCP server, CLI, or API, and which environment variable holds the credentials. Never paste a token into `AGENTS.md`: the workspace is a git repo.
- **Which tasks belong to this workspace:** a project, label, epic, or filter.
- **How plan statuses map to the tracker's.** Plans use `draft`, `active`, `blocked`, `done`, and `abandoned`.
- **What needs a yes first:** usually creating tasks, commenting, and posting anywhere others will see it.

Entries for notes, wikis, and chat answer where things live and what agents may change.

## Keeping it current

The Tools section belongs to the workspace, so `wb upgrade` never overwrites it. If your whole team uses the same tools, put the section in your own template (see [docs/templates.md](../../docs/templates.md)) and every new workspace starts with it.
