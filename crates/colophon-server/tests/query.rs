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
    let code = s.post("/api/v1/query").json(&q).await.status_code().as_u16();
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
        query(&s, Some(ADMIN), json!({ "content_type": "post" })).await.total,
        3
    );
}
