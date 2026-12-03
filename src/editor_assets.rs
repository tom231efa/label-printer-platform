//! External content-addressed image asset storage, bounded decoding/sanitization, HTTP API,
//! quota enforcement, orphan GC, and schema v7 migration for the color label editor.
use crate::{
    AppState,
    editor_api::{UploadPermit, blocking, blocking_with_upload},
    error::{ApiResult, AppError},
    model::{digest_hex, now},
    store::{Store, audit},
};
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, GenericImageView, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
    imageops::FilterType,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, io::Cursor};

/// D4: single image upload limit (10 MiB).
pub const MAX_ASSET_UPLOAD_BYTES: usize = 10 * 1024 * 1024;
/// D4: images whose longer side exceeds 2400 px are proportionally downscaled.
pub const MAX_ASSET_LONG_EDGE: u32 = 2_400;
/// Bounded decode ceiling before downscaling (design §5.3.2).
pub const MAX_ASSET_DECODE_EDGE: u32 = 8_192;
pub const MAX_ASSET_DECODE_PIXELS: u64 = 16_000_000;
pub const MAX_ASSET_DECODE_BUDGET: u64 = 128 * 1024 * 1024;
/// D4: default asset library capacity limits (200 MiB and 500 assets).
pub const DEFAULT_ASSET_QUOTA_BYTES: u64 = 200 * 1024 * 1024;
pub const DEFAULT_ASSET_QUOTA_COUNT: u64 = 500;
/// Default grace window before unreferenced orphan assets are garbage collected (7 days).
pub const DEFAULT_ORPHAN_GRACE_SECONDS: i64 = 7 * 86_400;
const MAX_UPLOAD_BODY_BYTES: usize = 15 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetQuota {
    pub max_bytes: u64,
    pub max_count: u64,
}

