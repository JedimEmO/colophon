# Access control

Beyond the published/draft split, colophon supports **per-document access control**
and a **pluggable, hexagonal** authorization model. Content can be fully public or
restricted to roles/audiences/users — described as *data on the document* — and a
host application can bring its own auth and its own policy.

Two layers cooperate:
- **Coarse, route-level** (unchanged): every `/admin/*` write still requires the
  `content:write` permission at the transport gate.
- **Fine, per-document**: a document's **ACL** decides who may read or write *it*,
  evaluated in the service layer.

## The ACL

Every post, video, and project carries an `acl`:

```json
{
  "read":  ["public"],
  "write": ["role:editor"]
}
```

Each entry is a **grant**, written as a compact token:

| Token | Means |
|---|---|
| `public` | anyone, including anonymous visitors (read only) |
| `aud:<id>` | callers in the `<id>` audience (e.g. `aud:premium`) |
| `role:<id>` | callers with the `<id>` role (e.g. `role:editor`) |
| `user:<subject>` | one specific user by subject id |

The shipped default for new content is `read: [public]`, `write: [role:editor]`.
Set it per item in the admin editor (the **Read access** / **Write access** fields),
or via the API / MCP (`acl` on create/update). Existing content from before ACLs —
and any restored older backup — is treated as **public-read**.

## How it's enforced

- **Reads.** A document is readable when its `read` grants include `public` **or**
  intersect the caller's roles/audiences/subject. This applies to lists, single-slug
  reads, and the [query API](./querying.md). A restricted document a caller can't see
  returns **404** (its existence isn't leaked).
- **Public reads become *optionally* authenticated.** Public endpoints stay open to
  anonymous callers, but if a request carries a valid bearer token, colophon resolves
  the caller and shows the restricted content they're entitled to. (An invalid token
  on a public route is silently treated as anonymous — no `401`.)
- **Writes.** Create sets the ACL; update/delete/publish first check the caller
  against the document's `write` grants and return **403** on denial.
- **Admins bypass.** A caller with the `content:write` permission is treated as an
  admin and bypasses ACLs — this keeps the default single-author setup working
  unchanged. Multi-editor hosts that grant `content:write` to ordinary editors should
  override the resolver (see below) so editors don't all become admins.

## Roles & audiences

A caller's roles and audiences come from their **identity claims**, so they ride the
existing GitHub-OAuth → JWT flow with no special endpoint. Two sources are read by the
default resolver:

- identity `metadata.roles` / `metadata.audiences` (string arrays), and
- permission strings prefixed `role:` / `aud:`.

`GET /api/v1/me` echoes the caller's resolved `roles` and `audiences` (the admin UI
uses these to populate the ACL pickers). To grant a member an audience out of the box,
have your `UserPermissions` implementation emit e.g. `role:member` / `aud:premium`, or
put `audiences: ["premium"]` in the identity metadata.

## Pluggable policy (the two ports)

colophon owns two ports, each with a working default a host can replace — both on
`CmsServiceImpl`, before `build_router`:

```rust
let service = service_from_pool(pool, renderer)
    .with_principal_resolver(Arc::new(MyResolver))   // identity → Principal
    .with_authorizer(Arc::new(MyAuthorizer));        // the access decision
```

- **`PrincipalResolver`** maps an authenticated `AuthenticatedUser` into a colophon
  `Principal { subject, roles, audiences, is_admin }`. Override it to integrate your
  own auth, or to stop `content:write` from implying admin.
- **`Authorizer`** decides `authorize(principal, acl, action)` and supplies the
  `read_predicate(principal)` the list/query layer compiles to SQL. The default
  implements the grant semantics above; override it to change the policy entirely
  (the default is also used when you don't).

Both build on the [rust-api-stack](https://github.com/JedimEmO/rust-api-stack) auth
traits — see [Authentication](./authentication.md) for plugging in identity itself.

## Media

Uploaded images are access-controlled too, derived from the content that uses them.
colophon tracks which content references each blob — its `cover_image_id`,
`screenshot_ids`, and any `/api/media/download/<id>` embedded in the markdown body —
and the download route (`/api/media/download/{id}`) serves a blob only to a caller
that *some referencing content's ACL admits*. Admins bypass; a blob no content
references is admin-only (**fail closed**).

The referrer's ACL is read **live** at download time, so restricting a post instantly
restricts its images — nothing is cached to go stale.

Because `<img>` tags can't send bearer tokens, authentication for media uses a
**session cookie** (httpOnly, `SameSite=Lax`, `Secure` + `__Host-` in production) set
at login and cleared at logout. So a member's browser loads a restricted post's images
automatically, while anonymous visitors get a `404`.

> The cookie carries the session and is `SameSite=Lax`, so it's only sent on
> same-site requests; media downloads are GET (a safe method), so there's no CSRF
> concern. A one-time startup reconcile backfills references from existing content, so
> images on an upgraded site keep working.
