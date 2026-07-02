//! The typed query layer: access filtering + draft floor, filter/order/projection,
//! whitelist + kind validation, and that values are bound (injection-safe).

mod common;

use axum::http::StatusCode;
use axum_test::TestServer;
use colophon_api::QueryResponse;
use serde_json::json;

use common::{ADMIN, MEMBER, server};

/// public+published, premium-restricted+published, and a public draft.
async fn seed(s: &TestServer) {
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Rust Tips", "body_markdown": "x", "tags": ["rust"], "publish": true }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({
            "title": "Premium", "body_markdown": "y", "tags": ["rust", "members"], "publish": true,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] }
        }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Draft", "body_markdown": "z", "tags": [], "publish": false }))
        .await
        .assert_status(StatusCode::CREATED);
}

async fn query(s: &TestServer, token: Option<&str>, body: serde_json::Value) -> QueryResponse {
    let mut req = s.post("/api/v1/query");
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    req.json(&body).await.json()
}

#[tokio::test]
async fn access_and_draft_floor() {
    let s = server().await;
    seed(&s).await;
    let q = json!({ "content_type": "post" });

    // anonymous: only the public, published post (draft floored, premium hidden)
    assert_eq!(query(&s, None, q.clone()).await.total, 1);
    // member: public + premium published (2); draft still floored
    assert_eq!(query(&s, Some(MEMBER), q.clone()).await.total, 2);
    // admin: everything including the draft (3)
    assert_eq!(query(&s, Some(ADMIN), q.clone()).await.total, 3);
}

#[tokio::test]
async fn filter_contains_and_order() {
    let s = server().await;
    seed(&s).await;
    let q = json!({
        "content_type": "post",
        "filter": { "contains": { "field": "tags", "value": { "kind": "str", "value": "rust" } } },
        "order": [{ "field": "title", "direction": "asc" }]
    });
    // admin: Rust Tips + Premium both carry the "rust" tag
    let r = query(&s, Some(ADMIN), q).await;
    assert_eq!(r.total, 2);
}

#[tokio::test]
async fn slice_and_total() {
    let s = server().await;
    seed(&s).await;
    let q = json!({ "content_type": "post", "slice": { "offset": 0, "limit": 2 } });
    let r = query(&s, Some(ADMIN), q).await;
    assert_eq!(r.total, 3); // total counts all matches
    assert_eq!(r.items.len(), 2); // page is clamped to the limit
}

#[tokio::test]
async fn projection_returns_partial_rows() {
    let s = server().await;
    seed(&s).await;
    let q = json!({ "content_type": "post", "projection": ["title", "slug"] });
    let r = query(&s, Some(ADMIN), q).await;
    let row = &r.items[0];
    assert!(row.get("title").is_some());
    assert!(row.get("slug").is_some());
    assert!(row.get("_type").is_some());
    assert!(row.get("body_markdown").is_none()); // trimmed by the projection
}

#[tokio::test]
async fn unknown_field_is_rejected() {
    let s = server().await;
    let q = json!({
        "content_type": "post",
        "filter": { "compare": { "field": "bogus", "op": "eq", "value": { "kind": "str", "value": "x" } } }
    });
    let code = s
        .post("/api/v1/query")
        .json(&q)
        .await
        .status_code()
        .as_u16();
    assert!(code == 400 || code == 422, "expected 400/422, got {code}");
}

