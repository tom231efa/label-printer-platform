//! Server-side editing drafts; no browser storage of label/database content.
use crate::{
    AppState,
    editor_api::{UploadPermit, blocking, blocking_with_upload},
    editor_store::{
        EditorKindFilter, ResourceKind, schema_version_for_editor_kind,
        summary_with_schema_version, validate_resource,
    },
    editor_store_color::{EditorKind, extract_asset_references, validate_color_document},
    editor_store_unified::{extract_unified_asset_references, validate_unified_document},
    error::{ApiResult, AppError},
    model::now,
    store::{Store, audit},
};
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, put},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_DRAFTS_PER_EDITOR: i64 = 100;
const DEFAULT_UNNAMED_DRAFT_NAME: &str = "未命名标签";

pub fn routes() -> Router<AppState> {
    Router::new().route("/drafts", get(list))
}

pub fn heavy_routes() -> Router<AppState> {
    Router::new().route("/drafts/{id}", put(save).get(detail).delete(delete))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftInput {
    name: String,
    snapshot: Value,
    revision: i64,
    #[serde(default)]
    editor_kind: Option<String>,
}

#[derive(Deserialize, Default)]
struct DraftQuery {
    #[serde(default)]
    editor_kind: Option<String>,
}

#[derive(Deserialize)]
struct Revision {
    revision: i64,
    #[serde(default)]
    editor_kind: Option<String>,
}

fn validate(name: &str, snapshot: &Value, editor_kind: EditorKind) -> Result<(Value, Vec<String>)> {
    ensure!(
        !name.trim().is_empty() && name.len() <= 200 && !name.chars().any(char::is_control),
        "草稿名称不能为空或过长"
    );
    ensure!(snapshot.is_object(), "草稿数据格式无效");
    let (summary, asset_refs) = match editor_kind {
        EditorKind::Mono => {
            let doc = validate_resource(ResourceKind::Template, &snapshot["document"])?;
            let rows = if snapshot["dataset"].is_null() {
                0
            } else {
                validate_resource(ResourceKind::Dataset, &snapshot["dataset"]["data"])?["rows"]
                    .as_u64()
                    .unwrap_or(0)
            };
            (
                json!({
                    "objects": doc["objects"],
                    "type_id": doc["type_id"],
                    "rows": rows,
                    "width_mm": snapshot["document"]["width_mm"],
                    "height_mm": snapshot["document"]["height_mm"],
                }),
                Vec::new(),
            )
        }
        EditorKind::Color => {
            let doc_val = snapshot
                .get("document")
                .ok_or_else(|| anyhow::anyhow!("草稿缺少文档数据"))?;
            let summary = validate_color_document(doc_val)?;
            let refs = extract_asset_references(doc_val);
            (summary, refs)
        }
        EditorKind::Unified => {
            let doc_val = snapshot
                .get("document")
                .ok_or_else(|| anyhow::anyhow!("草稿缺少文档数据"))?;
            let mut summary = validate_unified_document(doc_val)?;
            let rows = if snapshot["dataset"].is_null() {
                0
            } else {
                validate_resource(ResourceKind::Dataset, &snapshot["dataset"]["data"])?["rows"]
                    .as_u64()
                    .unwrap_or(0)
            };
            if let Some(obj) = summary.as_object_mut() {
                obj.insert("rows".into(), json!(rows));
            }
            let refs = extract_unified_asset_references(doc_val);
            (summary, refs)
        }
    };
    ensure!(
        serde_json::to_vec(snapshot)?.len() <= 24 * 1024 * 1024,
        "草稿超过 24 MB，请精简"
    );
    Ok((summary, asset_refs))
}

impl Store {
    pub fn drafts(&self) -> Result<Vec<Value>> {
        self.drafts_by_editor(EditorKind::Mono)
    }

    pub fn drafts_by_editor(&self, editor_kind: EditorKind) -> Result<Vec<Value>> {
        let c = self.lock()?;
        let mut stmt = c.prepare(
            "SELECT id,name,summary,revision,updated_at FROM editor_drafts
             WHERE editor_kind=?1 ORDER BY updated_at DESC,id LIMIT 100",
        )?;
        stmt.query_map([editor_kind.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?
        .map(|row| {
            let (id, name, summary, revision, updated_at) = row?;
            let mut item = json!({
                "id": id,
                "name": name,
                "summary": serde_json::from_str::<Value>(&summary)?,
                "revision": revision,
                "updated_at": updated_at
            });
            if editor_kind != EditorKind::Mono {
                item["editor_kind"] = json!(editor_kind.as_str());
            }
            Ok(item)
        })
        .collect()
    }

    pub fn drafts_by_filter(&self, filter: EditorKindFilter) -> Result<Vec<Value>> {
        match filter {
            EditorKindFilter::Single(editor_kind) => self.drafts_by_editor(editor_kind),
            EditorKindFilter::All => {
                let c = self.lock()?;
                let mut stmt = c.prepare(
                    "SELECT id,editor_kind,name,summary,revision,updated_at FROM editor_drafts
                     WHERE editor_kind IN ('mono','color','unified')
                     ORDER BY updated_at DESC,id LIMIT 100",
                )?;
                stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                })?
                .map(|row| {
                    let (id, row_kind, name, summary, revision, updated_at) = row?;
                    let (summary_val, schema_version) =
                        summary_with_schema_version(&summary, &row_kind)?;
                    Ok(json!({
                        "id": id,
                        "name": name,
                        "editor_kind": row_kind,
                        "schema_version": schema_version,
                        "summary": summary_val,
                        "revision": revision,
                        "updated_at": updated_at
                    }))
                })
                .collect()
            }
        }
    }

    pub fn draft(&self, id: &str) -> Result<Option<Value>> {
        self.draft_by_editor(id, EditorKind::Mono)
    }

    pub fn draft_by_editor(&self, id: &str, editor_kind: EditorKind) -> Result<Option<Value>> {
        let c = self.lock()?;
        let row = c
            .query_row(
                "SELECT name,snapshot,revision,updated_at FROM editor_drafts
                 WHERE id=?1 AND editor_kind=?2",
                params![id, editor_kind.as_str()],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(name, snapshot, revision, updated_at)| {
            let mut item = json!({
                "id": id,
                "name": name,
                "snapshot": serde_json::from_str::<Value>(&snapshot)?,
                "revision": revision,
                "updated_at": updated_at
            });
            if editor_kind != EditorKind::Mono {
                item["editor_kind"] = json!(editor_kind.as_str());
            }
            Ok(item)
        })
        .transpose()
    }

    pub fn draft_by_filter(&self, id: &str, filter: EditorKindFilter) -> Result<Option<Value>> {
        match filter {
            EditorKindFilter::Single(editor_kind) => self.draft_by_editor(id, editor_kind),
            EditorKindFilter::All => {
                let c = self.lock()?;
                let row = c
                    .query_row(
                        "SELECT editor_kind,name,snapshot,revision,updated_at FROM editor_drafts
                         WHERE id=?1 AND editor_kind IN ('mono','color','unified')",
                        [id],
                        |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, i64>(3)?,
                                r.get::<_, i64>(4)?,
                            ))
                        },
                    )
                    .optional()?;
                row.map(|(row_kind, name, snapshot, revision, updated_at)| {
                    let parsed: Value = serde_json::from_str(&snapshot)?;
                    let schema_version = parsed
                        .get("document")
                        .and_then(|d| d.get("schema_version"))
                        .and_then(Value::as_i64)
                        .unwrap_or_else(|| schema_version_for_editor_kind(&row_kind));
                    Ok(json!({
                        "id": id,
                        "name": name,
                        "editor_kind": row_kind,
                        "schema_version": schema_version,
                        "snapshot": parsed,
                        "revision": revision,
                        "updated_at": updated_at
                    }))
                })
                .transpose()
            }
        }
    }

    fn save_draft(
        &self,
        id: &str,
        editor_kind: EditorKind,
        input: DraftInput,
    ) -> ApiResult<(Value, bool)> {
        uuid::Uuid::parse_str(id).map_err(|_| AppError::bad("草稿编号无效"))?;
        if input.revision < 0 {
            return Err(AppError::bad("草稿版本无效"));
        }
        let next_revision = input
            .revision
            .checked_add(1)
            .ok_or_else(|| AppError::bad("草稿版本无效"))?;
        let (summary, asset_refs) = validate(&input.name, &input.snapshot, editor_kind)
            .map_err(|e| AppError::bad(e.to_string()))?;
        let encoded = serde_json::to_string(&input.snapshot).map_err(anyhow::Error::from)?;
        let c = self.lock()?;
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        let old: Option<(String, String, String, i64, i64)> = tx
            .query_row(
                "SELECT editor_kind,name,snapshot,revision,updated_at FROM editor_drafts WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(anyhow::Error::from)?;
        let created = old.is_none();
        if let Some((existing_kind, name, snapshot, revision, updated_at)) = &old {
            if existing_kind != editor_kind.as_str() {
                return Err(AppError::conflict("草稿类型不匹配"));
            }
            if *revision == next_revision && name == &input.name && snapshot == &encoded {
                let mut item = json!({
                    "id": id,
                    "name": name,
                    "snapshot": input.snapshot,
                    "revision": revision,
                    "updated_at": updated_at
                });
                if editor_kind != EditorKind::Mono {
                    item["editor_kind"] = json!(editor_kind.as_str());
                }
                return Ok((item, false));
            }
            if input.revision != *revision {
                return Err(AppError::conflict("草稿已在别处修改，请刷新或另存"));
            }
        } else {
            if input.revision != 0 {
                return Err(AppError::conflict("草稿已删除，请刷新或另存"));
            }
            let count: i64 = tx
                .query_row(
                    "SELECT count(*) FROM editor_drafts WHERE editor_kind=?1",
                    [editor_kind.as_str()],
                    |r| r.get(0),
                )
                .map_err(anyhow::Error::from)?;
            if count >= MAX_DRAFTS_PER_EDITOR {
                let need_evict = count - MAX_DRAFTS_PER_EDITOR + 1;
                let victims: Vec<String> = {
                    let mut stmt = tx
                        .prepare(
                            "SELECT id FROM editor_drafts
                             WHERE editor_kind=?1 AND trim(name)=?2
                             ORDER BY updated_at ASC, rowid ASC, id ASC
                             LIMIT ?3",
                        )
                        .map_err(anyhow::Error::from)?;
                    stmt.query_map(
                        params![editor_kind.as_str(), DEFAULT_UNNAMED_DRAFT_NAME, need_evict],
                        |r| r.get::<_, String>(0),
                    )
                    .map_err(anyhow::Error::from)?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(anyhow::Error::from)?
                };
                if (victims.len() as i64) < need_evict {
                    // Not a revision conflict: clients offer "save as" for 409, which cannot help here.
                    return Err(AppError::bad("草稿已达 100 份上限，请先清理"));
                }
                for victim_id in &victims {
                    tx.execute(
                        "DELETE FROM editor_drafts WHERE id=?1 AND editor_kind=?2",
                        params![victim_id, editor_kind.as_str()],
                    )
                    .map_err(anyhow::Error::from)?;
                    audit(
                        &tx,
                        "draft.deleted",
                        victim_id,
                        "达到上限自动清理未命名草稿",
                    )?;
                }
            }
        }
        let revision = next_revision;
        let time = now();
        if !asset_refs.is_empty() {
            Store::verify_and_touch_assets_tx(&tx, &asset_refs, time)
                .map_err(|e| AppError::bad(e.to_string()))?;
        }
        tx.execute(
            "INSERT INTO editor_drafts(id,editor_kind,name,snapshot,summary,revision,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET
               name=excluded.name,snapshot=excluded.snapshot,summary=excluded.summary,
               revision=excluded.revision,updated_at=excluded.updated_at",
            params![
                id,
                editor_kind.as_str(),
                input.name,
                encoded,
                summary.to_string(),
                revision,
                time
            ],
        )
        .map_err(anyhow::Error::from)?;
        if created {
            audit(&tx, "draft.created", id, "创建在线编辑草稿")?;
        }
        tx.commit().map_err(anyhow::Error::from)?;
        let mut item = json!({
            "id": id,
            "name": input.name,
            "snapshot": input.snapshot,
            "revision": revision,
            "updated_at": time
        });
        if editor_kind != EditorKind::Mono {
            item["editor_kind"] = json!(editor_kind.as_str());
        }
        Ok((item, created))
    }

    fn delete_draft(&self, id: &str, editor_kind: EditorKind, revision: i64) -> Result<bool> {
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        let n = tx.execute(
            "DELETE FROM editor_drafts WHERE id=?1 AND revision=?2 AND editor_kind=?3",
            params![id, revision, editor_kind.as_str()],
        )?;
        if n > 0 {
            audit(&tx, "draft.deleted", id, "删除编辑草稿")?;
        }
        tx.commit()?;
        Ok(n > 0)
    }
}

