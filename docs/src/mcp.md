# MCP server

colophon ships an authenticated [Model Context Protocol](https://modelcontextprotocol.io)
server at `/mcp`, so an AI assistant (or any MCP client) can author and manage content
through tools instead of raw HTTP. It's mounted by default (`MCP_ENABLED=true`) and requires
the same `content:write` permission as the REST writes.

The tools mirror the content model: create/update/publish/unpublish/delete for posts, videos,
and projects; get/update the profile and site copy; render markdown; and `whoami`. They call
straight into the same service layer as the REST API, so slug generation, markdown rendering,
and validation behave identically.

Images don't travel through a tool call. `upload_image` answers with an address that takes one
image, once, within ten minutes; the client sends the file there with a plain `PUT`:

```bash
curl -T photo.jpg "https://your.domain/api/media/upload/<ticket>"
```

The answer has the `file_id` to use as a cover image, or in markdown as
`![alt](/api/media/download/<file_id>)`.

## Connecting

Point an MCP client at `https://your.domain/mcp`. In production, clients log in through the
browser via the built-in **OAuth 2.1 authorization server** (discovery + PKCE, bridged to the
same GitHub login) — no hand-pasted tokens. A `401` from `/mcp` advertises the authorization
server via `WWW-Authenticate`.

Locally, the dev token works as the bearer:

```jsonc
// .mcp.json
{
  "mcpServers": {
    "colophon": {
      "transport": "http",
      "url": "http://127.0.0.1:3000/mcp",
      "headers": { "Authorization": "Bearer dev" }
    }
  }
}
```

The `MCP_ALLOWED_HOSTS` allowlist guards against DNS-rebinding; set it to your domain in
production.
