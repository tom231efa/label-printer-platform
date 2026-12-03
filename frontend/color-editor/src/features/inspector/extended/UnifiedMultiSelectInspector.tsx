import { useMemo, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  type BarcodeSymbologyLike,
  isEffectivelyLocked,
  type UnifiedObject,
} from "../../../model/index.ts";
import type { LengthUnit } from "../../../shared-mono/editor-page.ts";
import {
  type AlignmentTarget,
  getAllBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  selectUnifiedCanvas,
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { IconButton, ToggleSwitch } from "../../../ui/index.ts";
import {
  type CoreFontActions,
  type CoreFontOption,
  CoreIcon,
  InspectorSection,
  coreInspectorStyles as styles,
} from "../core/index.ts";
import { translateUnifiedStoreError } from "./extended-types.ts";
import { buildFitToPrintAreaUpdates, countRigidSelectionUnits } from "./group-transform-helpers.ts";
import { MultiSelectStyleSection } from "./MultiSelectStyleSection.tsx";
import { GROUP_MULTI_ALIGN_BUTTONS, GROUP_MULTI_ORDER_BUTTONS } from "./UnifiedGroupInspector.tsx";

const OUTLINED_ICON_PROPS = { variant: "outlined" as const, className: styles.outlinedIconBtn };

export interface UnifiedMultiSelectInspectorProps {
  readonly store: UnifiedEditorStoreApi;
  readonly objects: readonly UnifiedObject[];
  readonly selectedGroupIds?: readonly string[];
  readonly unit?: LengthUnit;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  readonly customFonts?: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly onError?: (message: string) => void;
}

export function UnifiedMultiSelectInspector({
  store,
  objects,
  selectedGroupIds = [],
  unit = "mm",
  headDpi,
  feedDpi,
  barcodeTypes,
  customFonts,
  fontActions,
  onError,
}: UnifiedMultiSelectInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const [alignTarget, setAlignTarget] = useState<AlignmentTarget>("selection");

  const ids = useMemo(() => objects.map((o) => o.id), [objects]);
  const unlockedObjects = useMemo(
    () => objects.filter((o) => !isEffectivelyLocked(doc, o)),
    [doc, objects],
  );
  const rigidUnits = useMemo(() => countRigidSelectionUnits(doc, objects), [doc, objects]);
  const canDistribute = rigidUnits >= 3 && unlockedObjects.length >= 3;
  const allLocked = objects.length > 0 && objects.every((o) => o.locked);
  const allVisible = objects.length > 0 && objects.every((o) => o.visible);
  const hasBarcode = objects.some((o) => o.type === "barcode");
  const canUngroup = selectedGroupIds.length > 0 || objects.some((o) => o.parent_id !== null);
  const groupSourceIds = selectedGroupIds.length > 0 ? selectedGroupIds : ids;

  const linkableObjects = useMemo(
    () => objects.filter((o) => o.type === "text" || o.type === "barcode"),
    [objects],
  );
  const linkedObjects = useMemo(() => objects.filter((o) => Boolean(o.link_id)), [objects]);
  const showLinkSection = linkableObjects.length >= 2 || linkedObjects.length > 0;
  const displayCount = selectedGroupIds.length > 1 ? selectedGroupIds.length : ids.length;

  const handleFitPrintArea = () => {
    const state = store.getState();
    const ctx = state.textMeasureContext;
    const media = state.editingMediaContext;
    const layout = resolveEffectiveDocumentLayout(doc, {
      capabilities: media?.capabilities ?? null,
      profile: media?.profile ?? null,
      row: ctx?.row ?? {},
      sequence: ctx?.sequence ?? doc.sequence,
      index: ctx?.index ?? 0,
      ...(ctx?.now ? { now: ctx.now } : {}),
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: doc.canvas.dpi,
    });
    const effectiveObjectsById = new Map<string, UnifiedObject>();
    for (const [id, entry] of layout.objectsById) {
      effectiveObjectsById.set(id, entry.effectiveObject);
    }
    const updates = buildFitToPrintAreaUpdates(
      unlockedObjects,
      canvas,
      {
        headDpi,
        feedDpi,
        barcodeTypes,
      },
      effectiveObjectsById,
    );
    if (updates.length === 0) return;
    const res = state.updateObjects(updates);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  return (
    <div className={styles.panel} data-testid="inspector-extended-multi">
      <div className={styles.header}>
        <h3 className={styles.title} data-testid="ext-multi-title">
          {t("inspector.multi.header", { count: displayCount })}
        </h3>
      </div>

      <InspectorSection title={t("inspector.group.title")} first testId="ext-multi-group-actions">
        <div className={styles.btnRow}>
          <button
            type="button"
            className={styles.actionBtn}
            disabled={groupSourceIds.length === 0}
            data-testid="ext-multi-group-btn"
            onClick={() => {
              const res = store.getState().createGroup(groupSourceIds);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          >
            <CoreIcon name="group" size={14} />
            <span>{t("inspector.multi.group")}</span>
          </button>
          {canUngroup && (
            <button
              type="button"
              className={styles.actionBtn}
              data-testid="ext-multi-ungroup-btn"
              onClick={() => {
                const res = store.getState().ungroupSelection();
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            >
              <CoreIcon name="ungroup" size={14} />
              <span>{t("inspector.multi.ungroup")}</span>
            </button>
          )}
        </div>
      </InspectorSection>

      <MultiSelectStyleSection
        store={store}
        objects={objects}
        unlockedObjects={unlockedObjects}
        colorMode={doc.color_mode}
        unit={unit}
        customFonts={customFonts}
        fontActions={fontActions}
        onError={onError}
      />

      <InspectorSection title={t("inspector.multi.align")} testId="ext-multi-align-section">
        <fieldset className={styles.segGroup} aria-label={t("inspector.multi.alignTarget")}>
          {(
            [
              ["selection", "inspector.multi.targetSelection"],
              ["safe_area", "inspector.multi.targetSafeArea"],
              ["canvas", "inspector.multi.targetCanvas"],
            ] as const
          ).map(([target, labelKey]) => (
            <button
              key={target}
              type="button"
              className={styles.segBtn}
              aria-pressed={alignTarget === target}
              data-testid={`ext-multi-target-${target}`}
              onClick={() => setAlignTarget(target)}
            >
              {t(labelKey)}
            </button>
          ))}
        </fieldset>

        <div className={styles.btnRow}>
          {GROUP_MULTI_ALIGN_BUTTONS.map((btn) => (
            <IconButton
              key={btn.kind}
              icon={btn.icon}
              label={t(btn.labelKey)}
              {...OUTLINED_ICON_PROPS}
              disabled={unlockedObjects.length === 0}
              data-testid={`ext-multi-align-${btn.kind}`}
              onClick={() => {
                const res = store.getState().alignObjects(ids, btn.kind, alignTarget);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          ))}
          <IconButton
            icon="distributeH"
            label={t("ribbon.distribute.horizontal")}
            {...OUTLINED_ICON_PROPS}
            disabled={!canDistribute}
            data-testid="ext-multi-dist-h"
            onClick={() => {
              const res = store.getState().distributeObjects(ids, "horizontal");
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
          <IconButton
            icon="distributeV"
            label={t("ribbon.distribute.vertical")}
            {...OUTLINED_ICON_PROPS}
            disabled={!canDistribute}
            data-testid="ext-multi-dist-v"
            onClick={() => {
              const res = store.getState().distributeObjects(ids, "vertical");
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
        </div>
      </InspectorSection>

      <InspectorSection title={t("inspector.multi.equalSize")} testId="ext-multi-size-section">
        <div className={styles.btnRow}>
          <button
            type="button"
            className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
            disabled={unlockedObjects.length < 2}
            data-testid="ext-multi-equal-w"
            onClick={() => {
              const res = store.getState().equalizeObjectSizes(ids, "width");
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          >
            <CoreIcon name="equalWidth" size={13} />
            <span>{t("inspector.multi.equalWidth")}</span>
          </button>
          <button
            type="button"
            className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
            disabled={unlockedObjects.length < 2}
            data-testid="ext-multi-equal-h"
            onClick={() => {
              const res = store.getState().equalizeObjectSizes(ids, "height");
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          >
            <CoreIcon name="equalHeight" size={13} />
            <span>{t("inspector.multi.equalHeight")}</span>
          </button>
          <button
            type="button"
            className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
            disabled={unlockedObjects.length === 0}
            data-testid="ext-multi-fit-area"
            onClick={handleFitPrintArea}
          >
            <CoreIcon name="fitArea" size={13} />
            <span>{t("inspector.multi.fitPrintArea")}</span>
          </button>
        </div>
      </InspectorSection>

      <InspectorSection title={t("inspector.multi.transform")} testId="ext-multi-transform">
        <div className={styles.btnRow}>
          <IconButton
            icon="rotateLeft"
            label={t("inspector.common.rotateLeft")}
            {...OUTLINED_ICON_PROPS}
            disabled={unlockedObjects.length === 0}
            data-testid="ext-multi-rotate-left"
            onClick={() => {
              const res = store.getState().rotateObjects(ids, -90);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
          <IconButton
            icon="rotateRight"
            label={t("inspector.common.rotateRight")}
            {...OUTLINED_ICON_PROPS}
            disabled={unlockedObjects.length === 0}
            data-testid="ext-multi-rotate-right"
            onClick={() => {
              const res = store.getState().rotateObjects(ids, 90);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
          {!hasBarcode && (
            <>
              <IconButton
                icon="flipH"
                label={t("inspector.common.flipX")}
                {...OUTLINED_ICON_PROPS}
                disabled={unlockedObjects.length === 0}
                data-testid="ext-multi-flip-x"
                onClick={() => {
                  const res = store.getState().flipObjects(ids, "x");
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
              />
              <IconButton
                icon="flipV"
                label={t("inspector.common.flipY")}
                {...OUTLINED_ICON_PROPS}
                disabled={unlockedObjects.length === 0}
                data-testid="ext-multi-flip-y"
                onClick={() => {
                  const res = store.getState().flipObjects(ids, "y");
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
              />
            </>
          )}
          {GROUP_MULTI_ORDER_BUTTONS.map((btn) => (
            <IconButton
              key={btn.dir}
              icon={btn.icon}
              label={t(btn.labelKey)}
              {...OUTLINED_ICON_PROPS}
              data-testid={`ext-multi-order-${btn.dir}`}
              onClick={() => {
                const res = store.getState().reorderObjects(ids, btn.dir);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          ))}
          <IconButton
            icon="duplicate"
            label={t("ribbon.duplicate")}
            {...OUTLINED_ICON_PROPS}
            data-testid="ext-multi-duplicate"
            onClick={() => {
              const res = store.getState().duplicateObjects(ids);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
          <IconButton
            icon="trash"
            label={t("ribbon.delete")}
            variant="danger"
            className={styles.outlinedDangerBtn}
            disabled={unlockedObjects.length === 0}
            data-testid="ext-multi-delete"
            onClick={() => {
              const res = store.getState().removeObjects(ids);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
        </div>
      </InspectorSection>

      <InspectorSection title={t("inspector.multi.batchState")} testId="ext-multi-batch-state">
        <ToggleSwitch
          label={t("inspector.multi.visibleAll")}
          checked={allVisible}
          testId="ext-multi-toggle-visible"
          onChange={(visible) => {
            const res = store.getState().setObjectsVisible(ids, visible);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
        <ToggleSwitch
          label={t("inspector.multi.lockAllToggle")}
          checked={allLocked}
          testId="ext-multi-toggle-locked"
          onChange={(locked) => {
            const res = store.getState().setObjectsLocked(ids, locked);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
      </InspectorSection>

      {showLinkSection && (
        <InspectorSection title={t("inspector.multi.linkSection")} testId="ext-multi-link-section">
          <div className={styles.btnRow}>
            {linkableObjects.length >= 2 && (
              <button
                type="button"
                className={styles.actionBtn}
                data-testid="ext-multi-link-btn"
                onClick={() => {
                  const res = store.getState().linkObjects(linkableObjects.map((o) => o.id));
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
              >
                <CoreIcon name="link" size={14} />
                <span>{t("inspector.ext.link")}</span>
              </button>
            )}
            {linkedObjects.length > 0 && (
              <button
                type="button"
                className={styles.actionBtn}
                data-testid="ext-multi-unlink-btn"
                onClick={() => {
                  const res = store.getState().unlinkObjects(linkedObjects.map((o) => o.id));
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
              >
                <CoreIcon name="unlink" size={14} />
                <span>{t("inspector.ext.unlink")}</span>
              </button>
            )}
          </div>
        </InspectorSection>
      )}
    </div>
  );
}
