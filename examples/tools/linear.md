# Linear

Paste one variant under `## Tools` in the workspace's `AGENTS.md` and replace the `<placeholders>`. The status mapping uses Linear's default workflow; change it to match your team's states.

## Through the Linear MCP server

Add Linear's MCP server to your agent first (see Linear's docs for the current setup).

```markdown
- **Task tracker:** Linear, team `<TEAM-KEY>`, through the Linear MCP server.
  - This workspace's tasks: the `<PROJECT>` project (or: issues labeled `<LABEL>`).
  - One issue per plan. Put the issue's URL in the plan's `task:` field.
  - Status mapping, plan → Linear: draft → Todo, active → In Progress, blocked → In Progress with a comment saying what's blocking it, done → Done, abandoned → Canceled with a comment saying why.
  - Updating the status of an issue linked from a plan you're working on is fine. Ask before creating issues, commenting, or changing anything else.
```

## Through the API

```markdown
- **Task tracker:** Linear, team `<TEAM-KEY>`, through the GraphQL API at `https://api.linear.app/graphql`. Authenticate with the API key in the `LINEAR_API_KEY` environment variable (header `Authorization: $LINEAR_API_KEY`). Never print, log, or commit the key.
  - This workspace's tasks: the `<PROJECT>` project (or: issues labeled `<LABEL>`).
  - One issue per plan. Put the issue's URL in the plan's `task:` field.
  - Status mapping, plan → Linear: draft → Todo, active → In Progress, blocked → In Progress with a comment saying what's blocking it, done → Done, abandoned → Canceled with a comment saying why.
  - Updating the status of an issue linked from a plan you're working on is fine. Ask before creating issues, commenting, or changing anything else.
```
