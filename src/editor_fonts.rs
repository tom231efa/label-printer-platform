//! Platform font library storage (SQLite schema v10), quota management, deduplication,
//! audit logging, and authenticated HTTP API routes.
use crate::{
    AppState,
    editor_api::{UploadPermit, blocking, blocking_with_upload},
    error::{ApiResult, AppError},
    model::now,
    store::{Store, audit},
};
use anyhow::{Result, bail};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub use crate::editor_fonts_parse::{
    FontFormat, MAX_FAMILY_CHARS, MAX_FILENAME_CHARS, MAX_FONT_UPLOAD_BYTES, PreparedFont,
    is_valid_font_id, prepare_font, sanitize_file_name, sanitize_font_family,
};

/// Default platform font count cap (configurable via `LP_FONT_MAX_COUNT`).
pub const DEFAULT_FONT_QUOTA_COUNT: u64 = 200;
/// Default platform font library total size cap in MiB (1 GiB, via `LP_FONT_MAX_TOTAL_MB`).
pub const DEFAULT_FONT_QUOTA_TOTAL_MB: u64 = 1024;
pub const DEFAULT_FONT_QUOTA_BYTES: u64 = DEFAULT_FONT_QUOTA_TOTAL_MB * 1024 * 1024;
/// Covers 15 MiB raw or base64-encoded JSON upload payloads.
const MAX_FONT_UPLOAD_BODY_BYTES: usize = 22 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontQuota {
    pub max_count: u64,
    pub max_bytes: u64,
}

impl Default for FontQuota {
    fn default() -> Self {
        Self {
            max_count: DEFAULT_FONT_QUOTA_COUNT,
            max_bytes: DEFAULT_FONT_QUOTA_BYTES,
        }
    }
}

