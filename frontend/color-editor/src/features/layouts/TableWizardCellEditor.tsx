import { type ChangeEvent, useId, useRef } from "react";
import { t } from "../../i18n/index.ts";
import {
  createDefaultCropRect,
  createDefaultDateTimeOffset,
  type ImageFitMode,
  type UnifiedDateTimeOffsetUnit,
  type UnifiedDateTimeUpdateMode,
  type UnifiedTableCell,
  type UnifiedTableCellBarcode,
  type UnifiedTableCellDateTime,
  type UnifiedTableCellImage,
  type UnifiedTableCellKind,
} from "../../model/index.ts";
import {
  DATETIME_FORMATS,
  DATETIME_OFFSET_UNITS,
  datetimeUpdateModesForAdapter,
  resolveDateTimeText,
  toLocalIsoString,
} from "../../shared-mono/editor-datetime.ts";
import { NumberField, ToggleSwitch } from "../../ui/index.ts";
import { DEFAULT_LAYOUT_BARCODE_TYPES } from "./layout-engine.ts";
import type { LayoutBarcodeTypeOption } from "./layout-types.ts";
import {
  fromDisplayLength,
  type LayoutLengthUnit,
  layoutUnitLabel,
  lengthFieldDecimals,
  lengthFieldStep,
  resolveLayoutUnit,
  toDisplayBound,
  toDisplayLength,
} from "./layout-unit-helpers.ts";
import styles from "./TableWizardDialog.module.css";
import {
  createDefaultCellPayloadForKind,
  type TableWizardUploadResult,
} from "./table-wizard-engine.ts";

export interface TableWizardCellEditorProps {
  readonly cell: UnifiedTableCell | null;
  readonly barcodeTypes?: readonly LayoutBarcodeTypeOption[];
  readonly adapter?: string;
  readonly unit?: LayoutLengthUnit;
  readonly previewRow?: Readonly<Record<string, unknown>>;
  readonly onUploadImage?: (file: File) => Promise<TableWizardUploadResult>;
  readonly onChangeCell: (nextCell: UnifiedTableCell) => void;
  readonly onError: (message: string) => void;
}

const IMAGE_DATA_URL_RE = /^data:image\/(png|jpeg|webp);base64,/;
const CELL_KINDS: readonly UnifiedTableCellKind[] = ["text", "barcode", "image", "datetime"];
const IMAGE_FITS: readonly ImageFitMode[] = ["contain", "cover", "stretch"];

function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
    reader.onerror = () => reject(new Error(t("uTableWiz.err.imageInvalid")));
    reader.readAsDataURL(file);
  });
}

