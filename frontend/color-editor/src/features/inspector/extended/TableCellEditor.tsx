import { type ChangeEvent, useMemo, useRef, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  createDefaultCropRect,
  createDefaultDateTimeOffset,
  type ImageFitMode,
  type SequenceSpec,
  UNIFIED_TABLE_CELL_KINDS,
  type UnifiedDateTimeOffsetUnit,
  type UnifiedDateTimeUpdateMode,
  type UnifiedTableCell,
  type UnifiedTableCellBarcode,
  type UnifiedTableCellDateTime,
  type UnifiedTableCellImage,
  type UnifiedTableCellKind,
  type UnifiedTableCellRef,
  type UnifiedTableGroup,
} from "../../../model/index.ts";
import {
  DATETIME_FORMATS,
  DATETIME_OFFSET_UNITS,
  datetimeUpdateModesForAdapter,
  resolveDateTimeText,
  toLocalIsoString,
} from "../../../shared-mono/editor-datetime.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import { NumberField, ToggleSwitch } from "../../../ui/index.ts";
import { coreInspectorStyles as cs, InspectorSection } from "../core/index.ts";
import { BarcodeFieldsForm } from "./BarcodeFieldsForm.tsx";
import type { BarcodeFieldValues } from "./barcode-helpers.ts";
import styles from "./ExtendedInspector.module.css";
import {
  type BarcodeCatalogItem,
  type ExtendedCellUploadedImage,
  type ExtendedInspectorDataContext,
  translateUnifiedStoreError,
} from "./extended-types.ts";

export interface TableCellEditorProps {
  readonly store: UnifiedEditorStoreApi;
  readonly table: UnifiedTableGroup;
  readonly cell: UnifiedTableCell;
  readonly dpi: number;
  readonly unit?: "mm" | "in";
  readonly sequence: SequenceSpec;
  readonly barcodeTypes: readonly BarcodeCatalogItem[];
  readonly dataContext?: ExtendedInspectorDataContext;
  readonly disabled?: boolean;
  readonly onUploadCellImage?: (file: File) => Promise<ExtendedCellUploadedImage>;
  readonly onCropCellImage?: (tableId: string, cell: UnifiedTableCellRef) => void;
  readonly resolveAssetUrl?: (assetId: string) => string;
  readonly onOpenBarcodeSequence?: (
    objectId: string,
    selection?: { readonly start: number; readonly end: number },
  ) => void;
  readonly onError?: (message: string) => void;
  readonly onNotice?: (message: string) => void;
}

const IMAGE_FITS: readonly ImageFitMode[] = ["contain", "cover", "stretch"];

function defaultCellBarcode(defaultSymbology = "CODE_128"): UnifiedTableCellBarcode {
  return {
    symbology: defaultSymbology,
    size_mode: "px",
    scale: 2,
    bar_height: 50,
    include_text: false,
    options: {},
  };
}

function defaultCellDateTime(now: Date): UnifiedTableCellDateTime {
  return {
    dt_format: "YYYY-MM-DD",
    dt_update_mode: "at_print",
    dt_fixed_value: toLocalIsoString(now),
    dt_offset: createDefaultDateTimeOffset(),
    dt_offset_field: "",
    dt_offset_field_unit: "days",
    dt_offset_field_sign: 1,
    dt_half_width: true,
  };
}

function cellToBarcodeFieldValues(
  cell: UnifiedTableCell,
  fallbackSymbology: string,
): BarcodeFieldValues {
  const b = cell.barcode;
  return {
    content: cell.text,
    symbology: b?.symbology || fallbackSymbology,
    size_mode: b?.size_mode ?? "px",
    scale: b?.scale ?? 2,
    bar_height: b?.bar_height ?? 50,
    narrow_bar_mm: b?.narrow_bar_mm,
    bar_height_mm: b?.bar_height_mm,
    include_text: Boolean(b?.include_text),
    options: b?.options ?? {},
  };
}

function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") resolve(reader.result);
      else reject(new Error("read failed"));
    };
    reader.onerror = () => reject(new Error("read failed"));
    reader.readAsDataURL(file);
  });
}

