//! Medium tests for the media service: admin-gated upload, magic-byte
//! validation (the stored type comes from the bytes, not the client claim), and
//! public ranged download.

use std::sync::Arc;

use axum::http::{StatusCode, header};
use axum_test::TestServer;
use axum_test::multipart::{MultipartForm, Part};
use colophon_api::{MediaServiceBuilder, UploadResponse};
use colophon_server::auth::StaticTokenAuthProvider;
use colophon_server::media::{MediaServiceImpl, MediaStorage};
use colophon_server::sqlite::memory_pool;

const TOKEN: &str = "test-token";
// 8-byte PNG signature is all `detect_image_type` needs to accept it.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\ncolophon-test-pixels";

async fn media_server() -> TestServer {
    let pool = memory_pool().await.expect("memory pool");
    let dir = std::env::temp_dir().join(format!("cms-media-test-{}", uuid::Uuid::now_v7()));
    let storage = Arc::new(MediaStorage::new(dir, pool));
    let auth = StaticTokenAuthProvider::new(TOKEN, "tester", ["content:write".to_string()]);
    let router = MediaServiceBuilder::new(MediaServiceImpl::new(storage))
        .auth_provider(auth)
        .build();
    TestServer::new(router).expect("test server")
}

fn png_part() -> MultipartForm {
    MultipartForm::new().add_part(
        "file",
        Part::bytes(PNG.to_vec())
            .file_name("pixel.png")
            .mime_type("image/png"),
    )
}

#[tokio::test]
async fn upload_requires_auth() {
    let server = media_server().await;
    server
        .post("/api/media/upload")
        .multipart(png_part())
        .await
        .assert_status_unauthorized();
}

#[tokio::test]
async fn upload_then_download_round_trip() {
    let server = media_server().await;

    let resp = server
        .post("/api/media/upload")
        .authorization_bearer(TOKEN)
        .multipart(png_part())
        .await;
    resp.assert_status_ok();
    let upload: UploadResponse = resp.json();
    assert_eq!(upload.size, PNG.len() as u64);
    assert!(!upload.file_id.is_empty());

    // Public download (no auth) returns the bytes with the detected image type.
    let dl = server
        .get(&format!("/api/media/download/{}", upload.file_id))
        .await;
    dl.assert_status_ok();
    assert!(
        dl.header(header::CONTENT_TYPE)
            .to_str()
            .unwrap()
            .starts_with("image/png")
    );
    assert_eq!(dl.as_bytes().as_ref(), PNG);
}

#[tokio::test]
async fn upload_rejects_non_image_bytes() {
    let server = media_server().await;
    // Claims image/png (passes the contract's content-type check) but the bytes
    // aren't an image — the magic-byte check must reject it.
    let form = MultipartForm::new().add_part(
        "file",
        Part::bytes(b"<html>definitely not a png</html>".to_vec())
            .file_name("evil.png")
            .mime_type("image/png"),
    );
    server
        .post("/api/media/upload")
        .authorization_bearer(TOKEN)
        .multipart(form)
        .await
        .assert_status(StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn download_missing_is_404() {
    let server = media_server().await;
    server
        .get("/api/media/download/does-not-exist")
        .await
        .assert_status_not_found();
}
