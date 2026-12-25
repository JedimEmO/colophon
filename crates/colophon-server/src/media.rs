//! Media uploads: disk-backed storage + the generated `MediaServiceTrait` impl
//! (admin streaming upload, public ranged download).
//!
//! v1 scope notes: uploads are buffered fully in memory (bounded by the 10 MiB
//! contract cap) rather than streamed to disk, and there is no orphan cleanup —
//! deleting content does not remove media it referenced. Both are acceptable at
//! single-author scale and are the obvious next iteration if media volume grows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::put;
use axum::{Json, Router};
use colophon_api::{
    MediaServiceDownloadByFileIdPath, MediaServiceFileError, MediaServiceTrait,
    MediaServiceUploadPart, MediaServiceUploadPath, UploadResponse,
};
use ras_auth_core::AuthProvider;
use ras_file_core::{DownloadResponse, FileRequestContext, JsonResponse, UploadSummary};
use sqlx::sqlite::SqlitePool;
use tracing::error;

use crate::access::Principal;
use crate::service::CmsServiceImpl;

/// Detect a supported image from its leading bytes, returning the canonical
/// content-type. The stored type is derived from the *bytes*, never trusted from
/// the client's multipart declaration (defense-in-depth against type spoofing).
fn detect_image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

const NOT_AN_IMAGE: &str = "uploaded file is not a valid image (PNG, JPEG, WebP, or GIF)";

/// File extension for a (already validated) image content-type.
fn ext_for(content_type: &str) -> &'static str {
    match content_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "bin",
    }
}

/// A media metadata row, used by the backup/restore archive.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct MediaRecord {
    pub id: String,
    pub original_name: String,
    pub content_type: Option<String>,
    pub size: i64,
    pub stored_path: String,
    pub uploaded_at: String,
}

pub struct MediaStorage {
    dir: PathBuf,
    pool: SqlitePool,
}

impl MediaStorage {
    pub fn new(dir: impl Into<PathBuf>, pool: SqlitePool) -> Self {
        Self {
            dir: dir.into(),
            pool,
        }
    }

    /// Persist already-validated image bytes. `content_type` is the type
    /// detected from the bytes (see [`detect_image_type`]), not the client claim.
    async fn save(
        &self,
        data: Vec<u8>,
        original_name: &str,
        content_type: &str,
    ) -> anyhow::Result<UploadResponse> {
        let id = uuid::Uuid::now_v7().to_string();
        let stored = format!("{id}.{}", ext_for(content_type));
        tokio::fs::create_dir_all(&self.dir).await?;
        tokio::fs::write(self.dir.join(&stored), &data).await?;
        let size = data.len() as u64;
        sqlx::query(
            "INSERT INTO media (id, original_name, content_type, size, stored_path, uploaded_at) \
             VALUES (?,?,?,?,?,?)",
        )
        .bind(&id)
        .bind(original_name)
        .bind(content_type)
        .bind(size as i64)
        .bind(&stored)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(UploadResponse {
            file_id: id,
            file_name: original_name.to_string(),
            size,
        })
    }

    // ---- backup / restore ----