async fn list(
    State(s): State<AppState>,
    Query(query): Query<DraftQuery>,
) -> ApiResult<Json<Vec<Value>>> {
    let filter = EditorKindFilter::resolve(query.editor_kind.as_deref())
        .map_err(|e| AppError::bad(e.to_string()))?;
    Ok(Json(s.store.drafts_by_filter(filter)?))
}

async fn detail(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<DraftQuery>,
) -> ApiResult<Json<Value>> {
    let filter = EditorKindFilter::resolve(query.editor_kind.as_deref())
        .map_err(|e| AppError::bad(e.to_string()))?;
    let store = s.store.clone();
    blocking(&s, move || {
        Ok(Json(
            store
                .draft_by_filter(&id, filter)?
                .ok_or_else(AppError::missing)?,
        ))
    })
    .await
}

async fn save(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<DraftQuery>,
    upload: UploadPermit,
    Json(input): Json<DraftInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let editor_kind =
        EditorKind::resolve(query.editor_kind.as_deref(), input.editor_kind.as_deref())
            .map_err(|e| AppError::bad(e.to_string()))?;
    let store = s.store.clone();
    blocking_with_upload(&s, upload, move || {
        let (value, created) = store.save_draft(&id, editor_kind, input)?;
        Ok((
            if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            Json(value),
        ))
    })
    .await
}

