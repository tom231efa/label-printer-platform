#[path = "editor_store_shape.rs"]
pub mod shape;

pub use crate::editor_store_color::EditorKind;
use crate::{
    editor_store_color::{extract_asset_references, validate_color_document},
    editor_store_unified::{extract_unified_asset_references, validate_unified_document},
    model::{Job, now},
    store::{Store, audit, load_job, load_printer},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorKindFilter {
    Single(EditorKind),
    All,
}

impl EditorKindFilter {
    pub fn resolve(query: Option<&str>) -> Result<Self> {
        match query {
            None => Ok(Self::Single(EditorKind::Mono)),
            Some("all") => Ok(Self::All),
            Some(v) => Ok(Self::Single(EditorKind::parse(v)?)),
        }
    }
}

pub(crate) fn schema_version_for_editor_kind(editor_kind: &str) -> i64 {
    match editor_kind {
        "color" => 2,
        "unified" => 3,
        _ => 1,
    }
}

pub(crate) fn summary_with_schema_version(raw: &str, editor_kind: &str) -> Result<(Value, i64)> {
    let mut summary: Value = serde_json::from_str(raw)?;
    let version = summary
        .get("schema_version")
        .and_then(Value::as_i64)
        .unwrap_or_else(|| schema_version_for_editor_kind(editor_kind));
    if let Some(obj) = summary.as_object_mut() {
        obj.entry("schema_version")
            .or_insert_with(|| json!(version));
    }
    Ok((summary, version))
}

#[derive(Clone, Copy)]
pub enum ResourceKind {
    Template,
    Dataset,
}
impl ResourceKind {
    fn key(self) -> &'static str {
        match self {
            Self::Template => "template",
            Self::Dataset => "dataset",
        }
    }
    fn field(self) -> &'static str {
        match self {
            Self::Template => "document",
            Self::Dataset => "data",
        }
    }
}

pub struct PreparedJob {
    pub job: Job,
    pub payload: Vec<u8>,
    pub key: String,
    pub fingerprint: String,
}

impl Store {
    pub fn resources(&self, kind: ResourceKind) -> Result<Vec<Value>> {
        self.resources_by_editor(kind, EditorKind::Mono)
    }

