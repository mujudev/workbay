# Jira

Paste one variant under `## Tools` in the workspace's `AGENTS.md` and replace the `<placeholders>`. Jira workflows vary by project, so check the status names against yours.

## Through the Atlassian MCP server

Add Atlassian's MCP server to your agent first (see Atlassian's docs for the current setup).

```markdown
- **Task tracker:** Jira at `https://<SITE>.atlassian.net`, project `<KEY>`, through the Atlassian MCP server.
  - This workspace's tasks: JQL `project = <KEY> AND <labels = LABEL | "Epic Link" = KEY-123 | component = NAME> AND statusCategory != Done`.
  - One issue per plan. Put the issue's URL in the plan's `task:` field.
  - Status mapping, plan → Jira: draft → To Do, active → In Progress, blocked → <Blocked, or In Progress with a comment saying what's blocking it>, done → Done, abandoned → <Won't Do / Closed> with a comment saying why.
  - Transitioning an issue linked from a plan you're working on is fine. Ask before creating issues, commenting, or editing fields.
```

## Through the `jira` CLI

For [jira-cli](https://github.com/ankitpokhrel/jira-cli), already configured with `jira init`.

```markdown
- **Task tracker:** Jira project `<KEY>`, through the `jira` CLI (already logged in).
  - This workspace's tasks: `jira issue list -q "project = <KEY> AND labels = <LABEL> AND statusCategory != Done" --plain`.
  - Read an issue with `jira issue view <KEY-123>`. Change its status with `jira issue move <KEY-123> "<Status>"`.
  - One issue per plan. Put the issue's URL in the plan's `task:` field.
  - Status mapping, plan → Jira: draft → To Do, active → In Progress, blocked → <Blocked>, done → Done, abandoned → <Won't Do> with a comment saying why.
  - Moving an issue linked from a plan you're working on is fine. Ask before `jira issue create`, `jira issue comment add`, or editing fields.
```

## Through the REST API

```markdown
- **Task tracker:** Jira at `https://<SITE>.atlassian.net`, project `<KEY>`, through the REST API (`/rest/api/3/`). Authenticate with basic auth: the email in `ATLASSIAN_EMAIL` and the API token in `ATLASSIAN_API_TOKEN`. Never print, log, or commit the token.
  - This workspace's tasks: `GET /rest/api/3/search/jql` with JQL `project = <KEY> AND labels = <LABEL> AND statusCategory != Done`.
  - One issue per plan. Put the issue's URL in the plan's `task:` field.
  - Status mapping, plan → Jira: draft → To Do, active → In Progress, blocked → <Blocked>, done → Done, abandoned → <Won't Do> with a comment saying why.
  - Transitioning an issue linked from a plan you're working on is fine. Ask before creating issues, commenting, or editing fields.
```