export function TableWizardCellEditor({
  cell,
  barcodeTypes,
  adapter = "",
  unit,
  previewRow = {},
  onUploadImage,
  onChangeCell,
  onError,
}: TableWizardCellEditorProps) {
  const uid = useId();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const activeUnit = resolveLayoutUnit(unit);
  const unitLabel = layoutUnitLabel(activeUnit);
  const effectiveBarcodeTypes =
    barcodeTypes && barcodeTypes.length > 0 ? barcodeTypes : DEFAULT_LAYOUT_BARCODE_TYPES;

  if (!cell) {
    return (
      <div className={styles.cellEditorEmpty} data-testid="table-wizard-cell-empty">
        {t("uTableWiz.selectSingleCell")}
      </div>
    );
  }

  const kind: UnifiedTableCellKind = cell.kind ?? "text";

  const handleKindChange = (nextKind: UnifiedTableCellKind) => {
    if (nextKind === kind) return;
    onChangeCell(createDefaultCellPayloadForKind(cell, nextKind, effectiveBarcodeTypes));
  };

  const updateBarcode = (patch: Partial<UnifiedTableCellBarcode>) => {
    const current: UnifiedTableCellBarcode = cell.barcode ?? {
      symbology: effectiveBarcodeTypes[0]?.id ?? "CODE_128",
      size_mode: "px",
      scale: 2,
      bar_height: 60,
      include_text: false,
      options: {},
    };
    onChangeCell({ ...cell, kind: "barcode", barcode: { ...current, ...patch } });
  };

  const updateImage = (patch: Partial<UnifiedTableCellImage>) => {
    const current: UnifiedTableCellImage = cell.image ?? {
      asset_id: null,
      inline_source: null,
      inline_original: null,
      fit: "contain",
      flip_x: false,
      flip_y: false,
      transparent_bg: false,
      crop_rect: createDefaultCropRect(),
    };
    onChangeCell({ ...cell, kind: "image", image: { ...current, ...patch } });
  };

  const updateDateTime = (patch: Partial<UnifiedTableCellDateTime>) => {
    const current: UnifiedTableCellDateTime = cell.datetime ?? {
      dt_format: "YYYY-MM-DD",
      dt_update_mode: "at_print",
      dt_fixed_value: toLocalIsoString(new Date()),
      dt_offset: createDefaultDateTimeOffset(),
      dt_offset_field: "",
      dt_offset_field_unit: "days",
      dt_offset_field_sign: 1,
      dt_half_width: true,
    };
    onChangeCell({ ...cell, kind: "datetime", datetime: { ...current, ...patch } });
  };

  const handleImageFileChange = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    try {
      if (onUploadImage) {
        const uploaded = await onUploadImage(file);
        if (uploaded.assetId) {
          updateImage({
            asset_id: uploaded.assetId,
            inline_source: uploaded.inlineSource ?? null,
            crop_rect: createDefaultCropRect(),
          });
          return;
        }
        if (uploaded.inlineSource && IMAGE_DATA_URL_RE.test(uploaded.inlineSource)) {
          updateImage({
            asset_id: null,
            inline_source: uploaded.inlineSource,
            crop_rect: createDefaultCropRect(),
          });
          return;
        }
        throw new Error(t("uTableWiz.err.imageInvalid"));
      }
      const dataUrl = await readFileAsDataUrl(file);
      if (!IMAGE_DATA_URL_RE.test(dataUrl)) {
        throw new Error(t("uTableWiz.err.imageInvalid"));
      }
      updateImage({
        asset_id: null,
        inline_source: dataUrl,
        crop_rect: createDefaultCropRect(),
      });
    } catch (error) {
      onError(error instanceof Error ? error.message : t("uTableWiz.err.imageInvalid"));
    }
  };

  const dtModes = datetimeUpdateModesForAdapter(adapter);
  const dtResolved =
    kind === "datetime" && cell.datetime
      ? resolveDateTimeText(cell.datetime, {
          row: previewRow,
          strict: false,
        })
      : null;
  const dtMatchedPreset =
    kind === "datetime" &&
    cell.datetime &&
    DATETIME_FORMATS.some((item) => item.pattern === cell.datetime?.dt_format);

  return (
    <div className={styles.cellEditor} data-testid="table-wizard-cell-editor">
      <div className={styles.field}>
        <label className={styles.fieldLabel} htmlFor={`${uid}-kind`}>
          {t("uTableWiz.cellKind")}
        </label>
        <select
          id={`${uid}-kind`}
          className={styles.select}
          value={kind}
          data-testid="table-wizard-cell-kind"
          onChange={(e) => handleKindChange(e.target.value as UnifiedTableCellKind)}
        >
          {CELL_KINDS.map((k) => (
            <option key={k} value={k}>
              {t(`uTableWiz.cellKind.${k}`)}
            </option>
          ))}
        </select>
      </div>

      {kind === "text" && (
        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text`}>
            {t("uTableWiz.cellText")}
          </label>
          <textarea
            id={`${uid}-text`}
            className={styles.textarea}
            rows={3}
            value={cell.text}
            placeholder={t("uTableWiz.cellTextPlaceholder")}
            data-testid="table-wizard-cell-text"
            onChange={(e) => onChangeCell({ ...cell, kind: "text", text: e.target.value })}
          />
        </div>
      )}

      {kind === "barcode" && (
        <div className={styles.stack}>
          <div className={styles.grid2}>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-sym`}>
                {t("uTableWiz.bc.symbology")}
              </label>
              <select
                id={`${uid}-sym`}
                className={styles.select}
                value={cell.barcode?.symbology ?? effectiveBarcodeTypes[0]?.id ?? "CODE_128"}
                data-testid="table-wizard-bc-symbology"
                onChange={(e) => updateBarcode({ symbology: e.target.value })}
              >
                {effectiveBarcodeTypes.map((sym) => (
                  <option key={sym.id} value={sym.id}>
                    {sym.name ?? sym.id}
                  </option>
                ))}
              </select>
            </div>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-bc-mode`}>
                {t("uTableWiz.bc.sizeMode")}
              </label>
              <select
                id={`${uid}-bc-mode`}
                className={styles.select}
                value={cell.barcode?.size_mode ?? "px"}
                data-testid="table-wizard-bc-size-mode"
                onChange={(e) => {
                  const nextMode = e.target.value === "mm" ? "mm" : "px";
                  updateBarcode({
                    size_mode: nextMode,
                    ...(nextMode === "mm" && cell.barcode?.narrow_bar_mm === undefined
                      ? { narrow_bar_mm: 0.3 }
                      : {}),
                  });
                }}
              >
                <option value="px">{t("uTableWiz.bc.sizePx")}</option>
                <option value="mm">
                  {activeUnit === "in" ? t("uTableWiz.bc.sizeIn") : t("uTableWiz.bc.sizeMm")}
                </option>
              </select>
            </div>
          </div>

          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-bc-content`}>
              {t("uTableWiz.bc.content")}
            </label>
            <input
              id={`${uid}-bc-content`}
              type="text"
              className={styles.input}
              value={cell.text}
              data-testid="table-wizard-bc-content"
              onChange={(e) => onChangeCell({ ...cell, kind: "barcode", text: e.target.value })}
            />
          </div>

          {cell.barcode?.size_mode === "mm" ? (
            <div className={styles.grid2}>
              <NumberField
                label={t("uTableWiz.bc.narrowBar")}
                value={toDisplayLength(cell.barcode?.narrow_bar_mm ?? 0.3, activeUnit)}
                min={toDisplayBound(0.1, activeUnit, 3)}
                max={toDisplayBound(25, activeUnit)}
                step={lengthFieldStep(activeUnit, 0.05, true)}
                decimals={lengthFieldDecimals(activeUnit, 2)}
                unit={unitLabel}
                testId="table-wizard-bc-narrow-bar"
                onCommit={(val) =>
                  updateBarcode({ narrow_bar_mm: fromDisplayLength(val, activeUnit, 0.1, 25) })
                }
              />
              <NumberField
                label={t("uTableWiz.bc.barHeightMm")}
                value={toDisplayLength(cell.barcode?.bar_height_mm ?? 10, activeUnit)}
                min={toDisplayBound(1, activeUnit)}
                max={toDisplayBound(1000, activeUnit)}
                step={lengthFieldStep(activeUnit, 0.5)}
                decimals={lengthFieldDecimals(activeUnit, 1)}
                unit={unitLabel}
                testId="table-wizard-bc-height-mm"
                onCommit={(val) =>
                  updateBarcode({ bar_height_mm: fromDisplayLength(val, activeUnit, 1, 1000) })
                }
              />
            </div>
          ) : (
            <div className={styles.grid2}>
              <NumberField
                label={t("uTableWiz.bc.scale")}
                value={cell.barcode?.scale ?? 2}
                min={1}
                max={8}
                step={1}
                decimals={0}
                testId="table-wizard-bc-scale"
                onCommit={(scale) => updateBarcode({ scale: Math.round(scale) })}
              />
              <NumberField
                label={t("uTableWiz.bc.barHeight")}
                value={cell.barcode?.bar_height ?? 60}
                min={8}
                max={1000}
                step={2}
                decimals={0}
                testId="table-wizard-bc-height"
                onCommit={(bar_height) => updateBarcode({ bar_height: Math.round(bar_height) })}
              />
            </div>
          )}

          <ToggleSwitch
            label={t("uTableWiz.bc.includeText")}
            checked={Boolean(cell.barcode?.include_text)}
            testId="table-wizard-bc-include-text"
            onChange={(include_text) => updateBarcode({ include_text })}
          />
        </div>
      )}

      {kind === "image" && (
        <div className={styles.stack}>
          <input
            ref={fileInputRef}
            type="file"
            accept="image/png,image/jpeg,image/webp"
            hidden
            data-testid="table-wizard-img-file"
            onChange={(e) => {
              void handleImageFileChange(e);
            }}
          />
          <div className={styles.imageRow}>
            <div className={styles.imageThumb}>
              {cell.image?.inline_source ? (
                <img src={cell.image.inline_source} alt="" className={styles.imageThumbImg} />
              ) : (
                <span className={styles.mutedText}>
                  {cell.image?.asset_id ? cell.image.asset_id : t("uTableWiz.img.empty")}
                </span>
              )}
            </div>
            <div className={styles.imageActions}>
              <button
                type="button"
                className={styles.smallBtn}
                data-testid="table-wizard-img-pick"
                onClick={() => fileInputRef.current?.click()}
              >
                {t("uTableWiz.img.pick")}
              </button>
              <button
                type="button"
                className={styles.smallBtn}
                disabled={!cell.image?.asset_id && !cell.image?.inline_source}
                data-testid="table-wizard-img-clear"
                onClick={() => updateImage({ asset_id: null, inline_source: null })}
              >
                {t("uTableWiz.img.clear")}
              </button>
            </div>
          </div>

          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-fit`}>
              {t("uTableWiz.img.fit")}
            </label>
            <select
              id={`${uid}-fit`}
              className={styles.select}
              value={cell.image?.fit ?? "contain"}
              data-testid="table-wizard-img-fit"
              onChange={(e) => updateImage({ fit: e.target.value as ImageFitMode })}
            >
              {IMAGE_FITS.map((fit) => (
                <option key={fit} value={fit}>
                  {t(`uTableWiz.img.fit.${fit}`)}
                </option>
              ))}
            </select>
          </div>

          <ToggleSwitch
            label={t("uTableWiz.img.flipX")}
            checked={Boolean(cell.image?.flip_x)}
            testId="table-wizard-img-flip-x"
            onChange={(flip_x) => updateImage({ flip_x })}
          />
          <ToggleSwitch
            label={t("uTableWiz.img.flipY")}
            checked={Boolean(cell.image?.flip_y)}
            testId="table-wizard-img-flip-y"
            onChange={(flip_y) => updateImage({ flip_y })}
          />
          <ToggleSwitch
            label={t("uTableWiz.img.transparentBg")}
            checked={Boolean(cell.image?.transparent_bg)}
            testId="table-wizard-img-transparent"
            onChange={(transparent_bg) => updateImage({ transparent_bg })}
          />
        </div>
      )}

      {kind === "datetime" && cell.datetime && (
        <div className={styles.stack}>
          {dtResolved && (
            <div className={styles.dtPreview} data-testid="table-wizard-dt-preview">
              <span className={styles.dtPreviewLabel}>{t("uTableWiz.dt.preview")}</span>
              <span className={styles.dtPreviewValue}>{dtResolved.text}</span>
            </div>
          )}

          <div className={styles.grid2}>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-dt-preset`}>
                {t("uTableWiz.dt.formatPreset")}
              </label>
              <select
                id={`${uid}-dt-preset`}
                className={styles.select}
                value={dtMatchedPreset ? cell.datetime.dt_format : "__custom__"}
                data-testid="table-wizard-dt-preset"
                onChange={(e) => {
                  if (e.target.value !== "__custom__") {
                    updateDateTime({ dt_format: e.target.value });
                  }
                }}
              >
                {DATETIME_FORMATS.map((fmt) => (
                  <option key={fmt.pattern} value={fmt.pattern}>
                    {fmt.label}
                  </option>
                ))}
                <option value="__custom__">{t("uTableWiz.dt.formatCustom")}</option>
              </select>
            </div>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-dt-mode`}>
                {t("uTableWiz.dt.updateMode")}
              </label>
              <select
                id={`${uid}-dt-mode`}
                className={styles.select}
                value={cell.datetime.dt_update_mode}
                data-testid="table-wizard-dt-mode"
                onChange={(e) => {
                  const nextMode = e.target.value as UnifiedDateTimeUpdateMode;
                  updateDateTime({
                    dt_update_mode: nextMode,
                    ...(nextMode !== "at_print" && !cell.datetime?.dt_fixed_value
                      ? { dt_fixed_value: toLocalIsoString(new Date()) }
                      : {}),
                  });
                }}
              >
                {dtModes.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.label}
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-dt-fmt`}>
              {t("uTableWiz.dt.format")}
            </label>
            <input
              id={`${uid}-dt-fmt`}
              type="text"
              className={styles.input}
              maxLength={120}
              value={cell.datetime.dt_format}
              data-testid="table-wizard-dt-format"
              onChange={(e) => updateDateTime({ dt_format: e.target.value })}
            />
          </div>

          {cell.datetime.dt_update_mode !== "at_print" && (
            <div className={styles.dtFixedRow}>
              <div className={styles.field}>
                <label className={styles.fieldLabel} htmlFor={`${uid}-dt-fixed`}>
                  {t("uTableWiz.dt.fixedValue")}
                </label>
                <input
                  id={`${uid}-dt-fixed`}
                  type="datetime-local"
                  step={1}
                  className={styles.input}
                  value={cell.datetime.dt_fixed_value.slice(0, 19)}
                  data-testid="table-wizard-dt-fixed"
                  onChange={(e) => {
                    const raw = e.target.value;
                    if (!raw) return;
                    updateDateTime({ dt_fixed_value: raw.length === 16 ? `${raw}:00` : raw });
                  }}
                />
              </div>
              <button
                type="button"
                className={styles.smallBtn}
                data-testid="table-wizard-dt-refresh"
                onClick={() => updateDateTime({ dt_fixed_value: toLocalIsoString(new Date()) })}
              >
                {t("uTableWiz.dt.refreshNow")}
              </button>
            </div>
          )}

          <ToggleSwitch
            label={t("uTableWiz.dt.halfWidth")}
            checked={cell.datetime.dt_half_width}
            testId="table-wizard-dt-half-width"
            onChange={(dt_half_width) => updateDateTime({ dt_half_width })}
          />

          <details className={styles.fold}>
            <summary className={styles.foldSummary}>{t("uTableWiz.dt.offsetHeading")}</summary>
            <div className={styles.grid3}>
              {DATETIME_OFFSET_UNITS.map((unit) => {
                const key = unit.id as UnifiedDateTimeOffsetUnit;
                return (
                  <NumberField
                    key={unit.id}
                    label={unit.label}
                    value={cell.datetime?.dt_offset[key] ?? 0}
                    min={-9999}
                    max={9999}
                    step={1}
                    decimals={0}
                    testId={`table-wizard-dt-offset-${unit.id}`}
                    onCommit={(val) =>
                      updateDateTime({
                        dt_offset: {
                          ...(cell.datetime?.dt_offset ?? createDefaultDateTimeOffset()),
                          [key]: Math.trunc(val),
                        },
                      })
                    }
                  />
                );
              })}
            </div>
          </details>
        </div>
      )}
    </div>
  );
}
