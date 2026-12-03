import { useEffect, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  type BarcodeSymbologyLike,
  getModeCapabilities,
  isEffectivelyLocked,
  normalizeBarcodeRotation90,
  solveBarcodeFitToBox,
  solveBarcodeResize,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedObject,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import { resolveDateTimeText } from "../../../shared-mono/editor-datetime.ts";
import {
  fitTextFontSizeForBox,
  type MeasureCharFn,
} from "../../../shared-mono/editor-text-layout.ts";
import type { MonoObject } from "../../../shared-mono/index.ts";
import {
  getBarcodeBitmapMetrics,
  resolveTextResizeModePatch,
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { IconButton, NumberField, SliderField, ToggleSwitch } from "../../../ui/index.ts";
import { CoreIcon } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";
import { type CoreLengthUnit, translateUnifiedStoreError } from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { UnifiedLengthField } from "./UnifiedLengthField.tsx";

export interface UnifiedLockedBannerObjectProps {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedObject;
  readonly onError?: (message: string) => void;
  readonly testId?: string;
}

export interface UnifiedLockedBannerCustomProps {
  readonly locked: boolean;
  readonly lockedByAncestor?: boolean;
  readonly onUnlock?: () => void;
  readonly testId?: string;
}

export type UnifiedLockedBannerProps =
  | UnifiedLockedBannerObjectProps
  | UnifiedLockedBannerCustomProps;

function LockedBannerView({
  lockedByGroup,
  onUnlock,
  testId = "unified-inspector-locked-bar",
}: {
  readonly lockedByGroup: boolean;
  readonly onUnlock?: () => void;
  readonly testId?: string;
}) {
  return (
    <div className={styles.lockedBar} data-testid={testId}>
      <span>{lockedByGroup ? t("uInsp.lockedByGroup") : t("inspector.common.lockedNotice")}</span>
      {!lockedByGroup && onUnlock && (
        <button
          type="button"
          className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
          data-testid="unified-inspector-unlock"
          onClick={onUnlock}
        >
          {t("inspector.common.unlock")}
        </button>
      )}
    </div>
  );
}

function ObjectLockedBanner({ store, object, onError, testId }: UnifiedLockedBannerObjectProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const effectivelyLocked = isEffectivelyLocked(doc, object);
  if (!effectivelyLocked) return null;
  const lockedByGroup = !object.locked;
  return (
    <LockedBannerView
      lockedByGroup={lockedByGroup}
      testId={testId}
      onUnlock={() => {
        const res = store.getState().setObjectsLocked([object.id], false);
        if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
      }}
    />
  );
}

/**
 * Shows a compact lock banner when an object, group, table, or any ancestor group is locked.
 * Supports both store-bound single-object mode and explicit custom lock mode (used by table/group).
 */
export function UnifiedLockedBanner(props: UnifiedLockedBannerProps) {
  if ("object" in props) {
    return <ObjectLockedBanner {...props} />;
  }
  if (!props.locked) return null;
  return (
    <LockedBannerView
      lockedByGroup={Boolean(props.lockedByAncestor)}
      onUnlock={props.onUnlock}
      testId={props.testId}
    />
  );
}

function makeCharMeasurer(object: UnifiedTextObject | UnifiedDateTimeObject): MeasureCharFn {
  let ctx: CanvasRenderingContext2D | null = null;
  if (typeof document !== "undefined") {
    try {
      const canvas = document.createElement("canvas");
      ctx = canvas.getContext("2d");
    } catch {
      ctx = null;
    }
  }
  const weight = object.bold ? "700" : "400";
  const style = object.italic ? "italic" : "normal";
  const family = object.font_family || "sans-serif";
  return (ch: string, fontPx: number): number => {
    if (ctx) {
      ctx.font = `${style} ${weight} ${String(fontPx)}px ${family}`;
      const w = ctx.measureText(ch).width;
      if (Number.isFinite(w) && w > 0) return w;
    }
    return ch.charCodeAt(0) > 255 ? fontPx : fontPx * 0.6;
  };
}

export interface UnifiedCommonTransformSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedObject;
  readonly colorMode: UnifiedColorMode;
  readonly unit?: CoreLengthUnit;
  readonly allowFlip?: boolean;
  readonly showEditLock?: boolean;
  readonly showFitPrintArea?: boolean;
  readonly rotationStep?: number;
  readonly testIdPrefix?: string;
  readonly referenceNow?: Date;
  readonly previewRow?: Readonly<Record<string, unknown>>;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly onFitToPrintArea?: (objectId: string) => void;
  readonly onNotice?: (message: string) => void;
  readonly onError?: (message: string) => void;
}

/**
 * Shared transform (X/Y/W/H/rotation/flip/full-color opacity) and object meta
 * (name/visible/locked/edit_locked/link) section for all single-object inspectors.
 */
export function UnifiedCommonTransformSection({
  store,
  object,
  colorMode,
  unit = "mm",
  allowFlip,
  showEditLock,
  showFitPrintArea = true,
  rotationStep = 5,
  testIdPrefix = "unified",
  referenceNow,
  previewRow,
  barcodeTypes,
  headDpi,
  feedDpi,
  onFitToPrintArea,
  onNotice,
  onError,
}: UnifiedCommonTransformSectionProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const locked = isEffectivelyLocked(doc, object);
  const ownerTable = object.table_group
    ? doc.table_groups.find((tg) => tg.id === object.table_group)
    : undefined;
  const sizeLockedByTable = Boolean(ownerTable?.lock_table_size || ownerTable?.lock_cell_size);
  const caps = getModeCapabilities(colorMode);
  const [nameDraft, setNameDraft] = useState(object.name);

  useEffect(() => {
    setNameDraft(object.name);
  }, [object.name]);

  const canFlip = allowFlip ?? object.type !== "barcode";
  const canEditLock =
    showEditLock ??
    (object.type === "text" || object.type === "datetime" || object.type === "barcode");
  const linkedPeers = object.link_id
    ? Math.max(0, doc.objects.filter((o) => o.link_id === object.link_id).length - 1)
    : 0;

  const patch = (next: Record<string, unknown>, allowLocked = false) => {
    const res = store
      .getState()
      .updateObject(object.id, next, allowLocked ? { allowLocked } : undefined);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const commitName = () => {
    const trimmed = nameDraft.trim();
    if (trimmed === object.name) return;
    const res = store.getState().renameObject(object.id, trimmed);
    if (!res.ok) {
      setNameDraft(object.name);
      onError?.(translateUnifiedStoreError(res.code));
    }
  };

  const handleFitToPrintArea = () => {
    if (locked || sizeLockedByTable) return;
    if (onFitToPrintArea) {
      onFitToPrintArea(object.id);
      return;
    }
    const { canvas } = doc;
    const innerW = canvas.width_mm - canvas.margins_mm.left - canvas.margins_mm.right;
    const innerH = canvas.height_mm - canvas.margins_mm.top - canvas.margins_mm.bottom;
    const box =
      innerW > 0 && innerH > 0
        ? { x: canvas.margins_mm.left, y: canvas.margins_mm.top, w: innerW, h: innerH }
        : { x: 0, y: 0, w: canvas.width_mm, h: canvas.height_mm };
    if (object.type === "barcode" && !object.table_group) {
      const metrics = getBarcodeBitmapMetrics(object.id);
      const effectiveHeadDpi = headDpi ?? metrics?.headDpi ?? Math.max(72, canvas.dpi || 360);
      const effectiveFeedDpi = feedDpi ?? metrics?.feedDpi ?? effectiveHeadDpi;
      const solved = solveBarcodeFitToBox(
        object,
        metrics,
        { x_mm: box.x, y_mm: box.y, width_mm: box.w, height_mm: box.h },
        {
          canvas,
          headDpi: effectiveHeadDpi,
          feedDpi: effectiveFeedDpi,
          barcodeTypes,
        },
      );
      patch({ ...solved });
      return;
    }
    const nextPatch: Record<string, unknown> = {
      x_mm: Number(box.x.toFixed(2)),
      y_mm: Number(box.y.toFixed(2)),
      width_mm: Number(Math.max(0.5, box.w).toFixed(2)),
      height_mm: Number(Math.max(0.5, box.h).toFixed(2)),
    };
    if (object.type === "text" || object.type === "datetime") {
      const rawText =
        object.type === "datetime"
          ? resolveDateTimeText(
              {
                dt_format: object.dt_format,
                dt_update_mode: object.dt_update_mode,
                dt_fixed_value: object.dt_fixed_value,
                dt_offset: object.dt_offset,
                dt_offset_field: object.dt_offset_field,
                dt_offset_field_unit: object.dt_offset_field_unit,
                dt_offset_field_sign: object.dt_offset_field_sign,
                dt_half_width: object.dt_half_width,
              },
              { now: referenceNow ?? new Date(), row: previewRow ?? {}, strict: false },
            ).text || object.dt_format
          : object.content || "Abc";
      const monoLike: Partial<MonoObject> = {
        type: object.type,
        text_scale_x: object.text_scale_x,
        text_scale_y: object.text_scale_y,
        line_height: object.line_height,
        vertical: object.vertical,
        letter_spacing_mm: object.letter_spacing_mm,
        text_effect: object.mono_effect,
        shadow: object.mono_shadow,
        shadow_x_mm: object.mono_shadow_x_mm,
        shadow_y_mm: object.mono_shadow_y_mm,
        outline_width_mm: object.outline_width_mm,
        drag_box: object.drag_box ?? undefined,
        thousand_sep: object.type === "text" ? object.thousand_sep : false,
      };
      const scale = Math.max(1, canvas.dpi) / 25.4;
      const fitted = fitTextFontSizeForBox(
        makeCharMeasurer(object),
        monoLike,
        rawText,
        box.w,
        box.h,
        scale,
      );
      if (Number.isFinite(fitted) && fitted > 0) {
        nextPatch.font_size_mm = Math.floor(Math.max(0.5, Math.min(200, fitted)) * 100) / 100;
      }
    }
    patch(nextPatch);
  };

  return (
    <>
      <InspectorSection
        title={t("inspector.common.positionSize")}
        collapsible
        defaultOpen
        testId={`${testIdPrefix}-common-transform`}
      >
        <div className={styles.grid2}>
          <UnifiedLengthField
            label={t("inspector.common.x")}
            valueMm={object.x_mm}
            unit={unit}
            minMm={-10000}
            maxMm={10000}
            disabled={locked}
            testId={`${testIdPrefix}-pos-x`}
            onCommitMm={(x_mm) => patch({ x_mm })}
          />
          <UnifiedLengthField
            label={t("inspector.common.y")}
            valueMm={object.y_mm}
            unit={unit}
            minMm={-10000}
            maxMm={10000}
            disabled={locked}
            testId={`${testIdPrefix}-pos-y`}
            onCommitMm={(y_mm) => patch({ y_mm })}
          />
          <UnifiedLengthField
            label={t("inspector.common.width")}
            valueMm={object.width_mm}
            unit={unit}
            minMm={0.5}
            maxMm={10000}
            disabled={locked}
            testId={`${testIdPrefix}-size-w`}
            onCommitMm={(width_mm) => {
              const clamped = Math.max(0.5, width_mm);
              if (object.type === "barcode" && !object.table_group) {
                const metrics = getBarcodeBitmapMetrics(object.id);
                const effectiveHeadDpi =
                  headDpi ?? metrics?.headDpi ?? Math.max(72, doc.canvas.dpi || 360);
                const effectiveFeedDpi = feedDpi ?? metrics?.feedDpi ?? effectiveHeadDpi;
                const solved = solveBarcodeResize(
                  object,
                  metrics,
                  {
                    widthMm: clamped,
                    heightMm: object.height_mm,
                    changeWidth: true,
                    changeHeight: false,
                    anchor: "top-left",
                  },
                  {
                    canvas: doc.canvas,
                    headDpi: effectiveHeadDpi,
                    feedDpi: effectiveFeedDpi,
                    barcodeTypes,
                  },
                );
                patch({ ...solved });
                return;
              }
              if (object.type === "text" || object.type === "datetime") {
                const modePatch = resolveTextResizeModePatch(object, {
                  widthChanged: Math.abs(clamped - object.width_mm) >= 0.005,
                  heightChanged: false,
                });
                patch({ width_mm: clamped, ...modePatch });
                return;
              }
              patch({ width_mm: clamped });
            }}
          />
          <UnifiedLengthField
            label={t("inspector.common.height")}
            valueMm={object.height_mm}
            unit={unit}
            minMm={0.5}
            maxMm={10000}
            disabled={locked}
            testId={`${testIdPrefix}-size-h`}
            onCommitMm={(height_mm) => {
              const clamped = Math.max(0.5, height_mm);
              if (object.type === "barcode" && !object.table_group) {
                const metrics = getBarcodeBitmapMetrics(object.id);
                const effectiveHeadDpi =
                  headDpi ?? metrics?.headDpi ?? Math.max(72, doc.canvas.dpi || 360);
                const effectiveFeedDpi = feedDpi ?? metrics?.feedDpi ?? effectiveHeadDpi;
                const solved = solveBarcodeResize(
                  object,
                  metrics,
                  {
                    widthMm: object.width_mm,
                    heightMm: clamped,
                    changeWidth: false,
                    changeHeight: true,
                    anchor: "top-left",
                  },
                  {
                    canvas: doc.canvas,
                    headDpi: effectiveHeadDpi,
                    feedDpi: effectiveFeedDpi,
                    barcodeTypes,
                  },
                );
                patch({ ...solved });
                return;
              }
              if (object.type === "text" || object.type === "datetime") {
                const modePatch = resolveTextResizeModePatch(object, {
                  widthChanged: false,
                  heightChanged: Math.abs(clamped - object.height_mm) >= 0.005,
                });
                patch({ height_mm: clamped, ...modePatch });
                return;
              }
              patch({ height_mm: clamped });
            }}
          />
        </div>

        {showFitPrintArea && (
          <div className={styles.btnRow}>
            <button
              type="button"
              className={styles.actionBtn}
              disabled={locked || sizeLockedByTable}
              data-testid={`${testIdPrefix}-fit-print-area`}
              onClick={handleFitToPrintArea}
            >
              {t("uInsp.common.fitPrintArea")}
            </button>
          </div>
        )}

        <div className={styles.row}>
          <div className={styles.grow}>
            <NumberField
              label={t("inspector.common.rotation")}
              value={object.rotation_deg}
              min={-360}
              max={360}
              step={rotationStep}
              decimals={0}
              unit="°"
              disabled={locked}
              testId={`${testIdPrefix}-rotation`}
              onCommit={(rotation_deg) => {
                if (object.type === "barcode") {
                  const snapped = normalizeBarcodeRotation90(rotation_deg);
                  const modDiff = Math.abs(((((rotation_deg - snapped) % 360) + 540) % 360) - 180);
                  if (modDiff > 1e-3) {
                    onNotice?.(t("unified.canvas.barcodeRotationSnapped"));
                  }
                  const delta = snapped - object.rotation_deg;
                  if (Math.abs(delta) > 1e-4) {
                    const res = store.getState().rotateObjects([object.id], delta);
                    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                  }
                  return;
                }
                const delta = rotation_deg - object.rotation_deg;
                if (Math.abs(delta) > 1e-4) {
                  const res = store.getState().rotateObjects([object.id], delta);
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }
              }}
            />
          </div>
          <div className={styles.btnRow} style={{ paddingTop: 18 }}>
            <IconButton
              icon="rotateLeft"
              label={t("inspector.common.rotateLeft")}
              variant="outlined"
              className={styles.outlinedIconBtn}
              disabled={locked}
              data-testid={`${testIdPrefix}-rotate-left`}
              onClick={() => {
                const res = store.getState().rotateObjects([object.id], -90);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
            <IconButton
              icon="rotateRight"
              label={t("inspector.common.rotateRight")}
              variant="outlined"
              className={styles.outlinedIconBtn}
              disabled={locked}
              data-testid={`${testIdPrefix}-rotate-right`}
              onClick={() => {
                const res = store.getState().rotateObjects([object.id], 90);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          </div>
        </div>

        {canFlip && (
          <div className={styles.row}>
            <span className={styles.inlineLabel}>{t("inspector.common.flip")}</span>
            <div className={styles.btnRow}>
              <IconButton
                icon="flipH"
                label={t("inspector.common.flipX")}
                variant="outlined"
                className={styles.outlinedIconBtn}
                active={object.flip_x}
                disabled={locked}
                data-testid={`${testIdPrefix}-flip-x`}
                onClick={() => {
                  const res = store.getState().flipObjects([object.id], "x");
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
              />
              <IconButton
                icon="flipV"
                label={t("inspector.common.flipY")}
                variant="outlined"
                className={styles.outlinedIconBtn}
                active={object.flip_y}
                disabled={locked}
                data-testid={`${testIdPrefix}-flip-y`}
                onClick={() => {
                  const res = store.getState().flipObjects([object.id], "y");
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
              />
            </div>
          </div>
        )}

        {caps.supportsOpacity && (
          <SliderField
            label={t("inspector.common.opacity")}
            value={Math.round(object.opacity * 100)}
            min={0}
            max={100}
            step={5}
            disabled={locked}
            formatValue={(v) => `${String(v)}%`}
            testId={`${testIdPrefix}-opacity`}
            onChangeStart={() => {
              store.getState().beginTransaction("unified-opacity");
            }}
            onChange={(pct) => patch({ opacity: pct / 100 })}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
        )}
      </InspectorSection>

      <InspectorSection
        title={t("uInsp.section.more")}
        collapsible
        defaultOpen={Boolean(object.edit_locked || object.link_id)}
        testId={`${testIdPrefix}-common-meta`}
      >
        <div>
          <label className={styles.fieldLabel} htmlFor={`u-obj-name-${object.id}`}>
            {t("uInsp.common.name")}
          </label>
          <input
            id={`u-obj-name-${object.id}`}
            type="text"
            className={styles.input}
            maxLength={100}
            placeholder={t("uInsp.common.namePlaceholder")}
            value={nameDraft}
            data-testid={`${testIdPrefix}-obj-name`}
            onChange={(e) => setNameDraft(e.target.value)}
            onBlur={commitName}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              else if (e.key === "Escape") {
                setNameDraft(object.name);
                e.currentTarget.blur();
              }
            }}
          />
        </div>

        <ToggleSwitch
          label={t("uInsp.common.visible")}
          checked={object.visible}
          testId={`${testIdPrefix}-obj-visible`}
          onChange={(visible) => {
            const res = store.getState().setObjectsVisible([object.id], visible);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
        <ToggleSwitch
          label={t("uInsp.common.locked")}
          checked={object.locked}
          testId={`${testIdPrefix}-obj-locked`}
          onChange={(nextLocked) => {
            const res = store.getState().setObjectsLocked([object.id], nextLocked);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
        {canEditLock && (
          <ToggleSwitch
            label={t("uInsp.common.editLocked")}
            checked={Boolean(object.edit_locked)}
            testId={`${testIdPrefix}-obj-edit-locked`}
            onChange={(edit_locked) => patch({ edit_locked }, true)}
          />
        )}

        {object.link_id && (
          <div className={styles.row} data-testid={`${testIdPrefix}-obj-link-row`}>
            <span className={styles.mutedNote}>
              {t("uInsp.common.linkedCount", { count: linkedPeers })}
            </span>
            <button
              type="button"
              className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
              disabled={locked}
              data-testid={`${testIdPrefix}-obj-unlink`}
              onClick={() => {
                const res = store.getState().unlinkObjects([object.id]);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            >
              <CoreIcon name="unlink" size={14} />
              <span>{t("uInsp.common.unlink")}</span>
            </button>
          </div>
        )}
      </InspectorSection>
    </>
  );
}
