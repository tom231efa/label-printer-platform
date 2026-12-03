import { useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { NoticeBanner } from "../../ui/index.ts";
import styles from "./DataMergeDialog.module.css";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import {
  CONTROL_CODE_IDS,
  CONTROL_CODE_MAP,
  evaluateDataJointField,
  validateDataJointField,
} from "./mono-data-bridge.ts";
import type { DataControlCodeId, DatasetJointField, DatasetJointFieldPart } from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

interface KeyedJointPart {
  readonly id: string;
  readonly part: DatasetJointFieldPart;
}

export interface DataJointFieldPanelProps {
  readonly controller: DataMergeController;
}

function escapePreviewControlChars(text: string): string {
  return text
    .replaceAll("\r", "\\r")
    .replaceAll("\n", "\\n")
    .replaceAll("\t", "\\t")
    .replaceAll("\x1d", "<GS>");
}

function formatPartSummary(part: DatasetJointFieldPart): string {
  if (part.kind === "column") return `[${part.column}]`;
  if (part.kind === "control") return CONTROL_CODE_MAP[part.code]?.badge ?? part.code;
  return `"${part.value}"`;
}

/**
 * Joint field manager & builder: combines columns, literal text, and 5 control codes
 * (`lf`, `crlf`, `tab`, `gs`, `space`) using `shared-mono/editor-data-model`.
 */
export function DataJointFieldPanel({ controller }: DataJointFieldPanelProps) {
  const { dataset } = controller;
  const columns = dataset?.data.columns ?? [];
  const jointFields = dataset?.data.joint_fields ?? [];

  const [editing, setEditing] = useState(false);
  const [editingOriginName, setEditingOriginName] = useState<string | null>(null);
  const [nameInput, setNameInput] = useState("");
  const [parts, setParts] = useState<KeyedJointPart[]>([]);
  const [pickCol, setPickCol] = useState("");
  const [pickCtrl, setPickCtrl] = useState<DataControlCodeId>("lf");
  const [formError, setFormError] = useState<string | null>(null);
  const partSeqRef = useRef(0);

  const makeKeyedPart = (part: DatasetJointFieldPart): KeyedJointPart => {
    partSeqRef.current += 1;
    return { id: `part-${partSeqRef.current}`, part };
  };

  const sampleRow = useMemo<Record<string, string>>(() => {
    if (!dataset || columns.length === 0 || dataset.data.rows.length === 0) return {};
    const first = dataset.data.rows[0] ?? [];
    const out: Record<string, string> = {};
    columns.forEach((col, i) => {
      out[col] = String(first[i] ?? "");
    });
    return out;
  }, [columns, dataset]);

  const openEditor = (existing: DatasetJointField | null) => {
    setEditingOriginName(existing ? existing.name : null);
    setNameInput(existing ? existing.name : "");
    const rawParts: DatasetJointFieldPart[] = existing
      ? (structuredClone(existing.parts) as DatasetJointFieldPart[])
      : columns[0]
        ? [{ kind: "column", column: columns[0] }]
        : [];
    setParts(rawParts.map(makeKeyedPart));
    setPickCol(columns[0] ?? "");
    setPickCtrl("lf");
    setFormError(null);
    setEditing(true);
  };

  const handleSave = () => {
    if (!dataset) return;
    setFormError(null);
    try {
      const seqField = controller.canvasDataContext.sequence?.enabled
        ? controller.canvasDataContext.sequence.field
        : null;
      const validated = validateDataJointField(
        { name: nameInput, parts: parts.map((entry) => entry.part) },
        columns,
        jointFields,
        seqField,
        editingOriginName,
      );
      controller.saveJointField(validated, editingOriginName);
      setEditing(false);
    } catch (err) {
      setFormError(err instanceof Error ? err.message : t("dataMerge.error.actionFailed"));
    }
  };

  const movePart = (idx: number, delta: -1 | 1) => {
    const nextIdx = idx + delta;
    if (nextIdx < 0 || nextIdx >= parts.length) return;
    const copy = [...parts];
    const [moved] = copy.splice(idx, 1);
    if (!moved) return;
    copy.splice(nextIdx, 0, moved);
    setParts(copy);
  };

  if (columns.length === 0) {
    return (
      <div className={styles.emptyPanel} data-testid="data-joint-empty">
        <button
          type="button"
          className={styles.primaryBtn}
          onClick={() => controller.setDialogTab("dataset")}
        >
          <DataMergeIcon name="database" size={14} />
          <span>{t("dataMerge.tab.dataset")}</span>
        </button>
      </div>
    );
  }

  const draftPreview =
    parts.length > 0
      ? evaluateDataJointField({ parts: parts.map((entry) => entry.part) }, sampleRow)
      : "";

  return (
    <div className={styles.panelStack} data-testid="data-joint-panel">
      {!editing ? (
        <>
          <div className={styles.sectionHead}>
            <button
              type="button"
              className={styles.primaryBtn}
              data-testid="data-joint-add-btn"
              onClick={() => openEditor(null)}
            >
              <DataMergeIcon name="plus" size={14} />
              <span>{t("dataMerge.joint.add")}</span>
            </button>
          </div>

          {jointFields.length > 0 && (
            <ul className={styles.jointList} data-testid="data-joint-list">
              {jointFields.map((item) => {
                const formula = item.parts.map(formatPartSummary).join(" + ");
                const preview = evaluateDataJointField(item, sampleRow);
                return (
                  <li key={item.name} className={styles.jointItem}>
                    <div className={styles.jointItemMain}>
                      <strong className={styles.jointToken}>{`{{${item.name}}}`}</strong>
                      <span className={styles.jointMeta}>{formula}</span>
                      {preview && (
                        <code className={styles.previewCode}>
                          {escapePreviewControlChars(preview.slice(0, 60))}
                        </code>
                      )}
                    </div>
                    <div className={styles.inlineActions}>
                      <button
                        type="button"
                        className={styles.btn}
                        data-testid={`data-joint-edit-${item.name}`}
                        onClick={() => openEditor(item)}
                      >
                        {t("dataMerge.joint.edit")}
                      </button>
                      <button
                        type="button"
                        className={styles.iconBtn}
                        title={t("dataMerge.joint.delete")}
                        aria-label={t("dataMerge.joint.delete")}
                        data-testid={`data-joint-del-${item.name}`}
                        onClick={() => controller.deleteJointField(item.name)}
                      >
                        <DataMergeIcon name="trash" size={14} />
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </>
      ) : (
        <section className={styles.sectionBox} data-testid="data-joint-builder">
          <div className={styles.fieldRow}>
            <label className={styles.fieldLabel} htmlFor="dm-joint-name">
              {t("dataMerge.joint.name")}
            </label>
            <input
              id="dm-joint-name"
              type="text"
              maxLength={100}
              className={`${styles.input} ${styles.grow}`}
              placeholder={t("dataMerge.joint.namePlaceholder")}
              value={nameInput}
              data-testid="data-joint-name-input"
              onChange={(e) => setNameInput(e.target.value)}
            />
          </div>

          <div className={styles.builderTools}>
            <select
              className={styles.select}
              value={pickCol || columns[0] || ""}
              aria-label={t("dataMerge.joint.tagCol")}
              data-testid="data-joint-col-pick"
              onChange={(e) => setPickCol(e.target.value)}
            >
              {columns.map((col) => (
                <option key={col} value={col}>
                  {col}
                </option>
              ))}
            </select>
            <button
              type="button"
              className={styles.btn}
              data-testid="data-joint-add-col"
              onClick={() => {
                const target = pickCol || columns[0];
                if (target) {
                  setParts((prev) => [...prev, makeKeyedPart({ kind: "column", column: target })]);
                }
              }}
            >
              <DataMergeIcon name="plus" size={13} />
              <span>{t("dataMerge.joint.addCol")}</span>
            </button>

            <button
              type="button"
              className={styles.btn}
              data-testid="data-joint-add-text"
              onClick={() =>
                setParts((prev) => [...prev, makeKeyedPart({ kind: "text", value: "-" })])
              }
            >
              <DataMergeIcon name="plus" size={13} />
              <span>{t("dataMerge.joint.addText")}</span>
            </button>

            <select
              className={styles.select}
              value={pickCtrl}
              aria-label={t("dataMerge.joint.tagCtrl")}
              data-testid="data-joint-ctrl-pick"
              onChange={(e) => setPickCtrl(e.target.value as DataControlCodeId)}
            >
              {CONTROL_CODE_IDS.map((code) => (
                <option key={code} value={code}>
                  {t(`dataMerge.joint.ctrl.${code}`)}
                </option>
              ))}
            </select>
            <button
              type="button"
              className={styles.btn}
              data-testid="data-joint-add-ctrl"
              onClick={() =>
                setParts((prev) => [...prev, makeKeyedPart({ kind: "control", code: pickCtrl })])
              }
            >
              <DataMergeIcon name="plus" size={13} />
              <span>{t("dataMerge.joint.addCtrl")}</span>
            </button>
          </div>

          <div className={styles.partsList} data-testid="data-joint-parts">
            {parts.map((entry, idx) => {
              const { part } = entry;
              return (
                <div key={entry.id} className={styles.partRow}>
                  {part.kind === "column" && (
                    <>
                      <span className={styles.partTag}>{t("dataMerge.joint.tagCol")}</span>
                      <select
                        className={`${styles.select} ${styles.grow}`}
                        value={part.column}
                        onChange={(e) =>
                          setParts((prev) =>
                            prev.map((item) =>
                              item.id === entry.id
                                ? { ...item, part: { kind: "column", column: e.target.value } }
                                : item,
                            ),
                          )
                        }
                      >
                        {columns.map((col) => (
                          <option key={col} value={col}>
                            {col}
                          </option>
                        ))}
                      </select>
                    </>
                  )}
                  {part.kind === "text" && (
                    <>
                      <span className={styles.partTag}>{t("dataMerge.joint.tagText")}</span>
                      <input
                        type="text"
                        className={`${styles.input} ${styles.grow}`}
                        placeholder={t("dataMerge.joint.textPlaceholder")}
                        value={part.value}
                        onChange={(e) =>
                          setParts((prev) =>
                            prev.map((item) =>
                              item.id === entry.id
                                ? { ...item, part: { kind: "text", value: e.target.value } }
                                : item,
                            ),
                          )
                        }
                      />
                    </>
                  )}
                  {part.kind === "control" && (
                    <>
                      <span className={styles.partTag}>{t("dataMerge.joint.tagCtrl")}</span>
                      <select
                        className={`${styles.select} ${styles.grow}`}
                        value={part.code}
                        onChange={(e) =>
                          setParts((prev) =>
                            prev.map((item) =>
                              item.id === entry.id
                                ? {
                                    ...item,
                                    part: {
                                      kind: "control",
                                      code: e.target.value as DataControlCodeId,
                                    },
                                  }
                                : item,
                            ),
                          )
                        }
                      >
                        {CONTROL_CODE_IDS.map((code) => (
                          <option key={code} value={code}>
                            {t(`dataMerge.joint.ctrl.${code}`)}
                          </option>
                        ))}
                      </select>
                    </>
                  )}

                  <button
                    type="button"
                    className={styles.iconBtn}
                    title={t("dataMerge.joint.moveUp")}
                    aria-label={t("dataMerge.joint.moveUp")}
                    disabled={idx === 0}
                    onClick={() => movePart(idx, -1)}
                  >
                    <DataMergeIcon name="chevronUp" size={13} />
                  </button>
                  <button
                    type="button"
                    className={styles.iconBtn}
                    title={t("dataMerge.joint.moveDown")}
                    aria-label={t("dataMerge.joint.moveDown")}
                    disabled={idx === parts.length - 1}
                    onClick={() => movePart(idx, 1)}
                  >
                    <DataMergeIcon name="chevronDown" size={13} />
                  </button>
                  <button
                    type="button"
                    className={styles.iconBtn}
                    title={t("dataMerge.joint.deletePart")}
                    aria-label={t("dataMerge.joint.deletePart")}
                    onClick={() => setParts((prev) => prev.filter((item) => item.id !== entry.id))}
                  >
                    <DataMergeIcon name="trash" size={13} />
                  </button>
                </div>
              );
            })}
          </div>

          {parts.length > 0 && (
            <div className={styles.previewRow} data-testid="data-joint-preview">
              <span>
                {t("dataMerge.joint.preview", {
                  value: escapePreviewControlChars(draftPreview),
                })}
              </span>
            </div>
          )}

          {formError && (
            <NoticeBanner compact tone="error" message={formError} testId="data-joint-error" />
          )}

          <div className={styles.formFooter}>
            <button type="button" className={styles.btn} onClick={() => setEditing(false)}>
              {t("dataMerge.joint.cancel")}
            </button>
            <button
              type="button"
              className={styles.primaryBtn}
              data-testid="data-joint-save-btn"
              onClick={handleSave}
            >
              {t("dataMerge.joint.save")}
            </button>
          </div>
        </section>
      )}
    </div>
  );
}
