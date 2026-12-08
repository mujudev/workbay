# Confluence

Paste one variant under `## Tools` in the workspace's `AGENTS.md` and replace the `<placeholders>`.

## Through the Atlassian MCP server

Add Atlassian's MCP server to your agent first (see Atlassian's docs for the current setup). The same server covers Jira.

```markdown
- **Wiki:** Confluence at `https://<SITE>.atlassian.net/wiki`, space `<SPACE KEY>`, through the Atlassian MCP server. Specs for this project are under the page "<PARENT PAGE>".
  - Read and search freely. Ask before creating or editing a page, and never delete one.
  - When a decision in `notes/decisions.md` belongs on the wiki, draft the change and show it to me before publishing.
```

## Through the REST API

```markdown
- **Wiki:** Confluence at `https://<SITE>.atlassian.net/wiki`, space `<SPACE KEY>`, through the REST API. Authenticate with basic auth: the email in `ATLASSIAN_EMAIL` and the API token in `ATLASSIAN_API_TOKEN`. Never print, log, or commit the token. Specs for this project are under the page "<PARENT PAGE>" (ID `<PAGE ID>`).
  - Read and search freely. Ask before creating or editing a page, and never delete one.
```
