//! Full backup/restore, implemented as a RAS `file_service!` (`BackupService`):
//! `DOWNLOAD backup` streams a gzipped tar of `data.json` (all content + media
//! metadata) plus the media blobs under `media/`; `UPLOAD restore` takes that
//! archive back and replaces the current data. Both are `content:write` (auth is
//! enforced by the macro, same as MediaService), and the routes are
//! `/api/v1/admin/backup` and `/api/v1/admin/restore`.
//!
//! Restore is destructive (wipes content tables + media before re-inserting). It
//! reuses the same repositories as the REST/MCP layers, so ids, slugs, and
//! timestamps round-trip exactly.

use std::collections::HashMap;
use std::path::PathBuf;

use async_trait::async_trait;
use colophon_api::{
    BackupServiceBackupPath, BackupServiceFileError, BackupServiceRestorePart,
    BackupServiceRestorePath, BackupServiceTrait, Post, Profile, Project, RestoreSummary,
    SiteSettings, Video,
};
use ras_file_core::{DownloadResponse, FileRequestContext, JsonResponse, UploadSummary};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqlitePool;
use tracing::{error, warn};

use crate::media::{MediaRecord, MediaStorage};
use crate::profile_repo::SqliteProfileRepository;
use crate::projects_repo::SqliteProjectRepository;
use crate::repo::{
    ContentRepository, ListFilter, ProfileRepository, SiteSettingsRepository, StatusFilter,
};
use crate::site_repo::SqliteSiteSettingsRepository;
use crate::sqlite::SqlitePostRepository;
use crate::videos_repo::SqliteVideoRepository;

const BACKUP_FORMAT: &str = "colophon-backup";
/// Older archives written before the rename; still accepted on restore.
const LEGACY_BACKUP_FORMAT: &str = "mathiascodes-backup";
const BACKUP_VERSION: u32 = 1;

/// Parsed restore archive: the `data.json` bytes + `stored_path -> blob` map.
type ParsedArchive = (Vec<u8>, HashMap<String, Vec<u8>>);

#[derive(Serialize, Deserialize)]
struct BackupDocument {
    format: String,
    version: u32,
    exported_at: String,
    posts: Vec<Post>,
    videos: Vec<Video>,
    projects: Vec<Project>,
    profile: Profile,
    site_settings: SiteSettings,
    media: Vec<MediaRecord>,
}

pub struct BackupServiceImpl {
    pool: SqlitePool,
    uploads_dir: PathBuf,
}

impl BackupServiceImpl {
    pub fn new(pool: SqlitePool, uploads_dir: PathBuf) -> Self {
        Self { pool, uploads_dir }
    }

    fn media(&self) -> MediaStorage {
        MediaStorage::new(self.uploads_dir.clone(), self.pool.clone())
    }

    async fn build_backup(&self) -> Result<Vec<u8>, BackupServiceFileError> {
        let media = self.media();
        let doc = BackupDocument {
            format: BACKUP_FORMAT.to_string(),
            version: BACKUP_VERSION,
            exported_at: chrono::Utc::now().to_rfc3339(),
            posts: all_items(&SqlitePostRepository::new(self.pool.clone()))
                .await
                .map_err(internal)?,
            videos: all_items(&SqliteVideoRepository::new(self.pool.clone()))
                .await
                .map_err(internal)?,
            projects: all_items(&SqliteProjectRepository::new(self.pool.clone()))
                .await
                .map_err(internal)?,
            profile: SqliteProfileRepository::new(self.pool.clone())
                .get()
                .await
                .map_err(internal)?,
            site_settings: SqliteSiteSettingsRepository::new(self.pool.clone())
                .get()
                .await
                .map_err(internal)?,
            media: media.list_records().await.map_err(internal)?,
        };

        // Gather media blobs; skip any whose file is missing rather than failing.
        let mut blobs: Vec<(String, Vec<u8>)> = Vec::new();
        for rec in &doc.media {
            match media.read_stored(&rec.stored_path).await {
                Ok(bytes) => blobs.push((rec.stored_path.clone(), bytes)),
                Err(e) => {
                    warn!(file = %rec.stored_path, error = %e, "backup: skipping unreadable media")
                }
            }
        }

        let json = serde_json::to_vec_pretty(&doc).map_err(internal)?;
        tokio::task::spawn_blocking(move || build_archive(&json, &blobs))
            .await
            .map_err(internal)?
            .map_err(internal)
    }

