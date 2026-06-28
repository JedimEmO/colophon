# Content model

colophon ships five content types. The three *sluggable* types (posts, videos, projects)
share the same shape: a full record, a `*Summary` for lists, and `Create*`/`Update*`
request types. Profile and Site are singletons.

| Type | Key fields |
|---|---|
| **Post** (blog) | `title`, `slug?`, `excerpt?`, `body_markdown`, `tags[]`, `cover_image_id?`, `publish` |
| **Video** | `title`, `youtube_id`, `description_markdown`, `thumbnail_url?`, `duration_seconds?`, `tags[]`, `publish` |
| **Project** | `name`, `tagline?`, `body_markdown`, `repo_url?`, `live_url?`, `tech_stack[]`, `featured`, `screenshot_ids[]`, `publish` |
| **Profile** (about, singleton) | `display_name`, `headline?`, `bio_markdown`, `email?`, `social_links[]` |
| **Site** (editable copy, singleton) | nav brand, footer, hero (kicker/title/highlight/subtitle/CTAs), per-page titles |

The single source of truth for every field is the contract crate,
[`crates/colophon-api/src/lib.rs`](https://github.com/JedimEmO/colophon) — the `rest_service!`
and `file_service!` blocks and the DTOs. It compiles for both native (server) and wasm
(client).

## Routes

Public reads are unauthenticated and return **published** content only:

```
GET /api/v1/posts                 GET /api/v1/posts/{slug}
GET /api/v1/videos                GET /api/v1/videos/{slug}
GET /api/v1/projects              GET /api/v1/projects/{slug}
GET /api/v1/profile               GET /api/v1/site
```

All writes live under `/admin/...`, keyed by id, gated by the `content:write` permission:

```
POST   /api/v1/admin/posts                 (create)
PUT    /api/v1/admin/posts/{id}            (update — only provided fields change)
POST   /api/v1/admin/posts/{id}/publish    POST .../unpublish
DELETE /api/v1/admin/posts/{id}
GET    /api/v1/admin/posts                 (list incl. drafts)
PUT    /api/v1/admin/profile               PUT /api/v1/admin/site
POST   /api/v1/admin/render                (preview markdown)
```

## Markdown

`body_markdown` is rendered to HTML **at write time** (`pulldown-cmark` → `syntect`
highlighting → `ammonia` sanitization) and stored alongside the source, so public reads
are static HTML. Tables, strikethrough, footnotes, and task lists are enabled; fenced code
blocks (```` ```rust ````) are syntax-highlighted.

## Media

Images are uploaded via a `file_service!` (`POST /api/media/upload`, `content:write`, magic-byte
type sniffing) and served with ranged downloads at `/api/media/download/{id}`.