export function TableCellEditor({
  store,
  table,
  cell,
  dpi,
  unit = "mm",
  sequence,
  barcodeTypes,
  dataContext,
  disabled = false,
  onUploadCellImage,
  onCropCellImage,
  resolveAssetUrl,
  onOpenBarcodeSequence,
  onError,
  onNotice,
}: TableCellEditorProps) {
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const cellKey = `${table.id}:${String(cell.row)}:${String(cell.col)}`;
  const [pendingImageKey, setPendingImageKey] = useState<string | null>(null);

  const cellRef: UnifiedTableCellRef = { row: cell.row, col: cell.col };
  const storedKind: UnifiedTableCellKind = cell.kind ?? "text";
  const effectiveKind: UnifiedTableCellKind = pendingImageKey === cellKey ? "image" : storedKind;
  const fallbackSymbology = barcodeTypes[0]?.id ?? "CODE_128";
  const now = dataContext?.now ?? new Date();
  const fields = dataContext?.fields ?? [];
  const row = (dataContext?.row ?? {}) as Record<string, string>;
  const adapter = dataContext?.adapter ?? "";

  const commitCell = (
    patch: Partial<Omit<UnifiedTableCell, "row" | "col" | "rowspan" | "colspan">>,
  ) => {
    const res = store.getState().updateTableCell(table.id, cellRef, patch);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
    return res.ok;
  };

  const handleKindChange = (nextKind: UnifiedTableCellKind) => {
    if (disabled) return;
    if (nextKind === "image") {
      const hasValidImg = Boolean(cell.image?.asset_id || cell.image?.inline_source);
      if (hasValidImg) {
        setPendingImageKey(null);
        commitCell({ kind: "image" });
      } else {
        setPendingImageKey(cellKey);
      }
      return;
    }

    setPendingImageKey(null);
    if (nextKind === "text") {
      commitCell({ kind: "text" });
    } else if (nextKind === "barcode") {
      commitCell({
        kind: "barcode",
        barcode: cell.barcode ?? defaultCellBarcode(fallbackSymbology),
      });
    } else if (nextKind === "datetime") {
      commitCell({
        kind: "datetime",
        datetime: cell.datetime ?? defaultCellDateTime(now),
      });
    }
  };

  const handleImageFileChange = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file || disabled) return;
    try {
      const uploaded: ExtendedCellUploadedImage = onUploadCellImage
        ? await onUploadCellImage(file)
        : { inline_source: await readFileAsDataUrl(file) };
      const base: UnifiedTableCellImage = {
        fit: cell.image?.fit ?? "contain",
        flip_x: cell.image?.flip_x ?? false,
        flip_y: cell.image?.flip_y ?? false,
        transparent_bg: cell.image?.transparent_bg ?? false,
        crop_rect: createDefaultCropRect(),
        ...(uploaded.asset_id ? { asset_id: uploaded.asset_id } : {}),
        ...(uploaded.inline_source ? { inline_source: uploaded.inline_source } : {}),
        ...(uploaded.inline_original ? { inline_original: uploaded.inline_original } : {}),
      };
      if (commitCell({ kind: "image", image: base })) {
        setPendingImageKey(null);
      }
    } catch {
      onError?.(t("inspector.ext.error.imageReadFailed"));
    }
  };

  const dtValue = useMemo<UnifiedTableCellDateTime>(
    () => cell.datetime ?? defaultCellDateTime(now),
    [cell.datetime, now],
  );
  const [dtFormatDraft, setDtFormatDraft] = useState<{
    readonly key: string;
    readonly text: string;
  } | null>(null);
  const dtFormatInputValue =
    dtFormatDraft && dtFormatDraft.key === cellKey ? dtFormatDraft.text : dtValue.dt_format;

  const dtResolved = useMemo(() => {
    if (effectiveKind !== "datetime") return null;
    return resolveDateTimeText(dtValue, {
      now,
      row,
      strict: false,
    });
  }, [effectiveKind, dtValue, now, row]);

  const dtFormatGroups = useMemo(() => {
    const grouped = new Map<string, (typeof DATETIME_FORMATS)[number][]>();
    let matched = false;
    for (const item of DATETIME_FORMATS) {
      if (item.pattern === dtValue.dt_format) matched = true;
      const list = grouped.get(item.group) ?? [];
      list.push(item);
      grouped.set(item.group, list);
    }
    return { groups: Array.from(grouped.entries()), matched };
  }, [dtValue.dt_format]);

  const updateDateTime = (patch: Partial<UnifiedTableCellDateTime>) => {
    const next: UnifiedTableCellDateTime = {
      ...dtValue,
      ...patch,
      dt_offset: patch.dt_offset ? { ...dtValue.dt_offset, ...patch.dt_offset } : dtValue.dt_offset,
    };
    commitCell({ kind: "datetime", datetime: next });
  };

  const updateCellImage = (patch: Partial<UnifiedTableCellImage>) => {
    if (!cell.image) return;
    commitCell({ kind: "image", image: { ...cell.image, ...patch } });
  };

  const imagePreviewSrc =
    cell.image?.inline_source ??
    (cell.image?.asset_id ? resolveAssetUrl?.(cell.image.asset_id) : undefined);
  const hasImage = Boolean(cell.image?.asset_id || cell.image?.inline_source);

  return (
    <div className={cs.field} data-testid="ext-table-cell-editor">
      <div className={cs.field}>
        <span className={cs.fieldLabel}>{t("inspector.table.cellKind")}</span>
        <fieldset
          className={cs.segGroup}
          aria-label={t("inspector.table.cellKind")}
          data-testid="ext-table-cell-kind"
        >
          {UNIFIED_TABLE_CELL_KINDS.map((kind) => (
            <button
              key={kind}
              type="button"
              className={cs.segBtn}
              aria-pressed={effectiveKind === kind}
              disabled={disabled}
              data-testid={`ext-table-cell-kind-${kind}`}
              onClick={() => handleKindChange(kind)}
            >
              {t(`inspector.table.cellKind.${kind}`)}
            </button>
          ))}
        </fieldset>
      </div>

      {effectiveKind === "text" && (
        <div className={cs.field} data-testid="ext-table-cell-text-editor">
          <div className={cs.row}>
            <span className={cs.fieldLabel}>{t("inspector.table.cellText")}</span>
            {fields.length > 0 && (
              <select
                className={cs.select}
                style={{ width: "auto", minHeight: 24, padding: "1px 6px", fontSize: 11 }}
                aria-label={t("inspector.barcode.insertField")}
                data-testid="ext-table-cell-insert-field"
                value=""
                disabled={disabled}
                onChange={(e) => {
                  if (e.target.value) {
                    commitCell({ kind: "text", text: `${cell.text}{{${e.target.value}}}` });
                  }
                }}
              >
                <option value="">{t("inspector.barcode.insertField")}</option>
                {fields.map((f) => (
                  <option key={f} value={f}>
                    {f}
                  </option>
                ))}
              </select>
            )}
          </div>
          <textarea
            className={cs.textarea}
            rows={2}
            aria-label={t("inspector.table.cellText")}
            data-testid="ext-table-cell-text-input"
            value={cell.text}
            disabled={disabled}
            onChange={(e) => commitCell({ kind: "text", text: e.target.value })}
          />
        </div>
      )}

      {effectiveKind === "barcode" && (
        <div className={cs.field} data-testid="ext-table-cell-barcode-editor">
          <BarcodeFieldsForm
            values={cellToBarcodeFieldValues(cell, fallbackSymbology)}
            dpi={dpi}
            unit={unit}
            barcodeTypes={barcodeTypes}
            sequence={sequence}
            fields={fields}
            disabled={disabled}
            contentDisabled={disabled}
            testIdPrefix="ext-cell-bc"
            onChangeValues={(next) => {
              const barcodePatch: UnifiedTableCellBarcode = {
                symbology: next.symbology,
                size_mode: next.size_mode,
                scale: next.scale,
                bar_height: next.bar_height,
                ...(next.narrow_bar_mm !== undefined ? { narrow_bar_mm: next.narrow_bar_mm } : {}),
                ...(next.bar_height_mm !== undefined ? { bar_height_mm: next.bar_height_mm } : {}),
                include_text: next.include_text,
                options: { ...next.options },
              };
              commitCell({ kind: "barcode", text: next.content, barcode: barcodePatch });
            }}
            onApplyPartialSequence={({ boundText, sequencePatch }) => {
              const state = store.getState();
              state.beginTransaction("table-cell-barcode-sequence");
              const seqRes = state.updateSequence(sequencePatch);
              if (!seqRes.ok) {
                state.cancelTransaction();
                onError?.(translateUnifiedStoreError(seqRes.code));
                return;
              }
              const cellRes = state.updateTableCell(table.id, cellRef, {
                kind: "barcode",
                text: boundText,
                barcode: cell.barcode ?? defaultCellBarcode(fallbackSymbology),
              });
              if (!cellRes.ok) {
                state.cancelTransaction();
                onError?.(translateUnifiedStoreError(cellRes.code));
                return;
              }
              state.commitTransaction();
              onNotice?.(t("inspector.barcode.partialSeqApplied"));
            }}
            onOpenPartialSequenceDialog={
              onOpenBarcodeSequence
                ? (sel) =>
                    onOpenBarcodeSequence(
                      `${table.id}:${String(cell.row)}:${String(cell.col)}`,
                      sel,
                    )
                : undefined
            }
            onError={onError}
          />
        </div>
      )}

      {effectiveKind === "image" && (
        <div className={cs.field} data-testid="ext-table-cell-image-editor">
          <input
            ref={fileInputRef}
            type="file"
            accept="image/png,image/jpeg,image/webp"
            className={cs.hiddenInput}
            data-testid="ext-table-cell-image-file"
            onChange={handleImageFileChange}
          />
          <div className={styles.previewCard}>
            <div className={styles.previewMain}>
              {imagePreviewSrc && <img src={imagePreviewSrc} alt="" className={styles.cellThumb} />}
              <button
                type="button"
                className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                disabled={disabled}
                data-testid="ext-table-cell-image-pick"
                onClick={() => fileInputRef.current?.click()}
              >
                {hasImage
                  ? t("inspector.table.cellImageReplace")
                  : t("inspector.table.cellImagePick")}
              </button>
            </div>
            {hasImage && (
              <div className={cs.btnRow}>
                {onCropCellImage && (
                  <button
                    type="button"
                    className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                    disabled={disabled}
                    data-testid="ext-table-cell-image-crop"
                    onClick={() => onCropCellImage(table.id, cellRef)}
                  >
                    {t("inspector.table.cellImageCrop")}
                  </button>
                )}
                <button
                  type="button"
                  className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                  disabled={disabled}
                  data-testid="ext-table-cell-image-reset-crop"
                  onClick={() => updateCellImage({ crop_rect: createDefaultCropRect() })}
                >
                  {t("inspector.table.cellImageResetCrop")}
                </button>
                <button
                  type="button"
                  className={`${cs.actionBtn} ${cs.actionBtnCompact} ${cs.dangerBtn}`}
                  disabled={disabled}
                  data-testid="ext-table-cell-image-clear"
                  onClick={() => {
                    setPendingImageKey(null);
                    commitCell({ kind: "text", image: undefined });
                  }}
                >
                  {t("inspector.table.cellImageClear")}
                </button>
              </div>
            )}
          </div>

          {hasImage && cell.image && (
            <>
              <div className={cs.field}>
                <span className={cs.fieldLabel}>{t("inspector.image.fit")}</span>
                <select
                  className={cs.select}
                  aria-label={t("inspector.image.fit")}
                  data-testid="ext-table-cell-image-fit"
                  value={cell.image.fit}
                  disabled={disabled}
                  onChange={(e) => updateCellImage({ fit: e.target.value as ImageFitMode })}
                >
                  {IMAGE_FITS.map((fit) => (
                    <option key={fit} value={fit}>
                      {t(`inspector.image.fit.${fit}`)}
                    </option>
                  ))}
                </select>
              </div>
              <ToggleSwitch
                label={t("inspector.table.cellImageFlipX")}
                checked={cell.image.flip_x}
                disabled={disabled}
                testId="ext-table-cell-image-flip-x"
                onChange={(flip_x) => updateCellImage({ flip_x })}
              />
              <ToggleSwitch
                label={t("inspector.table.cellImageFlipY")}
                checked={cell.image.flip_y}
                disabled={disabled}
                testId="ext-table-cell-image-flip-y"
                onChange={(flip_y) => updateCellImage({ flip_y })}
              />
              <ToggleSwitch
                label={t("inspector.table.cellImageTransparent")}
                checked={cell.image.transparent_bg}
                disabled={disabled}
                testId="ext-table-cell-image-transparent"
                onChange={(transparent_bg) => updateCellImage({ transparent_bg })}
              />
            </>
          )}
        </div>
      )}

      {effectiveKind === "datetime" && (
        <div className={cs.field} data-testid="ext-table-cell-datetime-editor">
          {dtResolved && (
            <div
              className={
                dtResolved.warning
                  ? `${styles.dtPreview} ${styles.dtPreviewWarn}`
                  : styles.dtPreview
              }
              data-testid="ext-table-cell-dt-preview"
            >
              <div>{dtResolved.text}</div>
              {dtResolved.warning && <div className={cs.hintText}>{dtResolved.warning}</div>}
            </div>
          )}

          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("inspector.table.dtFormatPreset")}</span>
            <select
              className={cs.select}
              aria-label={t("inspector.table.dtFormatPreset")}
              data-testid="ext-table-cell-dt-preset"
              value={dtFormatGroups.matched ? dtValue.dt_format : "__custom__"}
              disabled={disabled}
              onChange={(e) => {
                if (e.target.value !== "__custom__") {
                  setDtFormatDraft(null);
                  updateDateTime({ dt_format: e.target.value });
                }
              }}
            >
              {dtFormatGroups.groups.map(([groupLabel, items]) => (
                <optgroup key={groupLabel} label={groupLabel}>
                  {items.map((item) => (
                    <option key={item.id} value={item.pattern}>
                      {item.label}
                    </option>
                  ))}
                </optgroup>
              ))}
              <option value="__custom__">{t("inspector.table.dtCustom")}</option>
            </select>
          </div>

          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("inspector.table.dtFormat")}</span>
            <input
              type="text"
              className={cs.input}
              aria-label={t("inspector.table.dtFormat")}
              data-testid="ext-table-cell-dt-format"
              maxLength={120}
              value={dtFormatInputValue}
              disabled={disabled}
              onChange={(e) => {
                const nextVal = e.target.value;
                setDtFormatDraft({ key: cellKey, text: nextVal });
                if (nextVal.trim()) updateDateTime({ dt_format: nextVal });
              }}
              onBlur={() => {
                setDtFormatDraft(null);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.currentTarget.blur();
                } else if (e.key === "Escape") {
                  setDtFormatDraft(null);
                  e.currentTarget.blur();
                }
              }}
            />
          </div>

          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("inspector.table.dtUpdateMode")}</span>
            <select
              className={cs.select}
              aria-label={t("inspector.table.dtUpdateMode")}
              data-testid="ext-table-cell-dt-mode"
              value={dtValue.dt_update_mode}
              disabled={disabled}
              onChange={(e) => {
                const mode = e.target.value as UnifiedDateTimeUpdateMode;
                updateDateTime({
                  dt_update_mode: mode,
                  ...(mode !== "at_print" && !dtValue.dt_fixed_value
                    ? { dt_fixed_value: toLocalIsoString(now) }
                    : {}),
                });
              }}
            >
              {datetimeUpdateModesForAdapter(adapter).map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                </option>
              ))}
            </select>
          </div>

          {dtValue.dt_update_mode !== "at_print" && (
            <div className={cs.field}>
              <span className={cs.fieldLabel}>{t("inspector.table.dtFixedValue")}</span>
              <input
                type="datetime-local"
                step={1}
                className={cs.input}
                aria-label={t("inspector.table.dtFixedValue")}
                data-testid="ext-table-cell-dt-fixed"
                value={(dtValue.dt_fixed_value || toLocalIsoString(now)).slice(0, 19)}
                disabled={disabled}
                onChange={(e) => {
                  const raw = e.target.value;
                  if (!raw) return;
                  updateDateTime({ dt_fixed_value: raw.length === 16 ? `${raw}:00` : raw });
                }}
              />
              <button
                type="button"
                className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                disabled={disabled}
                data-testid="ext-table-cell-dt-now"
                onClick={() => updateDateTime({ dt_fixed_value: toLocalIsoString(new Date()) })}
              >
                {t("inspector.table.dtSetNow")}
              </button>
            </div>
          )}

          <ToggleSwitch
            label={t("inspector.table.dtHalfWidth")}
            checked={dtValue.dt_half_width}
            disabled={disabled}
            testId="ext-table-cell-dt-half-width"
            onChange={(dt_half_width) => updateDateTime({ dt_half_width })}
          />

          <InspectorSection
            title={t("inspector.table.dtOffset")}
            collapsible
            defaultOpen={
              Object.values(dtValue.dt_offset).some((v) => v !== 0) ||
              Boolean(dtValue.dt_offset_field)
            }
            testId="ext-table-cell-dt-offset-section"
          >
            <div className={cs.grid3}>
              {DATETIME_OFFSET_UNITS.map((u) => {
                const unitKey = u.id as UnifiedDateTimeOffsetUnit;
                return (
                  <NumberField
                    key={u.id}
                    label={t(`inspector.table.dtUnit.${u.id}`)}
                    value={dtValue.dt_offset[unitKey] ?? 0}
                    min={-9999}
                    max={9999}
                    step={1}
                    decimals={0}
                    disabled={disabled}
                    testId={`ext-table-cell-dt-off-${u.id}`}
                    onCommit={(val) =>
                      updateDateTime({
                        dt_offset: { ...dtValue.dt_offset, [unitKey]: Math.trunc(val) },
                      })
                    }
                  />
                );
              })}
            </div>

            <div className={cs.field}>
              <span className={cs.fieldLabel}>{t("inspector.table.dtOffsetField")}</span>
              <select
                className={cs.select}
                aria-label={t("inspector.table.dtOffsetField")}
                data-testid="ext-table-cell-dt-offset-field"
                value={dtValue.dt_offset_field}
                disabled={disabled}
                onChange={(e) => updateDateTime({ dt_offset_field: e.target.value })}
              >
                <option value="">{t("inspector.table.dtOffsetNone")}</option>
                {fields.map((f) => (
                  <option key={f} value={f}>
                    {f}
                  </option>
                ))}
                {dtValue.dt_offset_field && !fields.includes(dtValue.dt_offset_field) && (
                  <option value={dtValue.dt_offset_field}>{dtValue.dt_offset_field}</option>
                )}
              </select>
            </div>

            {dtValue.dt_offset_field && (
              <div className={cs.grid2}>
                <div className={cs.field}>
                  <span className={cs.fieldLabel}>{t("inspector.table.dtOffsetSign")}</span>
                  <select
                    className={cs.select}
                    aria-label={t("inspector.table.dtOffsetSign")}
                    data-testid="ext-table-cell-dt-offset-sign"
                    value={String(dtValue.dt_offset_field_sign)}
                    disabled={disabled}
                    onChange={(e) =>
                      updateDateTime({
                        dt_offset_field_sign: Number(e.target.value) === -1 ? -1 : 1,
                      })
                    }
                  >
                    <option value="1">{t("inspector.table.dtOffsetPlus")}</option>
                    <option value="-1">{t("inspector.table.dtOffsetMinus")}</option>
                  </select>
                </div>
                <div className={cs.field}>
                  <span className={cs.fieldLabel}>{t("inspector.table.dtOffsetUnit")}</span>
                  <select
                    className={cs.select}
                    aria-label={t("inspector.table.dtOffsetUnit")}
                    data-testid="ext-table-cell-dt-offset-unit"
                    value={dtValue.dt_offset_field_unit}
                    disabled={disabled}
                    onChange={(e) =>
                      updateDateTime({
                        dt_offset_field_unit: e.target.value as UnifiedDateTimeOffsetUnit,
                      })
                    }
                  >
                    {DATETIME_OFFSET_UNITS.map((u) => (
                      <option key={u.id} value={u.id}>
                        {t(`inspector.table.dtUnit.${u.id}`)}
                      </option>
                    ))}
                  </select>
                </div>
              </div>
            )}
          </InspectorSection>
        </div>
      )}
    </div>
  );
}