#[tokio::test]
async fn contains_on_scalar_field_is_rejected() {
    let s = server().await;
    let q = json!({
        "content_type": "post",
        "filter": { "contains": { "field": "title", "value": { "kind": "str", "value": "x" } } }
    });
    s.post("/api/v1/query")
        .json(&q)
        .await
        .assert_status(StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn injection_value_is_bound() {
    let s = server().await;
    seed(&s).await;
    // a SQL-looking value is bound (matches nothing); the table is untouched.
    let q = json!({
        "content_type": "post",
        "filter": { "compare": { "field": "slug", "op": "eq",
            "value": { "kind": "str", "value": "x'; DROP TABLE posts;--" } } }
    });
    assert_eq!(query(&s, Some(ADMIN), q).await.total, 0);
    assert_eq!(
        query(&s, Some(ADMIN), json!({ "content_type": "post" }))
            .await
            .total,
        3
    );
}

#[tokio::test]
async fn dispatches_per_content_type() {
    let s = server().await;
    s.post("/api/v1/admin/videos")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Talk", "youtube_id": "y", "description_markdown": "", "tags": ["rust"], "publish": true }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/projects")
        .authorization_bearer(ADMIN)
        .json(&json!({ "name": "Engine", "body_markdown": "", "tech_stack": ["wasm"], "screenshot_ids": [], "featured": false, "publish": true }))
        .await
        .assert_status(StatusCode::CREATED);

    // Videos: `tags` is a real column.
    let v = query(&s, None, json!({ "content_type": "video",
        "filter": { "contains": { "field": "tags", "value": { "kind": "str", "value": "rust" } } } })).await;
    assert_eq!(v.total, 1);
    // Projects: `tags` resolves to the `tech_stack` column...
    let p = query(&s, None, json!({ "content_type": "project",
        "filter": { "contains": { "field": "tags", "value": { "kind": "str", "value": "wasm" } } } })).await;
    assert_eq!(p.total, 1);
    // ...and `title` resolves to the `name` column.
    let p2 = query(&s, None, json!({ "content_type": "project",
        "filter": { "compare": { "field": "title", "op": "eq", "value": { "kind": "str", "value": "Engine" } } } })).await;
    assert_eq!(p2.total, 1);
}

#[tokio::test]
async fn filter_operators() {
    let s = server().await;
    seed(&s).await; // rust-tips (public), premium (restricted), draft (public, unpublished)

    // In
    let in_q = query(
        &s,
        Some(ADMIN),
        json!({ "content_type": "post",
        "filter": { "in": { "field": "slug", "values": [
            { "kind": "str", "value": "rust-tips" }, { "kind": "str", "value": "premium" } ] } } }),
    )
    .await;
    assert_eq!(in_q.total, 2);
    // Or
    let or_q = query(&s, Some(ADMIN), json!({ "content_type": "post", "filter": { "or": [
        { "compare": { "field": "slug", "op": "eq", "value": { "kind": "str", "value": "rust-tips" } } },
        { "compare": { "field": "slug", "op": "eq", "value": { "kind": "str", "value": "draft" } } } ] } })).await;
    assert_eq!(or_q.total, 2);
    // Not published — the draft
    let not_q = query(&s, Some(ADMIN), json!({ "content_type": "post",
        "filter": { "not": { "compare": { "field": "published", "op": "eq", "value": { "kind": "bool", "value": true } } } } })).await;
    assert_eq!(not_q.total, 1);
    // IsNull published_at — only the draft has no publish date
    let null_q = query(
        &s,
        Some(ADMIN),
        json!({ "content_type": "post",
        "filter": { "is_null": { "field": "published_at" } } }),
    )
    .await;
    assert_eq!(null_q.total, 1);
}

#[tokio::test]
async fn limits_reject_abuse() {
    let s = server().await;
    // `in` list longer than the cap (100) → 400
    let big: Vec<_> = (0..120)
        .map(|i| json!({ "kind": "str", "value": format!("s{i}") }))
        .collect();
    s.post("/api/v1/query")
        .json(&json!({ "content_type": "post", "filter": { "in": { "field": "slug", "values": big } } }))
        .await
        .assert_status(StatusCode::BAD_REQUEST);
    // too many order keys (cap 4) → 400
    let orders: Vec<_> = (0..6)
        .map(|_| json!({ "field": "slug", "direction": "asc" }))
        .collect();
    s.post("/api/v1/query")
        .json(&json!({ "content_type": "post", "order": orders }))
        .await
        .assert_status(StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn text_match_defined_and_ne_operators() {
    let s = server().await;
    seed(&s).await; // "Rust Tips", "Premium" (both published), "Draft" (no publish date)

    // matches: case-insensitive substring on a text field
    let m = query(
        &s,
        Some(ADMIN),
        json!({ "content_type": "post",
        "filter": { "matches": { "field": "title", "pattern": "RUST" } } }),
    )
    .await;
    assert_eq!(m.total, 1);
    // is_defined: only the two published posts have a published_at
    let d = query(
        &s,
        Some(ADMIN),
        json!({ "content_type": "post",
        "filter": { "is_defined": { "field": "published_at" } } }),
    )
    .await;
    assert_eq!(d.total, 2);
    // ne: everything but the draft slug
    let ne = query(&s, Some(ADMIN), json!({ "content_type": "post",
        "filter": { "compare": { "field": "slug", "op": "ne", "value": { "kind": "str", "value": "draft" } } } })).await;
    assert_eq!(ne.total, 2);
}