    async fn apply_restore(&self, raw: Vec<u8>) -> Result<RestoreSummary, BackupServiceFileError> {
        let (data, media_files) = tokio::task::spawn_blocking(move || parse_archive(&raw))
            .await
            .map_err(internal)?
            .map_err(|e| BackupServiceFileError::BadRequest(format!("invalid archive: {e}")))?;

        let doc: BackupDocument = serde_json::from_slice(&data)
            .map_err(|e| BackupServiceFileError::BadRequest(format!("invalid data.json: {e}")))?;
        if doc.format != BACKUP_FORMAT && doc.format != LEGACY_BACKUP_FORMAT {
            return Err(BackupServiceFileError::BadRequest(format!(
                "unrecognized backup format: {}",
                doc.format
            )));
        }

        let media = self.media();

        // Wipe existing content (destructive replace).
        for table in ["posts", "videos", "projects"] {
            sqlx::query(&format!("DELETE FROM {table}"))
                .execute(&self.pool)
                .await
                .map_err(internal)?;
        }
        media.clear().await.map_err(internal)?;

        // Re-insert via the repositories (preserves ids/slugs/timestamps).
        let posts = SqlitePostRepository::new(self.pool.clone());
        for p in &doc.posts {
            posts.create(p).await.map_err(internal)?;
        }
        let videos = SqliteVideoRepository::new(self.pool.clone());
        for v in &doc.videos {
            videos.create(v).await.map_err(internal)?;
        }
        let projects = SqliteProjectRepository::new(self.pool.clone());
        for pr in &doc.projects {
            projects.create(pr).await.map_err(internal)?;
        }
        SqliteProfileRepository::new(self.pool.clone())
            .update(&doc.profile)
            .await
            .map_err(internal)?;
        SqliteSiteSettingsRepository::new(self.pool.clone())
            .update(&doc.site_settings)
            .await
            .map_err(internal)?;

        // Restore media blobs whose bytes are present in the archive.
        let mut media_restored = 0u64;
        for rec in &doc.media {
            if let Some(bytes) = media_files.get(&rec.stored_path) {
                media.restore_record(rec, bytes).await.map_err(internal)?;
                media_restored += 1;
            } else {
                warn!(file = %rec.stored_path, "restore: media blob missing from archive");
            }
        }

        Ok(RestoreSummary {
            posts: doc.posts.len() as u64,
            videos: doc.videos.len() as u64,
            projects: doc.projects.len() as u64,
            media: media_restored,
        })
    }
}

/// Accumulates the uploaded archive bytes across `restore_part` calls.
#[derive(Default)]
pub struct RestoreUpload {
    data: Vec<u8>,
}

#[async_trait]
impl BackupServiceTrait for BackupServiceImpl {
    type RestoreState = RestoreUpload;

    async fn backup(
        &self,
        _ctx: &FileRequestContext<'_>,
        _path: BackupServiceBackupPath,
    ) -> Result<DownloadResponse, BackupServiceFileError> {
        let archive = self.build_backup().await?;
        let size = archive.len() as u64;
        Ok(DownloadResponse::bytes(archive)
            .content_length(size)?
            .content_type("application/gzip")?)
    }

    async fn restore_begin(
        &self,
        _ctx: &FileRequestContext<'_>,
        _path: &BackupServiceRestorePath,
    ) -> Result<Self::RestoreState, BackupServiceFileError> {
        Ok(RestoreUpload::default())
    }

    async fn restore_part(
        &self,
        _ctx: &FileRequestContext<'_>,
        _path: &BackupServiceRestorePath,
        state: &mut Self::RestoreState,
        part: &mut BackupServiceRestorePart<'_>,
    ) -> Result<(), BackupServiceFileError> {
        match part {
            BackupServiceRestorePart::File(file) => {
                while let Some(chunk) = file.next_chunk().await? {
                    state.data.extend_from_slice(&chunk);
                }
            }
        }
        Ok(())
    }

    async fn restore_finish(
        &self,
        _ctx: &FileRequestContext<'_>,
        _path: &BackupServiceRestorePath,
        state: Self::RestoreState,
        _summary: UploadSummary,
    ) -> Result<JsonResponse<RestoreSummary>, BackupServiceFileError> {
        let summary = self.apply_restore(state.data).await?;
        Ok(JsonResponse::ok(summary))
    }
}

fn internal(e: impl std::fmt::Display) -> BackupServiceFileError {
    error!(error = %e, "backup/restore failure");
    BackupServiceFileError::Internal
}

/// Page through a content repository to collect every item (incl. drafts).
async fn all_items<T, R: ContentRepository<T> + ?Sized>(repo: &R) -> anyhow::Result<Vec<T>> {
    let mut out = Vec::new();
    let mut page = 1u32;
    loop {
        let (items, total) = repo
            .list(&ListFilter {
                status: StatusFilter::All,
                tag: None,
                page,
                per_page: 100,
                access: crate::access::AccessPredicate::AllowAll,
            })
            .await?;
        let n = items.len();
        out.extend(items);
        if n == 0 || out.len() as u64 >= total {
            break;
        }
        page += 1;
    }
    Ok(out)
}

// ---- tar.gz (sync; run inside spawn_blocking) ------------------------------

fn add_entry<W: std::io::Write>(
    tar: &mut tar::Builder<W>,
    path: &str,
    bytes: &[u8],
) -> std::io::Result<()> {
    let mut h = tar::Header::new_gnu();
    h.set_size(bytes.len() as u64);
    h.set_mode(0o644);
    h.set_mtime(0);
    tar.append_data(&mut h, path, bytes)
}

fn build_archive(json: &[u8], media: &[(String, Vec<u8>)]) -> std::io::Result<Vec<u8>> {
    use flate2::{Compression, write::GzEncoder};
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut tar = tar::Builder::new(&mut enc);
        add_entry(&mut tar, "data.json", json)?;
        for (name, bytes) in media {
            add_entry(&mut tar, &format!("media/{name}"), bytes)?;
        }
        tar.finish()?;
    }
    enc.finish()
}

fn parse_archive(bytes: &[u8]) -> std::io::Result<ParsedArchive> {
    use flate2::read::GzDecoder;
    use std::io::Read;
    let mut ar = tar::Archive::new(GzDecoder::new(bytes));
    let mut data = Vec::new();
    let mut media = HashMap::new();
    for entry in ar.entries()? {
        let mut e = entry?;
        let path = e.path()?.to_string_lossy().into_owned();
        let mut buf = Vec::new();
        e.read_to_end(&mut buf)?;
        if path == "data.json" {
            data = buf;
        } else if let Some(name) = path.strip_prefix("media/") {
            media.insert(name.to_string(), buf);
        }
    }
    Ok((data, media))
}