impl Default for AssetQuota {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_ASSET_QUOTA_BYTES,
            max_count: DEFAULT_ASSET_QUOTA_COUNT,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetSummary {
    pub asset_id: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
    pub deduplicated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredAsset {
    pub id: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
    pub bytes: Vec<u8>,
    pub created_at: i64,
    pub last_used_at: i64,
}

#[derive(Debug, Clone)]
pub struct PreparedAsset {
    pub id: String,
    pub mime_type: &'static str,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

/// Validates that `id` matches the exact backend-generated content-addressed format
/// (`sha256_` + 64 lowercase ASCII hex digits), rejecting any path or control characters.
pub fn is_valid_asset_id(id: &str) -> bool {
    id.strip_prefix("sha256_").is_some_and(|hex| {
        hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn is_whitelisted_stored_mime(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("image/png"),
        "image/jpeg" => Some("image/jpeg"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

fn table_columns(c: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = c.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Applies schema v7 additions idempotently:
/// - `editor_kind TEXT NOT NULL DEFAULT 'mono'` on `editor_resources` and `editor_drafts`
/// - `editor_assets` content-addressed binary image store
/// - supporting indexes for `editor_kind` filtering and orphan asset GC
pub(crate) fn initialize(c: &Connection) -> Result<()> {
    let resource_cols = table_columns(c, "editor_resources")?;
    if !resource_cols.iter().any(|name| name == "editor_kind") {
        c.execute(
            "ALTER TABLE editor_resources ADD COLUMN editor_kind TEXT NOT NULL DEFAULT 'mono'",
            [],
        )?;
    }
    let draft_cols = table_columns(c, "editor_drafts")?;
    if !draft_cols.iter().any(|name| name == "editor_kind") {
        c.execute(
            "ALTER TABLE editor_drafts ADD COLUMN editor_kind TEXT NOT NULL DEFAULT 'mono'",
            [],
        )?;
    }
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS editor_assets (
            id TEXT PRIMARY KEY,
            mime_type TEXT NOT NULL,
            width INTEGER NOT NULL,
            height INTEGER NOT NULL,
            byte_len INTEGER NOT NULL,
            bytes BLOB NOT NULL,
            created_at INTEGER NOT NULL,
            last_used_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS editor_resources_editor_kind
            ON editor_resources(kind, editor_kind, updated_at);
        CREATE INDEX IF NOT EXISTS editor_drafts_editor_kind
            ON editor_drafts(editor_kind, updated_at);
        CREATE INDEX IF NOT EXISTS editor_assets_last_used
            ON editor_assets(last_used_at, id);",
    )?;
    Ok(())
}

/// Extracts all external `asset_id` strings referenced by a v2 color or v3 unified document
/// (background image, image objects, and table-cell images).
pub(crate) fn collect_doc_asset_refs(doc: &Value, out: &mut HashSet<String>) {
    crate::editor_store_unified::collect_doc_asset_refs_into(doc, out);
}

pub(crate) fn collect_all_referenced_assets(c: &Connection) -> Result<HashSet<String>> {
    let mut refs = HashSet::new();
    {
        let mut stmt = c.prepare(
            "SELECT data FROM editor_resources WHERE editor_kind IN ('color', 'unified')",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for row in rows {
            if let Ok(doc) = serde_json::from_str::<Value>(&row?) {
                collect_doc_asset_refs(&doc, &mut refs);
            }
        }
    }
    {
        let mut stmt = c.prepare(
            "SELECT snapshot FROM editor_drafts WHERE editor_kind IN ('color', 'unified')",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for row in rows {
            if let Ok(snapshot) = serde_json::from_str::<Value>(&row?)
                && let Some(doc) = snapshot.get("document")
            {
                collect_doc_asset_refs(doc, &mut refs);
            }
        }
    }
    Ok(refs)
}

fn has_non_opaque_alpha(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return false;
    }
    match img {
        DynamicImage::ImageRgba8(rgba) => rgba
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] < 255),
        DynamicImage::ImageLumaA8(la) => {
            la.as_raw().as_chunks::<2>().0.iter().any(|px| px[1] < 255)
        }
        other => other
            .to_rgba8()
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] < 255),
    }
}

/// Validates, decodes, EXIF-orients, downscales (> 2400 px long edge), and canonically
/// re-encodes a raster image for content-addressed storage in `editor_assets`.
pub fn prepare_asset_image(payload: &[u8]) -> Result<PreparedAsset> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_ASSET_UPLOAD_BYTES,
        "图片大小须在 10 MB 以内"
    );
    let format = image::guess_format(payload).context("不支持该图片格式")?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::Gif
                | ImageFormat::Bmp
                | ImageFormat::Tiff
                | ImageFormat::WebP
        ),
        "不支持该图片格式"
    );

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_ASSET_DECODE_EDGE);
    limits.max_image_height = Some(MAX_ASSET_DECODE_EDGE);
    limits.max_alloc = Some(MAX_ASSET_DECODE_BUDGET);

    let mut decoder: Box<dyn ImageDecoder + '_> = match format {
        ImageFormat::Png => {
            let decoder = crate::imaging::open_png_decoder(payload, limits.clone())?;
            ensure!(
                !decoder
                    .is_apng()
                    .map_err(|err| crate::imaging::map_image_error(err, "图片解码失败"))?,
                "不支持动态图片"
            );
            Box::new(decoder)
        }
        ImageFormat::WebP => {
            let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(payload))
                .context("图片解码失败")?;
            ensure!(!decoder.has_animation(), "不支持动态图片");
            Box::new(decoder)
        }
        _ => {
            let mut reader = ImageReader::with_format(Cursor::new(payload), format);
            reader.limits(limits.clone());
            Box::new(reader.into_decoder().context("图片解码失败")?)
        }
    };

    let (raw_w, raw_h) = decoder.dimensions();
    ensure!(
        raw_w > 0 && raw_h > 0 && raw_w <= MAX_ASSET_DECODE_EDGE && raw_h <= MAX_ASSET_DECODE_EDGE,
        "图片尺寸超出限制"
    );
    ensure!(
        u64::from(raw_w) * u64::from(raw_h) <= MAX_ASSET_DECODE_PIXELS,
        "图片尺寸过大"
    );
    let decoded_bytes = decoder.total_bytes();
    ensure!(decoded_bytes <= MAX_ASSET_DECODE_BUDGET, "图片解码内存超限");
    limits.reserve(decoded_bytes).context("图片解码内存超限")?;
    decoder.set_limits(limits).context("图片解码内存超限")?;
    let orientation = decoder.orientation().context("图片方向信息无效")?;
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|err| crate::imaging::map_image_error(err, "图片解码失败"))?;
    img.apply_orientation(orientation);

    let (w, h) = img.dimensions();
    ensure!(w > 0 && h > 0, "图片尺寸超出限制");
    if w > MAX_ASSET_LONG_EDGE || h > MAX_ASSET_LONG_EDGE {
        let (nw, nh) = if w >= h {
            let nh = ((u64::from(h) * u64::from(MAX_ASSET_LONG_EDGE) + u64::from(w) / 2)
                / u64::from(w))
            .max(1) as u32;
            (MAX_ASSET_LONG_EDGE, nh)
        } else {
            let nw = ((u64::from(w) * u64::from(MAX_ASSET_LONG_EDGE) + u64::from(h) / 2)
                / u64::from(h))
            .max(1) as u32;
            (nw, MAX_ASSET_LONG_EDGE)
        };
        img = img.resize_exact(nw, nh, FilterType::Triangle);
    }

    let (width, height) = img.dimensions();
    let has_alpha = has_non_opaque_alpha(&img);
    let (mime_type, bytes) = if format == ImageFormat::Jpeg && !has_alpha {
        let rgb = img.into_rgb8();
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
            .write_image(rgb.as_raw(), width, height, image::ExtendedColorType::Rgb8)
            .context("图片编码失败")?;
        ("image/jpeg", out)
    } else if has_alpha {
        let rgba = img.into_rgba8();
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(
                rgba.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgba8,
            )
            .context("图片编码失败")?;
        ("image/png", out)
    } else {
        let rgb = img.into_rgb8();
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(rgb.as_raw(), width, height, image::ExtendedColorType::Rgb8)
            .context("图片编码失败")?;
        if out.len() > MAX_ASSET_UPLOAD_BYTES {
            out.clear();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
                .write_image(rgb.as_raw(), width, height, image::ExtendedColorType::Rgb8)
                .context("图片编码失败")?;
            ("image/jpeg", out)
        } else {
            ("image/png", out)
        }
    };

    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_ASSET_UPLOAD_BYTES,
        "图片超过大小限制"
    );
    let id = format!("sha256_{}", digest_hex(&bytes));
    Ok(PreparedAsset {
        id,
        mime_type,
        width,
        height,
        bytes,
    })
}

