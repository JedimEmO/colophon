//! Media download access control: a blob is served only to a caller some
//! referencing content's live ACL admits (admins bypass; orphans are admin-only;
//! ACL changes re-gate the blob immediately).

mod common;

use axum::http::{HeaderValue, StatusCode, header};
use axum_test::TestServer;
use axum_test::multipart::{MultipartForm, Part};
use colophon_api::{Post, UploadResponse};
use serde_json::json;

use common::{ADMIN, MEMBER, media_harness, server_with_media};

// The 8-byte PNG signature is all `detect_image_type` needs to accept it.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\ncolophon-test-pixels";

fn png_part() -> MultipartForm {
    MultipartForm::new().add_part(
        "file",
        Part::bytes(PNG.to_vec())
            .file_name("pixel.png")
            .mime_type("image/png"),
    )
}

async fn upload(s: &TestServer) -> String {
    let resp = s
        .post("/api/media/upload")
        .authorization_bearer(ADMIN)
        .multipart(png_part())
        .await;
    resp.assert_status_ok();
    resp.json::<UploadResponse>().file_id
}

async fn download_status(s: &TestServer, token: Option<&str>, file_id: &str) -> StatusCode {
    let mut req = s.get(&format!("/api/media/download/{file_id}"));
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    req.await.status_code()
}

#[tokio::test]
async fn public_content_image_is_public() {
    let s = server_with_media().await;
    let img = upload(&s).await;
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Public", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img }))
        .await
        .assert_status(StatusCode::CREATED);
    assert_eq!(download_status(&s, None, &img).await, StatusCode::OK);
}

#[tokio::test]
async fn restricted_content_image_is_gated() {
    let s = server_with_media().await;
    let img = upload(&s).await;
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({
            "title": "Members", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] }
        }))
        .await
        .assert_status(StatusCode::CREATED);
    assert_eq!(download_status(&s, None, &img).await, StatusCode::NOT_FOUND);
    assert_eq!(
        download_status(&s, Some(MEMBER), &img).await,
        StatusCode::OK
    );
    assert_eq!(download_status(&s, Some(ADMIN), &img).await, StatusCode::OK);
}

#[tokio::test]
async fn body_embedded_image_is_tracked() {
    let s = server_with_media().await;
    let img = upload(&s).await;
    // Referenced only via the markdown body (not cover_image_id), restricted.
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({
            "title": "Body", "tags": [], "publish": true,
            "body_markdown": format!("![pic](/api/media/download/{img})"),
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] }
        }))
        .await
        .assert_status(StatusCode::CREATED);
    assert_eq!(download_status(&s, None, &img).await, StatusCode::NOT_FOUND);
    assert_eq!(
        download_status(&s, Some(MEMBER), &img).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn orphan_image_is_admin_only() {
    let s = server_with_media().await;
    let img = upload(&s).await; // referenced by no content
    assert_eq!(download_status(&s, None, &img).await, StatusCode::NOT_FOUND);
    assert_eq!(
        download_status(&s, Some(MEMBER), &img).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(download_status(&s, Some(ADMIN), &img).await, StatusCode::OK);
}

#[tokio::test]
async fn acl_change_regates_image_live() {
    let s = server_with_media().await;
    let img = upload(&s).await;
    let post: Post = s
        .post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Live", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img }))
        .await
        .json();
    // Public post ⇒ image public.
    assert_eq!(download_status(&s, None, &img).await, StatusCode::OK);

    // Restrict the post ⇒ image blocked for anon *immediately* (live ACL; the
    // media reference is unchanged, only the post's ACL).
    s.put(&format!("/api/v1/admin/posts/{}", post.id))
        .authorization_bearer(ADMIN)
        .json(&json!({ "acl": { "read": ["aud:premium"], "write": ["role:editor"] } }))
        .await
        .assert_status_ok();
    assert_eq!(download_status(&s, None, &img).await, StatusCode::NOT_FOUND);
    assert_eq!(
        download_status(&s, Some(MEMBER), &img).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn deleting_content_orphans_its_media() {
    let s = server_with_media().await;
    let img = upload(&s).await;
    let post: Post = s
        .post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Has Image", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] } }))
        .await
        .json();
    assert_eq!(
        download_status(&s, Some(MEMBER), &img).await,
        StatusCode::OK
    );

    // Deleting the only referrer orphans the blob ⇒ admin-only again.
    s.delete(&format!("/api/v1/admin/posts/{}", post.id))
        .authorization_bearer(ADMIN)
        .await
        .assert_status_ok();
    assert_eq!(
        download_status(&s, Some(MEMBER), &img).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(download_status(&s, Some(ADMIN), &img).await, StatusCode::OK);
}

#[tokio::test]
async fn image_shared_by_public_and_restricted_is_public() {
    let s = server_with_media().await;
    let img = upload(&s).await;
    // Same blob referenced by a restricted post AND a public post.
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Restricted", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] } }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Public Too", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img }))
        .await
        .assert_status(StatusCode::CREATED);
    // The public referrer admits everyone.
    assert_eq!(download_status(&s, None, &img).await, StatusCode::OK);
}

#[tokio::test]
async fn session_cookie_carries_member_identity() {
    let s = server_with_media().await;
    let img = upload(&s).await;
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Members", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] } }))
        .await
        .assert_status(StatusCode::CREATED);

    // The member's token in the session cookie (the `<img>` path) grants access.
    let resp = s
        .get(&format!("/api/media/download/{img}"))
        .add_header(
            header::COOKIE,
            HeaderValue::from_str(&format!("colophon_session={MEMBER}")).unwrap(),
        )
        .await;
    assert_eq!(resp.status_code(), StatusCode::OK);
    // No cookie ⇒ blocked.
    assert_eq!(download_status(&s, None, &img).await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn reconcile_backfills_media_references() {
    let h = media_harness().await;
    let s = &h.server;
    let img = upload(s).await;
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Backfill", "body_markdown": "x", "tags": [], "publish": true, "cover_image_id": img,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] } }))
        .await
        .assert_status(StatusCode::CREATED);
    assert_eq!(download_status(s, Some(MEMBER), &img).await, StatusCode::OK);

    // Simulate a pre-feature database: wipe the reference table ⇒ blob orphaned.
    sqlx::query("DELETE FROM media_references")
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(
        download_status(s, Some(MEMBER), &img).await,
        StatusCode::NOT_FOUND
    );

    // The startup reconcile rebuilds references from existing content.
    h.service.reconcile_media_references().await.unwrap();
    assert_eq!(download_status(s, Some(MEMBER), &img).await, StatusCode::OK);
}
