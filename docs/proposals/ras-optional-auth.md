# Feature proposal: an `OPTIONAL_AUTH` route level for `rest_service!`

**Target repo:** `JedimEmO/rust-api-stack` (RAS)
**Motivating consumer:** [`colophon`](https://github.com/JedimEmO/colophon) — a CMS with
public reads that must *also* show authenticated members their access-controlled content.
**Status:** ✅ **Shipped.** Implemented in RAS on `feature/optional-auth-route-level`
(tip `8c5f6ec`). The shipped API differs slightly from this proposal: the handler receives a
`ras_auth_core::Caller` enum (`Anonymous | Authenticated(AuthenticatedUser)`) as its first
argument rather than an `Option<AuthenticatedUser>`, and the resolver is named `resolve_caller`.
colophon now pins that rev and has completed the §6 cleanup (task-local deleted). This document
is retained as the design record.

---

## 1. Problem

`rest_service!` (and `file_service!`) supports exactly two auth levels:

```rust
GET UNAUTHORIZED               posts() -> PostListResponse,   // no caller, ever
GET WITH_PERMISSIONS(["x"])    posts() -> PostListResponse,   // caller required, gate-checked
```

There is **no way to express "anonymous is allowed, but if a credential is present,
authenticate it and hand the handler the caller."** Concretely:

- `UNAUTHORIZED` handlers receive **no** `AuthenticatedUser` and (in the generated Axum
  handler) no access to request extensions — so a public read cannot see an optional caller.
- `WITH_PERMISSIONS([])` ("authenticated, any permissions") does **not** work as an
  optional level: `authorize_request` extracts the credential *first*
  (`extract_auth_credential(...).map_err(|_| MissingCredential)` in
  `ras-auth-core/src/authorize.rs`), so a request with **no** bearer/cookie gets a `401`
  before the empty permission group is ever considered. Anonymous access is impossible.

### Why this matters

Any "public, but richer when signed in" endpoint hits this wall: per-document ACLs, feature
flags, personalization, A/B exposure, rate-limit tiers, "show draft to its author" previews.
It is a common shape, and RAS currently forces an ugly workaround.

### The workaround we want to delete

colophon currently bridges the gap with a **tower middleware + `tokio::task_local!`**: a
best-effort layer authenticates the bearer *if present* and stashes an
`Option<Principal>` in a task-local that the service reads via `Principal::current()`. It
works and is fail-closed, but it's an **implicit, invisible data channel**: the principal
arrives through a side-channel instead of a parameter, the data dependency is not visible at
the call site, and it silently relies on Axum running middleware + handler on the same task
(a `tokio::spawn` mid-request would downgrade to anonymous). We'd much rather express this in
the contract and let the macro pass the caller as an explicit, type-checked argument.

---

## 2. Proposed feature

Add a third auth level, `OPTIONAL_AUTH`, to `rest_service!` / `file_service!`:

```rust
GET OPTIONAL_AUTH posts
    ? tag: Option<String>
    () -> PostListResponse,
```

### Generated **server** trait signature

The handler receives an `Option<AuthenticatedUser>` as its first argument (mirroring where
`WITH_PERMISSIONS` places `&AuthenticatedUser`):

```rust
async fn get_posts(
    &self,
    caller: Option<AuthenticatedUser>,   // None = anonymous; Some = authenticated caller
    tag: Option<String>,
) -> RestResult<PostListResponse>;
```

### Semantics (the request → `Option` decision)

| Incoming credential | Result handed to the handler |
|---|---|
| none present | `None` |
| present **and** valid | `Some(user)` |
| present **but** invalid / expired | `None` *(lenient — see §4)* |

The route is **never** rejected for auth reasons; it always reaches the handler. This is the
defining property — an `OPTIONAL_AUTH` route is a *public* route that opportunistically
identifies its caller.

### Generated **client** signature

The typed client method stays parameterless w.r.t. auth (no `user` argument — that's
server-side only). The client **attaches its configured bearer/credential if one is set**,
and sends nothing if not — i.e. it behaves like an `UNAUTHORIZED` client method that *also*
forwards a configured token. So one generated client works for both the anonymous and the
signed-in caller, with no signature change between them.

### OpenAPI

Emit an **optional** security requirement for the operation — the OpenAPI idiom is a security
array containing an empty object plus the scheme:

```yaml
security:
  - {}            # no auth is acceptable
  - bearerAuth: []
```

---

## 3. Where it slots into RAS (implementation sketch)

References are to the pinned rev `1dec245…`; symbols are stable even if line numbers drift.

1. **Parse the keyword** — `ras-rest-macro/src/lib.rs`. The `AuthRequirement` enum is today
   `Unauthorized | WithPermissions(Vec<Vec<String>>)` (around L189). Add an `OptionalAuth`
   variant and parse the `OPTIONAL_AUTH` token alongside `UNAUTHORIZED` / `WITH_PERMISSIONS`.
   `file_service!` shares the same auth-level parsing — extend it too.

2. **Server trait codegen** — the trait-method generator (around L718) branches on the auth
   level to decide whether to prepend a `user` parameter. Add a branch: `OptionalAuth` ⇒
   prepend `caller: Option<AuthenticatedUser>`.

3. **Axum handler codegen** — the generated handler's auth block (around L1718–1745) calls
   `ras_auth_core::authorize_request(...)`. For `OptionalAuth`, instead call a new
   **non-rejecting** resolver (see #4) and pass its `Option<AuthenticatedUser>` as the first
   handler argument. Everything downstream (path/query/body extraction) is unchanged.

4. **`ras-auth-core` — a non-rejecting resolver.** Add, next to `authorize_request`
   (`ras-auth-core/src/authorize.rs`), e.g.:

   ```rust
   /// Best-effort authentication for OPTIONAL_AUTH routes. Never rejects:
   /// returns Ok(None) when no credential is present, Ok(Some(user)) when a
   /// present credential authenticates, and Ok(None) when a present credential
   /// fails to authenticate (lenient — an OPTIONAL_AUTH route is public).
   pub async fn resolve_optional_principal(
       method: &Method,
       headers: &HeaderMap,
       transport: &AuthTransport,
       auth_provider: Option<&dyn AuthProvider>,
   ) -> Result<Option<AuthenticatedUser>, AuthError>;
   ```

   It reuses the existing credential-extraction + `AuthProvider::authenticate` path, but
   maps "no credential" and "auth failure" to `Ok(None)` rather than an error. It performs
   **no permission check** (there are no required groups). See §4 for the CSRF question.

5. **OpenAPI generation** — wherever the macro emits per-operation `security`, add the
   `OptionalAuth` ⇒ `[{}, <scheme>]` case.

6. **Client codegen** — the client-method generator attaches the configured credential for
   authenticated routes and omits it for `UNAUTHORIZED`. For `OptionalAuth`, attach the
   configured credential **iff the client has one**; never require it.

No change to `AuthenticatedUser`, `AuthProvider`, or the session/identity crates.

---

## 4. Open questions for the implementer

1. **Invalid token → `None` vs `401` (lenient vs strict).** The proposal recommends
   **lenient** (`None`): the whole point of `OPTIONAL_AUTH` is "public, richer if authed", and
   a public route 401-ing on a stale token would be surprising and would break anonymous
   fallback. The cost: the handler can't distinguish "no token" from "bad token" — acceptable
   for this use case. If a strict variant is ever wanted, prefer a separate keyword over a
   config flag, to keep the contract self-describing. **Recommendation: lenient only, v1.**

2. **CSRF on cookie credentials.** `authorize_request` performs CSRF validation for
   cookie-transport credentials on unsafe methods. For `OPTIONAL_AUTH`, a `POST` that carries
   a **cookie** credential should arguably still satisfy CSRF (presenting ambient credentials
   on a state-changing request is the CSRF threat). Proposed rule: **bearer credential ⇒ no
   CSRF requirement; cookie credential on an unsafe method ⇒ CSRF must validate, and on
   failure resolve to `None`** (treat as anonymous, don't 403). Reads (`GET`/`HEAD`) never
   require CSRF. Flag this explicitly in the resolver's doc-comment; it's the one subtle bit.

3. **`file_service!` parity.** colophon also has a public file download (`/api/media/...`)
   that today is `UNAUTHORIZED` and guarded by hand for the same reason. `OPTIONAL_AUTH` on
   `file_service!` download routes would let that guard become an explicit handler parameter
   too. Nice-to-have; can land in a follow-up if it complicates the first cut.

---

## 5. Acceptance criteria

- `rest_service!` and `file_service!` accept `OPTIONAL_AUTH` on any method; existing
  `UNAUTHORIZED` / `WITH_PERMISSIONS` behavior is **byte-for-byte unchanged** (regression).
- Generated server trait method takes `Option<AuthenticatedUser>` as its first parameter.
- Behavioral tests (axum-test) over a route declared `OPTIONAL_AUTH`:
  - no `Authorization` header ⇒ handler sees `None`, `200`;
  - valid token ⇒ handler sees `Some(user)` with the right `user_id`/permissions, `200`;
  - invalid/expired token ⇒ handler sees `None`, `200` (lenient);
  - (if CSRF addressed) cookie + unsafe method without CSRF ⇒ `None`.
- Generated typed client: one method that works with a token configured (sends it) and
  without (sends nothing); a round-trip test against both.
- OpenAPI output for the operation contains the optional security requirement (`[{}, …]`).
- Docs: a short section in the RAS security guide describing the three auth levels and when
  to reach for `OPTIONAL_AUTH` (public-but-personalized).

---

## 6. Downstream cleanup this unblocks (in colophon)

Once shipped and the rev is bumped, colophon deletes its workaround entirely:

- the `tokio::task_local! { CURRENT_PRINCIPAL }`, `optional_principal_mw`, and `PrincipalState`
  in `crates/colophon-server/src/access.rs`;
- the `from_fn_with_state(...)` layer in `build_router`;
- every `Principal::current()` call.

`POST /query` and the public list/slug reads change from reading a task-local to taking an
`Option<AuthenticatedUser>` parameter and resolving the principal explicitly via the existing
`PrincipalResolver` port — turning an implicit side-channel into a typed argument, with no
behavioral change (still fail-closed: `None` ⇒ anonymous ⇒ public-only). The media download
guard can likewise migrate from its hand-rolled cookie/bearer middleware to an
`OPTIONAL_AUTH` `file_service!` route if §4.3 lands.