#[derive(Debug)]
pub enum AssetStoreError {
    BadRequest(String),
    QuotaExceeded(String),
    Internal(anyhow::Error),
}

impl std::fmt::Display for AssetStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadRequest(msg) | Self::QuotaExceeded(msg) => f.write_str(msg),
            Self::Internal(err) => std::fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for AssetStoreError {}

impl From<anyhow::Error> for AssetStoreError {
    fn from(err: anyhow::Error) -> Self {
        Self::Internal(err)
    }
}

impl From<AssetStoreError> for AppError {
    fn from(err: AssetStoreError) -> Self {
        match err {
            AssetStoreError::BadRequest(msg) => AppError::bad(msg),
            AssetStoreError::QuotaExceeded(msg) => AppError::conflict(msg),
            AssetStoreError::Internal(err) => AppError::from(err),
        }
    }
}

pub enum DeleteAssetOutcome {
    Deleted,
    NotFound,
    InUse,
}

impl Store {
    pub fn save_editor_asset(&self, payload: &[u8]) -> Result<AssetSummary, AssetStoreError> {
        self.save_editor_asset_with_quota(payload, AssetQuota::default(), now())
    }

    pub fn save_editor_asset_with_quota(
        &self,
        payload: &[u8],
        quota: AssetQuota,
        at: i64,
    ) -> Result<AssetSummary, AssetStoreError> {
        let prepared =
            prepare_asset_image(payload).map_err(|e| AssetStoreError::BadRequest(e.to_string()))?;
        let c = self.lock()?;
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        let existing: Option<(String, u32, u32, usize)> = tx
            .query_row(
                "SELECT mime_type, width, height, byte_len FROM editor_assets WHERE id = ?1",
                [&prepared.id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u32>(1)?,
                        r.get::<_, u32>(2)?,
                        r.get::<_, i64>(3)? as usize,
                    ))
                },
            )
            .optional()
            .map_err(anyhow::Error::from)?;
        if let Some((mime_type, width, height, byte_len)) = existing {
            tx.execute(
                "UPDATE editor_assets SET last_used_at = ?1 WHERE id = ?2",
                params![at, prepared.id],
            )
            .map_err(anyhow::Error::from)?;
            tx.commit().map_err(anyhow::Error::from)?;
            return Ok(AssetSummary {
                asset_id: prepared.id,
                mime_type,
                width,
                height,
                byte_len,
                deduplicated: true,
            });
        }

        let (count, used_bytes): (i64, i64) = tx
            .query_row(
                "SELECT count(*), COALESCE(SUM(byte_len), 0) FROM editor_assets",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(anyhow::Error::from)?;
        if (count.max(0) as u64) >= quota.max_count {
            return Err(AssetStoreError::QuotaExceeded(
                "图片资产已达上限，请先清理".into(),
            ));
        }
        let next_bytes = (used_bytes.max(0) as u64).saturating_add(prepared.bytes.len() as u64);
        if next_bytes > quota.max_bytes {
            return Err(AssetStoreError::QuotaExceeded(
                "图片空间已满，请先清理".into(),
            ));
        }

        let byte_len = prepared.bytes.len();
        tx.execute(
            "INSERT INTO editor_assets(id, mime_type, width, height, byte_len, bytes, created_at, last_used_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                prepared.id,
                prepared.mime_type,
                prepared.width,
                prepared.height,
                byte_len as i64,
                prepared.bytes,
                at,
                at,
            ],
        )
        .map_err(anyhow::Error::from)?;
        audit(&tx, "asset.saved", &prepared.id, "保存图片资产")?;
        tx.commit().map_err(anyhow::Error::from)?;
        Ok(AssetSummary {
            asset_id: prepared.id,
            mime_type: prepared.mime_type.to_owned(),
            width: prepared.width,
            height: prepared.height,
            byte_len,
            deduplicated: false,
        })
    }

    pub fn editor_asset(&self, id: &str) -> Result<Option<StoredAsset>> {
        if !is_valid_asset_id(id) {
            bail!("资产编号无效");
        }
        let c = self.lock()?;
        let row = c
            .query_row(
                "SELECT mime_type, width, height, byte_len, bytes, created_at, last_used_at
                 FROM editor_assets WHERE id = ?1",
                [id],
                |r| {
                    Ok(StoredAsset {
                        id: id.to_owned(),
                        mime_type: r.get(0)?,
                        width: r.get(1)?,
                        height: r.get(2)?,
                        byte_len: r.get::<_, i64>(3)? as usize,
                        bytes: r.get(4)?,
                        created_at: r.get(5)?,
                        last_used_at: r.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn delete_editor_asset(&self, id: &str) -> Result<DeleteAssetOutcome> {
        if !is_valid_asset_id(id) {
            bail!("资产编号无效");
        }
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM editor_assets WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if !exists {
            return Ok(DeleteAssetOutcome::NotFound);
        }
        let referenced = collect_all_referenced_assets(&tx)?;
        if referenced.contains(id) {
            return Ok(DeleteAssetOutcome::InUse);
        }
        tx.execute("DELETE FROM editor_assets WHERE id = ?1", [id])?;
        audit(&tx, "asset.deleted", id, "删除图片资产")?;
        tx.commit()?;
        Ok(DeleteAssetOutcome::Deleted)
    }

    /// Deletes up to `limit` unreferenced assets whose `last_used_at <= cutoff_ts`.
    pub fn prune_orphan_editor_assets_batch(&self, cutoff_ts: i64, limit: usize) -> Result<usize> {
        if limit == 0 {
            return Ok(0);
        }
        let c = self.lock()?;
        let referenced = collect_all_referenced_assets(&c)?;
        let candidates: Vec<String> = {
            let mut stmt = c.prepare(
                "SELECT id FROM editor_assets
                 WHERE last_used_at <= ?1
                 ORDER BY last_used_at ASC, id ASC",
            )?;
            stmt.query_map([cutoff_ts], |r| r.get::<_, String>(0))?
                .filter_map(|row| match row {
                    Ok(id) if !referenced.contains(&id) => Some(Ok(id)),
                    Ok(_) => None,
                    Err(err) => Some(Err(err)),
                })
                .take(limit)
                .collect::<Result<Vec<_>, _>>()?
        };
        if candidates.is_empty() {
            return Ok(0);
        }
        let tx = c.unchecked_transaction()?;
        let mut deleted = 0usize;
        for id in &candidates {
            deleted += tx.execute("DELETE FROM editor_assets WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Verifies that every asset referenced by a color or unified document exists in `editor_assets`
    /// and updates its `last_used_at` timestamp inside an active transaction.
    pub(crate) fn verify_and_touch_assets_tx(
        tx: &Connection,
        asset_ids: &[String],
        at: i64,
    ) -> Result<()> {
        for id in asset_ids {
            ensure!(is_valid_asset_id(id), "引用的图片编号无效");
            let updated = tx.execute(
                "UPDATE editor_assets SET last_used_at = ?1 WHERE id = ?2",
                params![at, id],
            )?;
            ensure!(updated == 1, "引用的图片资产不存在");
        }
        Ok(())
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/editor/assets/{asset_id}", get(download).delete(remove))
}

pub fn heavy_routes() -> Router<AppState> {
    Router::new()
        .route("/editor/assets", post(upload))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BODY_BYTES))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetUploadJson {
    payload_base64: String,
}

fn extract_upload_payload(headers: &HeaderMap, body: Bytes) -> ApiResult<Vec<u8>> {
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
        let parsed: AssetUploadJson =
            serde_json::from_slice(&body).map_err(|_| AppError::bad("请求格式无效"))?;
        if parsed.payload_base64.len() > MAX_ASSET_UPLOAD_BYTES.div_ceil(3) * 4 {
            return Err(AppError::bad("图片大小须在 10 MB 以内"));
        }
        let decoded = STANDARD
            .decode(parsed.payload_base64)
            .map_err(|_| AppError::bad("文件数据无效"))?;
        if decoded.is_empty() || decoded.len() > MAX_ASSET_UPLOAD_BYTES {
            return Err(AppError::bad("图片大小须在 10 MB 以内"));
        }
        return Ok(decoded);
    }

    if matches!(
        raw_ct.as_str(),
        "application/octet-stream"
            | "image/png"
            | "image/jpeg"
            | "image/webp"
            | "image/gif"
            | "image/bmp"
            | "image/tiff"
    ) {
        if body.is_empty() || body.len() > MAX_ASSET_UPLOAD_BYTES {
            return Err(AppError::bad("图片大小须在 10 MB 以内"));
        }
        return Ok(body.to_vec());
    }

    Err(AppError::bad("不支持该图片格式"))
}

async fn upload(
    State(s): State<AppState>,
    headers: HeaderMap,
    upload_permit: UploadPermit,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<AssetSummary>)> {
    let store = s.store.clone();
    blocking_with_upload(&s, upload_permit, move || {
        let payload = extract_upload_payload(&headers, body)?;
        let summary = store.save_editor_asset(&payload)?;
        let status = if summary.deduplicated {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        };
        Ok((status, Json(summary)))
    })
    .await
}

async fn download(
    State(s): State<AppState>,
    Path(asset_id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if !is_valid_asset_id(&asset_id) {
        return Err(AppError::bad("资产编号无效"));
    }
    let store = s.store.clone();
    blocking(&s, move || {
        let asset = store
            .editor_asset(&asset_id)
            .map_err(|e| AppError::bad(e.to_string()))?
            .ok_or_else(AppError::missing)?;
        let content_type = is_whitelisted_stored_mime(&asset.mime_type)
            .ok_or_else(|| AppError::bad("不支持该图片格式"))?;
        let etag = HeaderValue::from_str(&format!("\"{}\"", &asset.id[7..23]))
            .map_err(anyhow::Error::from)?;
        let cache = HeaderValue::from_static("private, max-age=86400");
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
            asset.bytes,
        )
            .into_response())
    })
    .await
}

async fn remove(State(s): State<AppState>, Path(asset_id): Path<String>) -> ApiResult<StatusCode> {
    if !is_valid_asset_id(&asset_id) {
        return Err(AppError::bad("资产编号无效"));
    }
    let store = s.store.clone();
    blocking(&s, move || match store.delete_editor_asset(&asset_id) {
        Ok(DeleteAssetOutcome::Deleted) => Ok(StatusCode::NO_CONTENT),
        Ok(DeleteAssetOutcome::NotFound) => Err(AppError::missing()),
        Ok(DeleteAssetOutcome::InUse) => Err(AppError::conflict("图片正被文档引用，无法删除")),
        Err(e) => Err(AppError::bad(e.to_string())),
    })
    .await
}