    pub fn resources_by_editor(
        &self,
        kind: ResourceKind,
        editor_kind: EditorKind,
    ) -> Result<Vec<Value>> {
        let kind_filter = matches!(kind, ResourceKind::Template).then_some(editor_kind.as_str());
        let c = self.lock()?;
        let mut stmt = c.prepare(
            "SELECT id,name,summary,revision,updated_at FROM editor_resources
             WHERE kind=?1 AND (?2 IS NULL OR editor_kind=?2) ORDER BY updated_at DESC,id LIMIT 500",
        )?;
        stmt.query_map(params![kind.key(), kind_filter], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?
        .map(|r| {
            let (id, name, summary, revision, updated_at) = r?;
            let mut item = json!({
                "id": id,
                "name": name,
                "summary": serde_json::from_str::<Value>(&summary)?,
                "revision": revision,
                "updated_at": updated_at
            });
            if matches!(kind, ResourceKind::Template) && editor_kind != EditorKind::Mono {
                item["editor_kind"] = json!(editor_kind.as_str());
            }
            Ok(item)
        })
        .collect()
    }

    pub fn resources_by_filter(
        &self,
        kind: ResourceKind,
        filter: EditorKindFilter,
    ) -> Result<Vec<Value>> {
        if matches!(kind, ResourceKind::Dataset) {
            return self.resources_by_editor(kind, EditorKind::Mono);
        }
        match filter {
            EditorKindFilter::Single(editor_kind) => self.resources_by_editor(kind, editor_kind),
            EditorKindFilter::All => {
                let c = self.lock()?;
                let mut stmt = c.prepare(
                    "SELECT id,editor_kind,name,summary,revision,updated_at FROM editor_resources
                     WHERE kind=?1 AND editor_kind IN ('mono','color','unified')
                     ORDER BY updated_at DESC,id LIMIT 500",
                )?;
                stmt.query_map([kind.key()], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                })?
                .map(|r| {
                    let (id, row_kind, name, summary, revision, updated_at) = r?;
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

    pub fn resource(&self, kind: ResourceKind, id: &str) -> Result<Option<Value>> {
        self.resource_by_editor(kind, id, EditorKind::Mono)
    }

    pub fn resource_by_editor(
        &self,
        kind: ResourceKind,
        id: &str,
        editor_kind: EditorKind,
    ) -> Result<Option<Value>> {
        let kind_filter = matches!(kind, ResourceKind::Template).then_some(editor_kind.as_str());
        let c = self.lock()?;
        let row = c
            .query_row(
                "SELECT name,data,revision,updated_at FROM editor_resources
                 WHERE kind=?1 AND id=?2 AND (?3 IS NULL OR editor_kind=?3)",
                params![kind.key(), id, kind_filter],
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
        row.map(|(name, data, revision, time)| {
            let mut v = json!({"id":id,"name":name,"revision":revision,"updated_at":time});
            if matches!(kind, ResourceKind::Template) && editor_kind != EditorKind::Mono {
                v["editor_kind"] = json!(editor_kind.as_str());
            }
            v[kind.field()] = serde_json::from_str(&data)?;
            Ok(v)
        })
        .transpose()
    }

    pub fn resource_by_filter(
        &self,
        kind: ResourceKind,
        id: &str,
        filter: EditorKindFilter,
    ) -> Result<Option<Value>> {
        if matches!(kind, ResourceKind::Dataset) {
            return self.resource_by_editor(kind, id, EditorKind::Mono);
        }
        match filter {
            EditorKindFilter::Single(editor_kind) => self.resource_by_editor(kind, id, editor_kind),
            EditorKindFilter::All => {
                let c = self.lock()?;
                let row = c
                    .query_row(
                        "SELECT editor_kind,name,data,revision,updated_at FROM editor_resources
                         WHERE kind=?1 AND id=?2 AND editor_kind IN ('mono','color','unified')",
                        params![kind.key(), id],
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
                row.map(|(row_kind, name, data, revision, time)| {
                    let payload: Value = serde_json::from_str(&data)?;
                    let schema_version = payload
                        .get("schema_version")
                        .and_then(Value::as_i64)
                        .unwrap_or_else(|| schema_version_for_editor_kind(&row_kind));
                    let mut v = json!({
                        "id": id,
                        "name": name,
                        "editor_kind": row_kind,
                        "schema_version": schema_version,
                        "revision": revision,
                        "updated_at": time
                    });
                    v[kind.field()] = payload;
                    Ok(v)
                })
                .transpose()
            }
        }
    }

    /// Looks up the stored `editor_kind` of a resource without loading its JSON payload.
    pub fn resource_editor_kind(&self, kind: ResourceKind, id: &str) -> Result<Option<EditorKind>> {
        let c = self.lock()?;
        let raw: Option<String> = c
            .query_row(
                "SELECT editor_kind FROM editor_resources WHERE kind=?1 AND id=?2",
                params![kind.key(), id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.as_deref().and_then(|v| EditorKind::parse(v).ok()))
    }

    /// Looks up the stored `editor_kind` of a draft without loading its JSON snapshot.
    pub fn draft_editor_kind(&self, id: &str) -> Result<Option<EditorKind>> {
        let c = self.lock()?;
        let raw: Option<String> = c
            .query_row(
                "SELECT editor_kind FROM editor_drafts WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.as_deref().and_then(|v| EditorKind::parse(v).ok()))
    }

    pub fn save_resource(
        &self,
        kind: ResourceKind,
        id: Option<&str>,
        name: &str,
        data: Value,
        revision: Option<i64>,
    ) -> Result<Value> {
        self.save_resource_for_editor(kind, EditorKind::Mono, id, name, data, revision)
    }

    pub fn save_resource_for_editor(
        &self,
        kind: ResourceKind,
        editor_kind: EditorKind,
        id: Option<&str>,
        name: &str,
        data: Value,
        revision: Option<i64>,
    ) -> Result<Value> {
        // Datasets are shared across editors and stored as 'mono' so asset GC skips dataset blobs.
        let stored_kind = if matches!(kind, ResourceKind::Dataset) {
            EditorKind::Mono
        } else {
            editor_kind
        };
        let kind_filter = matches!(kind, ResourceKind::Template).then_some(stored_kind.as_str());
        ensure!(
            !name.trim().is_empty() && name.len() <= 200 && !name.chars().any(char::is_control),
            "名称不能为空或过长"
        );
        let (summary, asset_refs) = match (kind, stored_kind) {
            (ResourceKind::Dataset, _) | (ResourceKind::Template, EditorKind::Mono) => {
                (validate_resource(kind, &data)?, Vec::new())
            }
            (ResourceKind::Template, EditorKind::Color) => (
                validate_color_document(&data)?,
                extract_asset_references(&data),
            ),
            (ResourceKind::Template, EditorKind::Unified) => (
                validate_unified_document(&data)?,
                extract_unified_asset_references(&data),
            ),
        };
        let encoded = serde_json::to_string(&data)?;
        ensure!(encoded.len() <= 24 * 1024 * 1024, "内容超过 24 MB");
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        let new_id = id
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let next = if let Some(id) = id {
            let (current, existing_kind): (i64, String) =
                if stored_kind == EditorKind::Unified && matches!(kind, ResourceKind::Template) {
                    tx.query_row(
                        "SELECT revision,editor_kind FROM editor_resources
                         WHERE kind=?1 AND id=?2 AND editor_kind IN ('mono','color','unified')",
                        params![kind.key(), id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .context("内容不存在或已删除")?
                } else {
                    let rev: i64 = tx
                        .query_row(
                            "SELECT revision FROM editor_resources
                         WHERE kind=?1 AND id=?2 AND (?3 IS NULL OR editor_kind=?3)",
                            params![kind.key(), id, kind_filter],
                            |r| r.get(0),
                        )
                        .optional()?
                        .context("内容不存在或已删除")?;
                    (rev, stored_kind.as_str().to_owned())
                };
            ensure!(revision == Some(current), "内容已在别处修改，请刷新后保存");
            if existing_kind != stored_kind.as_str() {
                let count: i64 = tx.query_row(
                    "SELECT count(*) FROM editor_resources WHERE kind=?1 AND editor_kind=?2",
                    params![kind.key(), stored_kind.as_str()],
                    |r| r.get(0),
                )?;
                ensure!(count < 500, "已达 500 项上限，请先清理旧项");
            }
            current + 1
        } else {
            let count: i64 = tx.query_row(
                "SELECT count(*) FROM editor_resources
                 WHERE kind=?1 AND (?2 IS NULL OR editor_kind=?2)",
                params![kind.key(), kind_filter],
                |r| r.get(0),
            )?;
            ensure!(count < 500, "已达 500 项上限，请先清理旧项");
            1
        };
        let time = now();
        if !asset_refs.is_empty() {
            Store::verify_and_touch_assets_tx(&tx, &asset_refs, time)?;
        }
        tx.execute(
            "INSERT INTO editor_resources(id,kind,editor_kind,name,data,summary,revision,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(id) DO UPDATE SET
               editor_kind=excluded.editor_kind,name=excluded.name,data=excluded.data,
               summary=excluded.summary,revision=excluded.revision,updated_at=excluded.updated_at",
            params![
                new_id,
                kind.key(),
                stored_kind.as_str(),
                name,
                encoded,
                summary.to_string(),
                next,
                time
            ],
        )?;
        audit(
            &tx,
            &format!("{}.saved", kind.key()),
            &new_id,
            &format!("保存版本 {next}"),
        )?;
        tx.commit()?;
        let mut result = json!({"id":new_id,"name":name,"revision":next,"updated_at":time});
        if matches!(kind, ResourceKind::Template) && stored_kind != EditorKind::Mono {
            result["editor_kind"] = json!(stored_kind.as_str());
        }
        result[kind.field()] = data;
        Ok(result)
    }

    pub fn delete_resource(&self, kind: ResourceKind, id: &str, revision: i64) -> Result<bool> {
        self.delete_resource_for_editor(kind, EditorKind::Mono, id, revision)
    }

    pub fn delete_resource_for_editor(
        &self,
        kind: ResourceKind,
        editor_kind: EditorKind,
        id: &str,
        revision: i64,
    ) -> Result<bool> {
        let kind_filter = matches!(kind, ResourceKind::Template).then_some(editor_kind.as_str());
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        let n = tx.execute(
            "DELETE FROM editor_resources
             WHERE kind=?1 AND id=?2 AND revision=?3 AND (?4 IS NULL OR editor_kind=?4)",
            params![kind.key(), id, revision, kind_filter],
        )?;
        if n > 0 {
            audit(&tx, &format!("{}.deleted", kind.key()), id, "删除保存项")?;
        }
        tx.commit()?;
        Ok(n > 0)
    }

    pub fn enqueue_batch(
        &self,
        batch_id: &str,
        fingerprint: &str,
        prepared: Vec<PreparedJob>,
    ) -> Result<(Vec<Job>, bool)> {
        ensure!(
            !prepared.is_empty() && prepared.len() <= 100,
            "每批须包含 1–100 个任务"
        );
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT fingerprint,job_ids FROM print_batches WHERE id=?1",
                [batch_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((old, ids)) = existing {
            ensure!(old == fingerprint, "重复批次与原内容不同");
            let ids: Vec<String> = serde_json::from_str(&ids)?;
            let jobs = ids
                .iter()
                .map(|id| load_job(&tx, id)?.context("批次历史任务缺失"))
                .collect::<Result<Vec<_>>>()?;
            return Ok((jobs, false));
        }
        let mut keys = HashSet::new();
        for item in &prepared {
            ensure!(keys.insert(&item.key), "批次内存在重复任务请求");
            let p = load_printer(&tx, &item.job.printer_id)?.context("设备已删除")?;
            ensure!(
                p.config.enabled && p.config.target_fingerprint() == item.job.target_fingerprint,
                "设备已停用或配置变化，整批未提交"
            );
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM jobs WHERE idem=?1)",
                [&item.key],
                |r| r.get(0),
            )?;
            ensure!(!exists, "重复任务请求冲突，请重试");
        }
        let mut jobs = Vec::new();
        for item in prepared {
            let j = crate::store::insert_queued_job(
                &tx,
                item.job,
                &item.payload,
                &item.key,
                &item.fingerprint,
            )?;
            audit(&tx, "job.queued", &j.id, "批量任务入队")?;
            jobs.push(j);
        }
        let ids: Vec<&str> = jobs.iter().map(|j| j.id.as_str()).collect();
        tx.execute(
            "INSERT INTO print_batches(id,fingerprint,job_ids) VALUES(?1,?2,?3)",
            params![batch_id, fingerprint, serde_json::to_string(&ids)?],
        )?;
        audit(
            &tx,
            "batch.queued",
            batch_id,
            &format!("批量入队 {} 个任务", jobs.len()),
        )?;
        tx.commit()?;
        Ok((jobs, true))
    }
}

pub fn validate_resource(kind: ResourceKind, data: &Value) -> Result<Value> {
    ensure!(data.is_object(), "数据格式无效");
    match kind {
        ResourceKind::Template => {
            ensure!(data["schema_version"] == 1, "不支持的编辑文档版本");
            let w = data["width_mm"].as_f64().context("缺少标签宽度")?;
            let h = data["height_mm"].as_f64().context("缺少标签高度")?;
            let dpi = data["dpi"].as_u64().context("缺少打印分辨率")?;
            ensure!(
                (1.0..=1000.0).contains(&w)
                    && (1.0..=1000.0).contains(&h)
                    && [203, 300, 360, 600].contains(&dpi),
                "标签尺寸或分辨率超出范围"
            );
            let pxw = (w * dpi as f64 / 25.4).ceil();
            let pxh = (h * dpi as f64 / 25.4).ceil();
            ensure!(
                pxw <= 20_000. && pxh <= 20_000. && pxw * pxh <= 16_000_000.,
                "画布超出尺寸上限"
            );
            if let Some(orientation) = data.get("orientation")
                && !orientation.is_null()
            {
                ensure!(
                    matches!(orientation.as_str(), Some("landscape" | "portrait")),
                    "标签方向无效"
                );
            }
            if let Some(length_mode) = data.get("length_mode")
                && !length_mode.is_null()
            {
                ensure!(
                    matches!(length_mode.as_str(), Some("fixed" | "auto")),
                    "标签长度模式无效"
                );
            }
            if let Some(uniform) = data.get("margin_uniform")
                && !uniform.is_null()
            {
                ensure!(uniform.is_boolean(), "统一边距设置无效");
            }
            if let Some(margins) = data.get("margins_mm")
                && !margins.is_null()
            {
                ensure!(margins.is_object(), "标签边距设置无效");
                let mut sides = [0.0_f64; 4];
                for (index, key) in ["top", "right", "bottom", "left"].iter().enumerate() {
                    let v = margins[*key].as_f64().context("标签边距数值无效")?;
                    ensure!(
                        v.is_finite() && (0.0..=500.0).contains(&v),
                        "标签边距须在 0–500 mm 之间"
                    );
                    sides[index] = v;
                }
                ensure!(
                    sides[3] + sides[1] < w && sides[0] + sides[2] < h,
                    "边距之和须小于标签宽高"
                );
            }
            let objects = data["objects"].as_array().context("缺少编辑对象列表")?;
            ensure!(objects.len() <= 200, "单个模板最多 200 个对象");
            let mut ids = HashSet::new();
            for o in objects {
                let id = o["id"].as_str().context("对象缺少编号")?;
                ensure!(ids.insert(id) && id.len() <= 128, "对象编号重复或过长");
                crate::editor_store_objects::validate_object(o)?;
            }
            if let Some(table_groups) = data.get("table_groups")
                && !table_groups.is_null()
            {
                crate::editor_store_objects::validate_table_groups(table_groups)?;
            }
            if let Some(guides_locked) = data.get("guides_locked")
                && !guides_locked.is_null()
            {
                ensure!(guides_locked.is_boolean(), "辅助线锁定设置无效");
            }
            if let Some(guides) = data.get("guides")
                && !guides.is_null()
            {
                let list = guides.as_array().context("辅助线格式无效")?;
                ensure!(list.len() <= 100, "单个标签最多 100 条辅助线");
                let mut guide_ids = HashSet::new();
                for guide in list {
                    ensure!(guide.is_object(), "辅助线格式无效");
                    let id = guide["id"].as_str().context("辅助线缺少编号")?;
                    ensure!(
                        !id.is_empty() && id.len() <= 128 && guide_ids.insert(id),
                        "辅助线编号无效或重复"
                    );
                    ensure!(
                        matches!(guide["axis"].as_str(), Some("x" | "y")),
                        "辅助线方向无效"
                    );
                    let pos = guide["pos_mm"].as_f64().context("辅助线位置无效")?;
                    ensure!(
                        pos.is_finite() && (0.0..=1000.0).contains(&pos),
                        "辅助线位置须为 0–1000 mm"
                    );
                }
            }
            let mut summary = json!({"type_id":data["type_id"],"width_mm":w,"height_mm":h,"objects":objects.len()});
            shape::validate_v1_shape_fields(data, &mut summary)?;
            Ok(summary)
        }
        ResourceKind::Dataset => {
            let cols = data["columns"].as_array().context("缺少数据列")?;
            let rows = data["rows"].as_array().context("缺少数据行")?;
            ensure!(
                !cols.is_empty() && cols.len() <= 200 && rows.len() <= 10_000,
                "数据集最多 200 列、10000 行"
            );
            let mut names = HashSet::new();
            let mut bytes = 0;
            for col in cols {
                let s = col.as_str().context("列名格式无效")?;
                ensure!(
                    !s.is_empty() && s.len() <= 500 && names.insert(s),
                    "列名为空、重复或过长"
                );
            }
            for row in rows {
                let cells = row.as_array().context("数据行格式无效")?;
                ensure!(cells.len() == cols.len(), "数据行宽度与列数不符");
                for v in cells {
                    let s = v.as_str().context("单元格内容格式无效")?;
                    ensure!(s.chars().count() <= 32767, "单元格过长");
                    bytes += s.len();
                }
                ensure!(bytes <= 16 * 1024 * 1024, "数据超过 16 MB");
            }
            if let Some(marked) = data.get("marked")
                && !marked.is_null()
            {
                let flags = marked.as_array().context("标记记录格式无效")?;
                ensure!(flags.len() == rows.len(), "标记记录长度与数据行数不符");
                ensure!(flags.iter().all(Value::is_boolean), "标记记录格式无效");
            }
            if let Some(joint_fields) = data.get("joint_fields")
                && !joint_fields.is_null()
            {
                let items = joint_fields.as_array().context("联合字段格式无效")?;
                ensure!(items.len() <= 100, "最多定义 100 个联合字段");
                let mut joint_names = HashSet::new();
                for item in items {
                    ensure!(item.is_object(), "联合字段格式无效");
                    let name = item["name"].as_str().context("联合字段缺少名称")?;
                    ensure!(
                        !name.trim().is_empty()
                            && name.len() <= 500
                            && !name.chars().any(char::is_control)
                            && !name.contains("{{")
                            && !name.contains("}}"),
                        "联合字段名称无效"
                    );
                    ensure!(
                        !names.contains(name) && joint_names.insert(name),
                        "联合字段名称与已有列重复"
                    );
                    let parts = item["parts"].as_array().context("联合字段缺少拼接片段")?;
                    ensure!(
                        !parts.is_empty() && parts.len() <= 50,
                        "联合字段须包含 1–50 个片段"
                    );
                    for part in parts {
                        ensure!(part.is_object(), "联合字段格式无效");
                        match part["kind"].as_str() {
                            Some("column") => {
                                let col = part["column"].as_str().context("联合字段缺少列名")?;
                                ensure!(names.contains(col), "联合字段引用了不存在的列");
                            }
                            Some("text") => {
                                let text =
                                    part["value"].as_str().context("联合字段缺少文本内容")?;
                                ensure!(text.chars().count() <= 1000, "联合字段固定文本过长");
                            }
                            Some("control") => {
                                let code = part["code"].as_str().context("联合字段控制符无效")?;
                                ensure!(
                                    matches!(code, "lf" | "crlf" | "tab" | "gs" | "space"),
                                    "联合字段控制符不受支持"
                                );
                            }
                            _ => anyhow::bail!("联合字段片段类型不受支持"),
                        }
                    }
                }
            }
            Ok(json!({"columns":cols.len(),"rows":rows.len()}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dataset_validation_accepts_marked_and_joint_fields_and_rejects_invalid_ones() {
        let valid = json!({
            "columns": ["编号", "名称"],
            "rows": [["001", "交换机"], ["002", "路由器"]],
            "marked": [true, false],
            "joint_fields": [{
                "name": "完整标签",
                "parts": [
                    {"kind": "column", "column": "编号"},
                    {"kind": "control", "code": "tab"},
                    {"kind": "text", "value": "-"},
                    {"kind": "column", "column": "名称"}
                ]
            }]
        });
        assert_eq!(
            validate_resource(ResourceKind::Dataset, &valid).unwrap(),
            json!({"columns": 2, "rows": 2})
        );
        // Legacy datasets without marked / joint_fields remain valid.
        let legacy = json!({"columns": ["编号"], "rows": [["001"]]});
        assert!(validate_resource(ResourceKind::Dataset, &legacy).is_ok());

        // Mismatched marked length is rejected.
        let bad_marked = json!({"columns": ["编号"], "rows": [["001"]], "marked": [true, false]});
        assert!(validate_resource(ResourceKind::Dataset, &bad_marked).is_err());

        // Joint field colliding with existing column is rejected.
        let dup_joint = json!({
            "columns": ["编号"],
            "rows": [["001"]],
            "joint_fields": [{"name": "编号", "parts": [{"kind": "column", "column": "编号"}]}]
        });
        assert!(validate_resource(ResourceKind::Dataset, &dup_joint).is_err());

        // Joint field referencing nonexistent column is rejected.
        let missing_col = json!({
            "columns": ["编号"],
            "rows": [["001"]],
            "joint_fields": [{"name": "组合", "parts": [{"kind": "column", "column": "不存在"}]}]
        });
        assert!(validate_resource(ResourceKind::Dataset, &missing_col).is_err());
    }

    #[test]
    fn template_validation_accepts_page_fields_and_legacy_and_rejects_invalid_margins() {
        let modern = json!({
            "schema_version": 1,
            "width_mm": 60.0,
            "height_mm": 18.0,
            "dpi": 360,
            "type_id": "general",
            "orientation": "portrait",
            "length_mode": "auto",
            "margin_uniform": false,
            "margins_mm": {"top": 4.0, "right": 1.0, "bottom": 2.5, "left": 1.0},
            "objects": []
        });
        assert!(validate_resource(ResourceKind::Template, &modern).is_ok());

        // Legacy template without orientation / length_mode / margins_mm remains valid.
        let legacy = json!({
            "schema_version": 1,
            "width_mm": 50.0,
            "height_mm": 12.0,
            "dpi": 300,
            "type_id": "general",
            "objects": []
        });
        assert!(validate_resource(ResourceKind::Template, &legacy).is_ok());

        for bad in [
            json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"orientation":"diagonal","objects":[]}),
            json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"length_mode":"stretch","objects":[]}),
            json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"margin_uniform":"yes","objects":[]}),
            json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"margins_mm":{"top":-1,"right":0,"bottom":0,"left":0},"objects":[]}),
            json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"margins_mm":{"top":0,"right":25,"bottom":0,"left":25},"objects":[]}),
            json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"margins_mm":{"top":9,"right":0,"bottom":9,"left":0},"objects":[]}),
        ] {
            assert!(
                validate_resource(ResourceKind::Template, &bad).is_err(),
                "expected invalid template to fail: {bad}"
            );
        }
    }
}