impl FontQuota {
    pub fn from_env() -> Self {
        let mut quota = Self::default();
        if let Ok(raw) = std::env::var("LP_FONT_MAX_COUNT") {
            match raw.trim().parse::<u64>() {
                Ok(n) if n > 0 => quota.max_count = n,
                _ => eprintln!("warning: ignoring invalid LP_FONT_MAX_COUNT={raw:?}"),
            }
        }
        if let Ok(raw) = std::env::var("LP_FONT_MAX_TOTAL_MB") {
            match raw.trim().parse::<u64>() {
                Ok(mb) if mb > 0 => quota.max_bytes = mb.saturating_mul(1024 * 1024),
                _ => eprintln!("warning: ignoring invalid LP_FONT_MAX_TOTAL_MB={raw:?}"),
            }
        }
        quota
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FontSummary {
    pub id: String,
    pub family: String,
    pub file_name: String,
    pub format: String,
    pub mime_type: String,
    pub byte_len: usize,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FontUploadResult {
    pub font: FontSummary,
    pub deduplicated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FontQuotaStatus {
    pub used_count: u64,
    pub max_count: u64,
    pub used_bytes: u64,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FontListResponse {
    pub fonts: Vec<FontSummary>,
    pub quota: FontQuotaStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFont {
    pub summary: FontSummary,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub enum FontStoreError {
    BadRequest(String),
    QuotaExceeded(String),
    Conflict(String),
    Internal(anyhow::Error),
}

impl std::fmt::Display for FontStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadRequest(msg) | Self::QuotaExceeded(msg) | Self::Conflict(msg) => {
                f.write_str(msg)
            }
            Self::Internal(err) => std::fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for FontStoreError {}

impl From<anyhow::Error> for FontStoreError {
    fn from(err: anyhow::Error) -> Self {
        Self::Internal(err)
    }
}

impl From<FontStoreError> for AppError {
    fn from(err: FontStoreError) -> Self {
        match err {
            FontStoreError::BadRequest(msg) => AppError::bad(msg),
            FontStoreError::QuotaExceeded(msg) | FontStoreError::Conflict(msg) => {
                AppError::conflict(msg)
            }
            FontStoreError::Internal(err) => AppError::from(err),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteFontOutcome {
    Deleted,
    NotFound,
}

/// Applies schema v10 additions idempotently: creates `editor_fonts` table and index.
pub(crate) fn initialize(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS editor_fonts (
            id TEXT PRIMARY KEY,
            family TEXT NOT NULL,
            file_name TEXT NOT NULL,
            format TEXT NOT NULL,
            mime_type TEXT NOT NULL,
            byte_len INTEGER NOT NULL,
            bytes BLOB NOT NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS editor_fonts_created
            ON editor_fonts(created_at DESC, id ASC);",
    )?;
    Ok(())
}

fn disambiguate_family(base: &str, existing_lower: &HashSet<String>) -> String {
    if !existing_lower.contains(&base.to_lowercase()) {
        return base.to_owned();
    }
    for suffix_num in 2..=9999u32 {
        let suffix = format!(" {suffix_num}");
        let max_base_chars = MAX_FAMILY_CHARS.saturating_sub(suffix.len());
        let trimmed_base: String = base.chars().take(max_base_chars).collect();
        let candidate = format!("{}{suffix}", trimmed_base.trim_end());
        if !existing_lower.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    base.to_owned()
}

fn map_summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FontSummary> {
    Ok(FontSummary {
        id: r.get(0)?,
        family: r.get(1)?,
        file_name: r.get(2)?,
        format: r.get(3)?,
        mime_type: r.get(4)?,
        byte_len: r.get::<_, i64>(5)? as usize,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

impl Store {
    pub fn list_editor_fonts(&self) -> Result<Vec<FontSummary>> {
        let c = self.lock()?;
        let mut stmt = c.prepare(
            "SELECT id, family, file_name, format, mime_type, byte_len, created_at, updated_at
             FROM editor_fonts
             ORDER BY created_at DESC, id ASC",
        )?;
        let rows = stmt
            .query_map([], map_summary_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn editor_fonts_with_quota(&self, quota: FontQuota) -> Result<FontListResponse> {
        let fonts = self.list_editor_fonts()?;
        let used_count = fonts.len() as u64;
        let used_bytes = fonts
            .iter()
            .fold(0u64, |acc, item| acc.saturating_add(item.byte_len as u64));
        Ok(FontListResponse {
            fonts,
            quota: FontQuotaStatus {
                used_count,
                max_count: quota.max_count,
                used_bytes,
                max_bytes: quota.max_bytes,
            },
        })
    }

    pub fn save_editor_font(
        &self,
        payload: &[u8],
        raw_file_name: Option<&str>,
        requested_family: Option<&str>,
    ) -> Result<FontUploadResult, FontStoreError> {
        self.save_editor_font_with_quota(
            payload,
            raw_file_name,
            requested_family,
            FontQuota::from_env(),
            now(),
        )
    }

    pub fn save_editor_font_with_quota(
        &self,
        payload: &[u8],
        raw_file_name: Option<&str>,
        requested_family: Option<&str>,
        quota: FontQuota,
        at: i64,
    ) -> Result<FontUploadResult, FontStoreError> {
        let prepared = prepare_font(payload, raw_file_name, requested_family)
            .map_err(|e| FontStoreError::BadRequest(e.to_string()))?;
        let c = self.lock()?;
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;

        let existing: Option<FontSummary> = tx
            .query_row(
                "SELECT id, family, file_name, format, mime_type, byte_len, created_at, updated_at
                 FROM editor_fonts WHERE id = ?1",
                [&prepared.id],
                map_summary_row,
            )
            .optional()
            .map_err(anyhow::Error::from)?;
        if let Some(font) = existing {
            return Ok(FontUploadResult {
                font,
                deduplicated: true,
            });
        }

        let (count, used_bytes): (i64, i64) = tx
            .query_row(
                "SELECT count(*), COALESCE(SUM(byte_len), 0) FROM editor_fonts",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(anyhow::Error::from)?;
        if (count.max(0) as u64) >= quota.max_count {
            return Err(FontStoreError::QuotaExceeded("平台字体数量已满".into()));
        }
        let next_bytes = (used_bytes.max(0) as u64).saturating_add(prepared.bytes.len() as u64);
        if next_bytes > quota.max_bytes {
            return Err(FontStoreError::QuotaExceeded("平台字体空间已满".into()));
        }

        let existing_families: HashSet<String> = {
            let mut stmt = tx
                .prepare("SELECT family FROM editor_fonts")
                .map_err(anyhow::Error::from)?;
            stmt.query_map([], |r| r.get::<_, String>(0))
                .map_err(anyhow::Error::from)?
                .map(|res| res.map(|s| s.to_lowercase()))
                .collect::<std::result::Result<HashSet<_>, _>>()
                .map_err(anyhow::Error::from)?
        };
        let final_family = disambiguate_family(&prepared.family, &existing_families);
        let byte_len = prepared.bytes.len();

        tx.execute(
            "INSERT INTO editor_fonts(id, family, file_name, format, mime_type, byte_len, bytes, created_at, updated_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                prepared.id,
                final_family,
                prepared.file_name,
                prepared.format,
                prepared.mime_type,
                byte_len as i64,
                prepared.bytes,
                at,
                at,
            ],
        )
        .map_err(anyhow::Error::from)?;
        audit(
            &tx,
            "font.uploaded",
            &prepared.id,
            &format!("上传平台字体：{final_family}"),
        )?;
        tx.commit().map_err(anyhow::Error::from)?;

        Ok(FontUploadResult {
            font: FontSummary {
                id: prepared.id,
                family: final_family,
                file_name: prepared.file_name,
                format: prepared.format.to_owned(),
                mime_type: prepared.mime_type.to_owned(),
                byte_len,
                created_at: at,
                updated_at: at,
            },
            deduplicated: false,
        })
    }

    pub fn editor_font(&self, id: &str) -> Result<Option<StoredFont>> {
        if !is_valid_font_id(id) {
            bail!("字体编号无效");
        }
        let c = self.lock()?;
        let row = c
            .query_row(
                "SELECT id, family, file_name, format, mime_type, byte_len, created_at, updated_at, bytes
                 FROM editor_fonts WHERE id = ?1",
                [id],
                |r| {
                    Ok(StoredFont {
                        summary: map_summary_row(r)?,
                        bytes: r.get(8)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn rename_editor_font(
        &self,
        id: &str,
        raw_family: &str,
        at: i64,
    ) -> Result<Option<FontSummary>, FontStoreError> {
        if !is_valid_font_id(id) {
            return Err(FontStoreError::BadRequest("字体编号无效".into()));
        }
        let family = sanitize_font_family(raw_family);
        if family.is_empty() {
            return Err(FontStoreError::BadRequest("字体名无效".into()));
        }
        let c = self.lock()?;
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        let current: Option<FontSummary> = tx
            .query_row(
                "SELECT id, family, file_name, format, mime_type, byte_len, created_at, updated_at
                 FROM editor_fonts WHERE id = ?1",
                [id],
                map_summary_row,
            )
            .optional()
            .map_err(anyhow::Error::from)?;
        let Some(mut summary) = current else {
            return Ok(None);
        };
        let conflict: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM editor_fonts WHERE id != ?1 AND LOWER(family) = LOWER(?2))",
                params![id, family],
                |r| r.get(0),
            )
            .map_err(anyhow::Error::from)?;
        if conflict {
            return Err(FontStoreError::Conflict("字体名已存在".into()));
        }
        tx.execute(
            "UPDATE editor_fonts SET family = ?1, updated_at = ?2 WHERE id = ?3",
            params![family, at, id],
        )
        .map_err(anyhow::Error::from)?;
        audit(
            &tx,
            "font.renamed",
            id,
            &format!("重命名平台字体：{family}"),
        )?;
        tx.commit().map_err(anyhow::Error::from)?;
        summary.family = family;
        summary.updated_at = at;
        Ok(Some(summary))
    }

    pub fn delete_editor_font(&self, id: &str) -> Result<DeleteFontOutcome> {
        if !is_valid_font_id(id) {
            bail!("字体编号无效");
        }
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        let family: Option<String> = tx
            .query_row("SELECT family FROM editor_fonts WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(family) = family else {
            return Ok(DeleteFontOutcome::NotFound);
        };
        tx.execute("DELETE FROM editor_fonts WHERE id = ?1", [id])?;
        audit(&tx, "font.deleted", id, &format!("删除平台字体：{family}"))?;
        tx.commit()?;
        Ok(DeleteFontOutcome::Deleted)
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/editor/fonts", get(list)).route(
        "/editor/fonts/{font_id}",
        get(download).put(rename).delete(remove),
    )
}

pub fn heavy_routes() -> Router<AppState> {
    Router::new()
        .route("/editor/fonts", post(upload))
        .layer(DefaultBodyLimit::max(MAX_FONT_UPLOAD_BODY_BYTES))
}

#[derive(Deserialize, Default)]
struct UploadQuery {
    file_name: Option<String>,
    family: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FontUploadJson {
    payload_base64: String,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    family: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FontRenameJson {
    family: String,
}

fn extract_upload_request(
    headers: &HeaderMap,
    query: UploadQuery,
    body: Bytes,
) -> ApiResult<(Vec<u8>, Option<String>, Option<String>)> {
    let raw_ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if raw_ct == "application/json" {
        let parsed: FontUploadJson =
            serde_json::from_slice(&body).map_err(|_| AppError::bad("请求格式无效"))?;
        if parsed.payload_base64.len() > MAX_FONT_UPLOAD_BYTES.div_ceil(3) * 4 {
            return Err(AppError::bad("字体文件过大"));
        }
        let decoded = STANDARD
            .decode(parsed.payload_base64)
            .map_err(|_| AppError::bad("文件数据无效"))?;
        if decoded.is_empty() {
            return Err(AppError::bad("字体文件为空"));
        }
        if decoded.len() > MAX_FONT_UPLOAD_BYTES {
            return Err(AppError::bad("字体文件过大"));
        }
        return Ok((
            decoded,
            parsed.file_name.or(query.file_name),
            parsed.family.or(query.family),
        ));
    }

    if matches!(
        raw_ct.as_str(),
        "application/octet-stream"
            | "font/ttf"
            | "font/otf"
            | "font/woff"
            | "font/woff2"
            | "application/font-woff"
            | "application/font-woff2"
            | "application/x-font-ttf"
            | "application/x-font-opentype"
            | "font/sfnt"
    ) {
        if body.is_empty() {
            return Err(AppError::bad("字体文件为空"));
        }
        if body.len() > MAX_FONT_UPLOAD_BYTES {
            return Err(AppError::bad("字体文件过大"));
        }
        return Ok((body.to_vec(), query.file_name, query.family));
    }

    Err(AppError::bad("不支持该字体格式"))
}

async fn list(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    let store = s.store.clone();
    let payload = blocking(&s, move || {
        store
            .editor_fonts_with_quota(FontQuota::from_env())
            .map_err(AppError::from)
    })
    .await?;
    crate::api::json_etag(&headers, &payload)
}

async fn upload(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<UploadQuery>,
    upload_permit: UploadPermit,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<FontUploadResult>)> {
    let store = s.store.clone();
    blocking_with_upload(&s, upload_permit, move || {
        let (payload, file_name, family) = extract_upload_request(&headers, query, body)?;
        let result = store.save_editor_font(&payload, file_name.as_deref(), family.as_deref())?;
        let status = if result.deduplicated {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        };
        Ok((status, Json(result)))
    })
    .await
}

async fn download(
    State(s): State<AppState>,
    Path(font_id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if !is_valid_font_id(&font_id) {
        return Err(AppError::bad("字体编号无效"));
    }
    let store = s.store.clone();
    blocking(&s, move || {
        let font = store
            .editor_font(&font_id)
            .map_err(|e| AppError::bad(e.to_string()))?
            .ok_or_else(AppError::missing)?;
        let content_type = FontFormat::whitelisted_mime(&font.summary.mime_type)
            .ok_or_else(|| AppError::bad("不支持该字体格式"))?;
        let etag = HeaderValue::from_str(&format!("\"{}\"", &font.summary.id[7..23]))
            .map_err(anyhow::Error::from)?;
        let cache = HeaderValue::from_static("private, max-age=31536000, immutable");
        let nosniff = HeaderValue::from_static("nosniff");
        if crate::web_assets::unchanged(&headers, &etag) {
            return Ok((
                StatusCode::NOT_MODIFIED,
                [
                    (header::ETAG, etag),
                    (header::CACHE_CONTROL, cache),
                    (header::X_CONTENT_TYPE_OPTIONS, nosniff),
                ],
            )
                .into_response());
        }
        Ok((
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
                (header::X_CONTENT_TYPE_OPTIONS, nosniff),
                (header::CACHE_CONTROL, cache),
                (header::ETAG, etag),
            ],
            font.bytes,
        )
            .into_response())
    })
    .await
}

async fn rename(
    State(s): State<AppState>,
    Path(font_id): Path<String>,
    Json(body): Json<FontRenameJson>,
) -> ApiResult<Json<FontSummary>> {
    if !is_valid_font_id(&font_id) {
        return Err(AppError::bad("字体编号无效"));
    }
    let store = s.store.clone();
    blocking(&s, move || {
        let updated = store
            .rename_editor_font(&font_id, &body.family, now())?
            .ok_or_else(AppError::missing)?;
        Ok(Json(updated))
    })
    .await
}

async fn remove(State(s): State<AppState>, Path(font_id): Path<String>) -> ApiResult<StatusCode> {
    if !is_valid_font_id(&font_id) {
        return Err(AppError::bad("字体编号无效"));
    }
    let store = s.store.clone();
    blocking(&s, move || match store.delete_editor_font(&font_id) {
        Ok(DeleteFontOutcome::Deleted) => Ok(StatusCode::NO_CONTENT),
        Ok(DeleteFontOutcome::NotFound) => Err(AppError::missing()),
        Err(e) => Err(AppError::bad(e.to_string())),
    })
    .await
}