async fn delete(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(rev): Query<Revision>,
) -> ApiResult<StatusCode> {
    let editor_kind = EditorKind::resolve(rev.editor_kind.as_deref(), None)
        .map_err(|e| AppError::bad(e.to_string()))?;
    let store = s.store.clone();
    blocking(&s, move || {
        if !store.delete_draft(&id, editor_kind, rev.revision)? {
            return Err(AppError::conflict("草稿已删除或版本已变化"));
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    fn mono_snapshot() -> Value {
        json!({
            "document": {
                "schema_version": 1,
                "width_mm": 50.0,
                "height_mm": 18.0,
                "dpi": 360,
                "type_id": "general",
                "objects": []
            },
            "dataset": null
        })
    }

    #[test]
    fn concurrent_store_saves_never_exceed_draft_limit_and_keep_named_drafts() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut named_ids = Vec::with_capacity(98);
        for i in 0..98 {
            let id = uuid::Uuid::new_v4().to_string();
            store
                .save_draft(
                    &id,
                    EditorKind::Mono,
                    DraftInput {
                        name: format!("保留草稿 {i}"),
                        snapshot: mono_snapshot(),
                        revision: 0,
                        editor_kind: None,
                    },
                )
                .map_err(|e| format!("{}: {}", e.0, e.1))
                .unwrap();
            named_ids.push(id);
        }
        let mut unnamed_ids = Vec::with_capacity(2);
        for _ in 0..2 {
            let id = uuid::Uuid::new_v4().to_string();
            store
                .save_draft(
                    &id,
                    EditorKind::Mono,
                    DraftInput {
                        name: DEFAULT_UNNAMED_DRAFT_NAME.into(),
                        snapshot: mono_snapshot(),
                        revision: 0,
                        editor_kind: None,
                    },
                )
                .map_err(|e| format!("{}: {}", e.0, e.1))
                .unwrap();
            unnamed_ids.push(id);
        }

        let threads = 12usize;
        let barrier = Arc::new(Barrier::new(threads));
        let results: Vec<Result<bool, StatusCode>> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(threads);
            for i in 0..threads {
                let store = store.clone();
                let barrier = Arc::clone(&barrier);
                handles.push(scope.spawn(move || {
                    let id = uuid::Uuid::new_v4().to_string();
                    barrier.wait();
                    match store.save_draft(
                        &id,
                        EditorKind::Mono,
                        DraftInput {
                            name: format!("并发草稿 {i}"),
                            snapshot: mono_snapshot(),
                            revision: 0,
                            editor_kind: None,
                        },
                    ) {
                        Ok((_, created)) => Ok(created),
                        Err(err) => Err(err.0),
                    }
                }));
            }
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        let created = results.iter().filter(|r| matches!(r, Ok(true))).count();
        let conflicts = results
            .iter()
            .filter(|r| matches!(r, Err(StatusCode::BAD_REQUEST)))
            .count();
        assert_eq!(created, 2);
        assert_eq!(conflicts, threads - 2);

        let drafts = store.drafts_by_editor(EditorKind::Mono).unwrap();
        assert_eq!(drafts.len(), MAX_DRAFTS_PER_EDITOR as usize);
        for id in &unnamed_ids {
            assert!(!drafts.iter().any(|d| d["id"] == *id));
        }
        for id in &named_ids {
            assert!(drafts.iter().any(|d| d["id"] == *id));
        }
    }
}
