# Querying content

colophon has a typed, Sanity-flavored query endpoint at `POST /api/v1/query`. The
query is a **real typed struct** in the shared contract — not a query string and not
arbitrary JSON — so the same value builds on the server, the WASM client, and MCP. It
always respects [access control](./access-control.md): anonymous callers see only
public, published content; members see their audiences; admins see everything.

## The query

```jsonc
{
  "content_type": "post",                 // post | video | project (one collection)
  "filter": {                             // optional; omit to match all
    "and": [
      { "compare": { "field": "published", "op": "eq", "value": { "kind": "bool", "value": true } } },
      { "contains": { "field": "tags", "value": { "kind": "str", "value": "rust" } } }
    ]
  },
  "order": [ { "field": "published_at", "direction": "desc" } ],
  "slice": { "offset": 0, "limit": 10 },
  "projection": ["title", "slug"]          // optional; omit for the full document
}
```

**Filter** is a typed predicate tree: `all`, `and`, `or`, `not`, `compare`
(`eq`/`ne`/`lt`/`le`/`gt`/`ge`), `in`, `contains` (JSON-array membership, e.g. tags),
`is_defined`, `is_null`, and `matches` (case-insensitive substring on text). **Fields**
are a closed whitelist — `id`, `slug`, `title`, `tags`, `published`, `published_at`,
`created_at`, `updated_at` — so an unknown field is rejected before any SQL is built,
and every value is bound (never interpolated).

> Compared to Sanity's GROQ, this is deliberately bounded: no cross-document references
> (`->`), subqueries, functions, or grouping (yet). Filter + order + slice + projection
> over one collection.

## The response

```jsonc
{ "items": [ { "title": "…", "slug": "…", "_type": "post" } ], "total": 42 }
```

`total` is the full count of matching (access-filtered) rows; `items` is one page.
Each row carries a `_type` discriminator.

### Projection + typed results

Projection makes rows *partial*, so they come back as dynamic JSON. The query stays
strongly typed; you re-type the **result** at the call site with a fallible conversion
([`QueryResponse::typed`]):

```rust
// full documents (no projection) — re-type into the full struct
let posts: Vec<Post> = response.typed()?;

// a projection — declare a struct matching the fields you asked for
#[derive(serde::Deserialize)]
struct Card { title: String, slug: String }
let cards: Vec<Card> = response.typed()?;   // Err if a row lacks a needed field
```

## Limits & safety

The compiler enforces guard rails: filter depth ≤ 8, ≤ 64 clauses, `in` lists ≤ 100,
≤ 4 order keys, `limit` clamped to 1–100, and bounded `matches` patterns (with LIKE
wildcards escaped). Operator/field-type mismatches (e.g. `contains` on a scalar) are a
`400`; unknown fields are a `422`.

## Over MCP

The MCP `query` tool takes the same struct and runs with **admin scope** (includes
drafts and all audiences) — handy for an assistant exploring the full catalog. See
[MCP server](./mcp.md).
