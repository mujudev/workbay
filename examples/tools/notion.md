# Notion

Notion often holds both tasks (a database) and docs (pages). Paste the parts you use under `## Tools` in the workspace's `AGENTS.md` and replace the `<placeholders>`.

## Through the Notion MCP server

Add Notion's MCP server to your agent first (see Notion's docs for the current setup).

```markdown
- **Task tracker:** the Notion database "<TASKS DATABASE>" (<DATABASE URL>), through the Notion MCP server.
  - This workspace's tasks: rows where `<Project>` is "<VALUE>" and `<Status>` isn't Done or Abandoned.
  - One row per plan. Put the row's URL in the plan's `task:` field.
  - Status mapping, plan → Notion `<Status>`: draft → Not started, active → In progress, blocked → Blocked (put the reason in a comment), done → Done, abandoned → Abandoned (put the reason in a comment).
  - Updating the status of a row linked from a plan you're working on is fine. Ask before creating rows or editing other properties.
- **Docs:** specs and design docs live under "<TEAMSPACE / PAGE>" in Notion. Read them through the MCP server. Ask before editing any page, and never delete one.
```

## Through the API

Create an internal integration in Notion, share the database and pages with it (a page's ••• menu → Connections), and keep its token in an environment variable.

```markdown
- **Task tracker:** the Notion database `<DATABASE ID>`, through the Notion API (`https://api.notion.com/v1`, with the `Notion-Version` header). Authenticate with the integration token in the `NOTION_TOKEN` environment variable. Never print, log, or commit the token. The integration only sees pages and databases shared with it.
  - This workspace's tasks: query the database with a filter on `<Project>` = "<VALUE>", leaving out `<Status>` Done and Abandoned.
  - One row per plan. Put the row's URL in the plan's `task:` field.
  - Status mapping, plan → Notion `<Status>`: draft → Not started, active → In progress, blocked → Blocked (put the reason in a comment), done → Done, abandoned → Abandoned (put the reason in a comment).
  - Updating the status of a row linked from a plan you're working on is fine. Ask before creating rows or editing other properties.
```

## From exported files

For read-only reference without any connection: export pages as Markdown (••• → Export) into the workspace.

```markdown
- **Docs:** a Markdown export of the Notion space "<SPACE>" is in `notes/references/notion/`, exported on <DATE>. It's read-only reference and may be out of date: say so when you rely on it, and ask me to re-export if something seems stale.
```