    /// All media metadata rows (for backup).
    pub async fn list_records(&self) -> anyhow::Result<Vec<MediaRecord>> {
        let rows = sqlx::query_as::<_, MediaRecord>(
            "SELECT id, original_name, content_type, size, stored_path, uploaded_at \
             FROM media ORDER BY uploaded_at",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Read the stored blob bytes for a `stored_path`.
    pub async fn read_stored(&self, stored_path: &str) -> anyhow::Result<Vec<u8>> {
        Ok(tokio::fs::read(self.dir.join(stored_path)).await?)
    }

    /// Delete all media rows (restore wipes before re-inserting).
    pub async fn clear(&self) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM media").execute(&self.pool).await?;
        Ok(())
    }

    /// Re-create a media record and write its blob (used by restore).
    pub async fn restore_record(&self, rec: &MediaRecord, bytes: &[u8]) -> anyhow::Result<()> {
        tokio::fs::create_dir_all(&self.dir).await?;
        tokio::fs::write(self.dir.join(&rec.stored_path), bytes).await?;
        sqlx::query(
            "INSERT INTO media (id, original_name, content_type, size, stored_path, uploaded_at) \
             VALUES (?,?,?,?,?,?)",
        )
        .bind(&rec.id)
        .bind(&rec.original_name)
        .bind(&rec.content_type)
        .bind(rec.size)
        .bind(&rec.stored_path)
        .bind(&rec.uploaded_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn get(&self, file_id: &str) -> anyhow::Result<Option<(Vec<u8>, Option<String>)>> {
        let row: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT stored_path, content_type FROM media WHERE id = ?")
                .bind(file_id)
                .fetch_optional(&self.pool)
                .await?;
        match row {
            None => Ok(None),
            Some((stored, content_type)) => {
                let data = tokio::fs::read(self.dir.join(&stored)).await?;
                Ok(Some((data, content_type)))
            }
        }
    }
}

#[derive(Default)]
pub struct UploadState {
    response: Option<UploadResponse>,
}

pub struct MediaServiceImpl {
    storage: Arc<MediaStorage>,
}

impl MediaServiceImpl {
    pub fn new(storage: Arc<MediaStorage>) -> Self {
        Self { storage }
    }
}

#[async_trait]
impl MediaServiceTrait for MediaServiceImpl {
    type UploadState = UploadState;

    async fn upload_begin(
        &self,
        _ctx: &FileRequestContext<'_>,
        _path: &MediaServiceUploadPath,
    ) -> Result<Self::UploadState, MediaServiceFileError> {
        Ok(UploadState::default())
    }

    async fn upload_part(
        &self,
        _ctx: &FileRequestContext<'_>,
        _path: &MediaServiceUploadPath,
        state: &mut Self::UploadState,
        part: &mut MediaServiceUploadPart<'_>,
    ) -> Result<(), MediaServiceFileError> {
        match part {
            MediaServiceUploadPart::File(file) => {
                let name = file.file_name().unwrap_or("upload").to_string();
                let mut data = Vec::new();
                while let Some(chunk) = file.next_chunk().await? {
                    data.extend_from_slice(&chunk);
                }
                // Validate by magic bytes, not the client-declared content type.
                let Some(content_type) = detect_image_type(&data) else {
                    return Err(MediaServiceFileError::BadRequest(NOT_AN_IMAGE.to_string()));
                };
                let response = self
                    .storage
                    .save(data, &name, content_type)
                    .await
                    .map_err(|e| {
                        error!(error = %e, "failed to store uploaded media");
                        MediaServiceFileError::Internal
                    })?;
                state.response = Some(response);
            }
        }
        Ok(())
    }

    async fn upload_finish(
        &self,
        _ctx: &FileRequestContext<'_>,
        _path: &MediaServiceUploadPath,
        state: Self::UploadState,
        _summary: UploadSummary,
    ) -> Result<JsonResponse<UploadResponse>, MediaServiceFileError> {
        state.response.map(JsonResponse::ok).ok_or_else(|| {
            MediaServiceFileError::handler_contract("upload finished without a file")
        })
    }

    async fn download_by_file_id(
        &self,
        _ctx: &FileRequestContext<'_>,
        path: MediaServiceDownloadByFileIdPath,
    ) -> Result<DownloadResponse, MediaServiceFileError> {
        let (data, content_type) = self
            .storage
            .get(&path.file_id)
            .await
            .map_err(|e| {
                error!(error = %e, "failed to read media");
                MediaServiceFileError::Internal
            })?
            .ok_or(MediaServiceFileError::NotFound)?;

        let size = data.len() as u64;
        let mut response = DownloadResponse::bytes(data).content_length(size)?;
        // Images were content-type-restricted at upload, so serving the stored
        // type inline is safe and lets <img> render them.
        if let Some(content_type) = content_type {
            response = response.content_type(content_type)?;
        }
        Ok(response)
    }
}

// ---------------------------------------------------------------------------
// Upload tickets
// ---------------------------------------------------------------------------

const TICKET_TTL: Duration = Duration::from_secs(600);
/// The same cap as the multipart upload in the API contract.
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// One-time upload addresses. An MCP tool can't take a file, and its caller
/// doesn't hold the bearer token, so an admin's tool call gets an address that
/// accepts a single image instead.
pub struct UploadTickets {
    storage: Arc<MediaStorage>,
    /// File name and time of issue, by ticket.
    issued: Mutex<HashMap<String, (String, Instant)>>,
}

impl UploadTickets {
    pub fn new(storage: Arc<MediaStorage>) -> Self {
        Self {
            storage,
            issued: Mutex::default(),
        }
    }

    /// The path that takes the image. The caller must be allowed to upload.
    pub fn issue(&self, file_name: String) -> String {
        let ticket = uuid::Uuid::new_v4().to_string();
        let path = format!("/api/media/upload/{ticket}");
        let mut issued = self.issued.lock().unwrap();
        issued.retain(|_, (_, at)| at.elapsed() < TICKET_TTL);
        issued.insert(ticket, (file_name, Instant::now()));
        path
    }

    fn redeem(&self, ticket: &str) -> Option<String> {
        let (file_name, at) = self.issued.lock().unwrap().remove(ticket)?;
        (at.elapsed() < TICKET_TTL).then_some(file_name)
    }
}

pub fn ticket_router(tickets: Arc<UploadTickets>) -> Router {
    Router::new()
        .route("/api/media/upload/{ticket}", put(upload_with_ticket))
        .layer(DefaultBodyLimit::max(MAX_IMAGE_BYTES))
        .with_state(tickets)
}

async fn upload_with_ticket(
    State(tickets): State<Arc<UploadTickets>>,
    Path(ticket): Path<String>,
    data: Bytes,
) -> Response {
    let Some(file_name) = tickets.redeem(&ticket) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(content_type) = detect_image_type(&data) else {
        return (StatusCode::BAD_REQUEST, NOT_AN_IMAGE).into_response();
    };
    match tickets
        .storage
        .save(data.into(), &file_name, content_type)
        .await
    {
        Ok(upload) => Json(upload).into_response(),
        Err(e) => {
            error!(error = %e, "failed to store uploaded media");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

// ---------------------------------------------------------------------------
// Download access guard
// ---------------------------------------------------------------------------

/// Cookie names the guard accepts (prod uses the `__Host-` prefix; dev can't, as
/// it requires `Secure` which isn't sent over plain http).
const SESSION_COOKIES: [&str; 2] = ["__Host-colophon_session", "colophon_session"];

#[derive(Clone)]
pub struct MediaGuardState {
    pub service: Arc<CmsServiceImpl>,
    pub auth: Arc<dyn AuthProvider>,
}

/// The caller's credential for a media download: a session cookie (so `<img>`
/// loads authenticate) or a bearer token.
fn media_token(headers: &HeaderMap) -> Option<String> {
    if let Some(token) = crate::auth::bearer_token(headers) {
        return Some(token);
    }
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    for pair in cookies.split(';') {
        let pair = pair.trim();
        for name in SESSION_COOKIES {
            if let Some(value) = pair
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('='))
            {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Guard for `/api/media/download/{id}`: serve a blob only to a caller some
/// referencing content's live ACL admits (admins always; no referrer ⇒ 404 —
/// fail closed). Non-download media routes (upload) pass through to their own
/// auth gate.
pub async fn media_acl_guard(
    State(state): State<MediaGuardState>,
    req: Request,
    next: Next,
) -> Response {
    let Some(file_id) = req.uri().path().strip_prefix("/api/media/download/") else {
        return next.run(req).await; // not a download — leave upload to its own gate
    };
    let file_id = file_id.to_string();

    let principal = match media_token(req.headers()) {
        Some(token) => match state.auth.authenticate(token).await {
            Ok(user) => state.service.principal_of(&user),
            Err(_) => Principal::anonymous(),
        },
        None => Principal::anonymous(),
    };

    if state.service.media_allows_read(&file_id, &principal).await {
        next.run(req).await
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}
