import { useEffect, useMemo, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  type BarcodeSymbologyLike,
  type GroupZOrderDirection,
  getGroupObjects,
  isEffectivelyLocked,
  type UnifiedGroupNode,
} from "../../../model/index.ts";
import type { LengthUnit } from "../../../shared-mono/editor-page.ts";
import {
  type AlignmentKind,
  getAllBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
  type ZOrderAction,
} from "../../../store/index.ts";
import { IconButton, type IconName, NumberField, ToggleSwitch } from "../../../ui/index.ts";
import {
  CoreIcon,
  InspectorSection,
  coreInspectorStyles as styles,
  UnifiedLengthField,
  UnifiedLockedBanner,
} from "../core/index.ts";
import { translateUnifiedStoreError } from "./extended-types.ts";
import {
  buildRotateAroundBoundsUpdates,
  buildScaleBoundsUpdates,
  buildTranslateUpdates,
  computeObjectsBounds,
} from "./group-transform-helpers.ts";

export const GROUP_MULTI_ALIGN_BUTTONS: readonly {
  kind: AlignmentKind;
  icon: IconName;
  labelKey: string;
}[] = [
  { kind: "left", icon: "alignObjLeft", labelKey: "ribbon.align.left" },
  { kind: "center_x", icon: "alignObjCenterX", labelKey: "ribbon.align.centerX" },
  { kind: "right", icon: "alignObjRight", labelKey: "ribbon.align.right" },
  { kind: "top", icon: "alignObjTop", labelKey: "ribbon.align.top" },
  { kind: "center_y", icon: "alignObjCenterY", labelKey: "ribbon.align.centerY" },
  { kind: "bottom", icon: "alignObjBottom", labelKey: "ribbon.align.bottom" },
];

export const GROUP_MULTI_ORDER_BUTTONS: readonly {
  dir: GroupZOrderDirection & ZOrderAction;
  icon: IconName;
  labelKey: string;
}[] = [
  { dir: "front", icon: "front", labelKey: "ribbon.order.front" },
  { dir: "forward", icon: "forward", labelKey: "ribbon.order.forward" },
  { dir: "backward", icon: "backward", labelKey: "ribbon.order.backward" },
  { dir: "back", icon: "back", labelKey: "ribbon.order.back" },
];

const OUTLINED_ICON_PROPS = { variant: "outlined" as const, className: styles.outlinedIconBtn };

export interface UnifiedGroupInspectorProps {
  readonly store: UnifiedEditorStoreApi;
  readonly group: UnifiedGroupNode;
  readonly unit?: LengthUnit;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  readonly onNotice?: (message: string) => void;
  readonly onError?: (message: string) => void;
}

export function UnifiedGroupInspector({
  store,
  group,
  unit = "mm",
  headDpi,
  feedDpi,
  barcodeTypes,
  onNotice,
  onError,
}: UnifiedGroupInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const textMeasureContext = useUnifiedEditorStore((s) => s.textMeasureContext, store);
  const editingMediaContext = useUnifiedEditorStore((s) => s.editingMediaContext, store);
  const members = useMemo(() => getGroupObjects(doc, group.id), [doc, group.id]);
  const memberIds = useMemo(() => members.map((m) => m.id), [members]);
  const effectiveObjectsById = useMemo(() => {
    const layout = resolveEffectiveDocumentLayout(doc, {
      capabilities: editingMediaContext?.capabilities ?? null,
      profile: editingMediaContext?.profile ?? null,
      row: textMeasureContext?.row ?? {},
      sequence: textMeasureContext?.sequence ?? doc.sequence,
      index: textMeasureContext?.index ?? 0,
      ...(textMeasureContext?.now ? { now: textMeasureContext.now } : {}),
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: doc.canvas.dpi,
    });
    const map = new Map<string, (typeof doc.objects)[number]>();
    for (const [id, entry] of layout.objectsById) {
      map.set(id, entry.effectiveObject);
    }
    return map;
  }, [doc, editingMediaContext, textMeasureContext]);
  const bounds = useMemo(
    () => computeObjectsBounds(members, effectiveObjectsById),
    [members, effectiveObjectsById],
  );
  const effectivelyLocked = isEffectivelyLocked(doc, group);
  const lockedByAncestor = effectivelyLocked && !group.locked;
  const hasBarcode = members.some((m) => m.type === "barcode");

  const [nameDraft, setNameDraft] = useState(group.name);
  const [editingName, setEditingName] = useState(false);
  const [alignTarget, setAlignTarget] = useState<"safe_area" | "canvas">("safe_area");
  const groupRotationDeg = members[0]?.rotation_deg ?? 0;

  useEffect(() => {
    if (!editingName) setNameDraft(group.name);
  }, [group.name, editingName]);

  const commitName = () => {
    const trimmed = nameDraft.trim();
    if (!trimmed) {
      setNameDraft(group.name);
      return;
    }
    if (trimmed !== group.name) {
      const res = store.getState().renameGroup(group.id, trimmed);
      if (!res.ok) {
        onError?.(translateUnifiedStoreError(res.code));
        setNameDraft(group.name);
      }
    }
  };

  const rotateGroup = (deltaDeg: number) => {
    if (!bounds || deltaDeg === 0) return;
    let effectiveDelta = deltaDeg;
    if (hasBarcode) {
      const snappedDelta = Math.round(deltaDeg / 90) * 90;
      if (Math.abs(deltaDeg - snappedDelta) > 1e-3) {
        onNotice?.(t("unified.canvas.barcodeRotationSnapped"));
      }
      effectiveDelta = snappedDelta;
      if (effectiveDelta === 0) return;
    }
    const updates = buildRotateAroundBoundsUpdates(
      members,
      bounds,
      effectiveDelta,
      effectiveObjectsById,
    );
    const res = store.getState().updateObjects(updates);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  return (
    <div className={styles.panel} data-testid="inspector-extended-group">
      <div className={styles.header}>
        <h3 className={styles.title}>{t("inspector.group.title")}</h3>
        <span className={styles.badge} data-testid="ext-group-member-count">
          {t("inspector.group.members", { count: members.length })}
        </span>
      </div>

      <UnifiedLockedBanner
        locked={effectivelyLocked}
        lockedByAncestor={lockedByAncestor}
        onUnlock={() => {
          const res = store.getState().setGroupLocked(group.id, false);
          if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
        }}
      />

      <InspectorSection title={t("inspector.group.title")} first testId="ext-group-meta">
        <div className={styles.field}>
          <span className={styles.fieldLabel}>{t("inspector.group.name")}</span>
          <input
            type="text"
            className={styles.input}
            aria-label={t("inspector.group.name")}
            data-testid="ext-group-name"
            maxLength={100}
            value={nameDraft}
            onFocus={() => setEditingName(true)}
            onChange={(e) => setNameDraft(e.target.value)}
            onBlur={() => {
              setEditingName(false);
              commitName();
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              else if (e.key === "Escape") {
                setEditingName(false);
                setNameDraft(group.name);
                e.currentTarget.blur();
              }
            }}
          />
        </div>

        <ToggleSwitch
          label={t("inspector.ext.visible")}
          checked={group.visible}
          testId="ext-group-toggle-visible"
          onChange={(visible) => {
            const res = store.getState().setGroupVisible(group.id, visible);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
        <ToggleSwitch
          label={t("inspector.ext.locked")}
          checked={group.locked}
          testId="ext-group-toggle-locked"
          onChange={(locked) => {
            const res = store.getState().setGroupLocked(group.id, locked);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />

        <div className={styles.btnRow}>
          <button
            type="button"
            className={styles.actionBtn}
            disabled={effectivelyLocked}
            data-testid="ext-group-enter-edit"
            onClick={() => {
              const res = store.getState().enterGroupEdit(group.id);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          >
            <CoreIcon name="enterGroup" size={14} />
            <span>{t("inspector.group.enterEdit")}</span>
          </button>
          <button
            type="button"
            className={styles.actionBtn}
            data-testid="ext-group-ungroup"
            onClick={() => {
              const res = store.getState().ungroup(group.id);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          >
            <CoreIcon name="ungroup" size={14} />
            <span>{t("inspector.group.ungroup")}</span>
          </button>
        </div>
      </InspectorSection>

      <InspectorSection title={t("inspector.group.alignCanvas")} testId="ext-group-align">
        <fieldset className={styles.segGroup} aria-label={t("inspector.multi.alignTarget")}>
          <button
            type="button"
            className={styles.segBtn}
            aria-pressed={alignTarget === "safe_area"}
            data-testid="ext-group-align-safe"
            onClick={() => setAlignTarget("safe_area")}
          >
            {t("inspector.multi.targetSafeArea")}
          </button>
          <button
            type="button"
            className={styles.segBtn}
            aria-pressed={alignTarget === "canvas"}
            data-testid="ext-group-align-canvas"
            onClick={() => setAlignTarget("canvas")}
          >
            {t("inspector.multi.targetCanvas")}
          </button>
        </fieldset>
        <div className={styles.btnRow}>
          {GROUP_MULTI_ALIGN_BUTTONS.map((btn) => (
            <IconButton
              key={btn.kind}
              icon={btn.icon}
              label={t(btn.labelKey)}
              {...OUTLINED_ICON_PROPS}
              disabled={effectivelyLocked || memberIds.length === 0}
              data-testid={`ext-group-align-${btn.kind}`}
              onClick={() => {
                const res = store.getState().alignObjects(memberIds, btn.kind, alignTarget);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          ))}
        </div>
      </InspectorSection>

      <InspectorSection title={t("inspector.group.order")} testId="ext-group-order">
        <div className={styles.btnRow}>
          {GROUP_MULTI_ORDER_BUTTONS.map((btn) => (
            <IconButton
              key={btn.dir}
              icon={btn.icon}
              label={t(btn.labelKey)}
              {...OUTLINED_ICON_PROPS}
              data-testid={`ext-group-order-${btn.dir}`}
              onClick={() => {
                const res = store.getState().moveGroupZOrder(group.id, btn.dir);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          ))}
        </div>
      </InspectorSection>

      {bounds && (
        <InspectorSection title={t("inspector.group.transform")} testId="ext-group-transform">
          <div className={styles.grid2}>
            <UnifiedLengthField
              label={t("inspector.common.x")}
              valueMm={bounds.x_mm}
              unit={unit}
              minMm={-10000}
              maxMm={10000}
              disabled={effectivelyLocked}
              testId="ext-group-pos-x"
              onCommitMm={(xMm) => {
                const res = store
                  .getState()
                  .updateObjects(buildTranslateUpdates(members, xMm - bounds.x_mm, 0));
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
            <UnifiedLengthField
              label={t("inspector.common.y")}
              valueMm={bounds.y_mm}
              unit={unit}
              minMm={-10000}
              maxMm={10000}
              disabled={effectivelyLocked}
              testId="ext-group-pos-y"
              onCommitMm={(yMm) => {
                const res = store
                  .getState()
                  .updateObjects(buildTranslateUpdates(members, 0, yMm - bounds.y_mm));
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
            <UnifiedLengthField
              label={t("inspector.common.width")}
              valueMm={bounds.width_mm}
              unit={unit}
              minMm={0.5}
              maxMm={10000}
              disabled={effectivelyLocked}
              testId="ext-group-size-w"
              onCommitMm={(wMm) => {
                const res = store.getState().updateObjects(
                  buildScaleBoundsUpdates(
                    members,
                    bounds,
                    wMm,
                    bounds.height_mm,
                    {
                      canvas: doc.canvas,
                      headDpi,
                      feedDpi,
                      barcodeTypes,
                    },
                    effectiveObjectsById,
                  ),
                );
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
            <UnifiedLengthField
              label={t("inspector.common.height")}
              valueMm={bounds.height_mm}
              unit={unit}
              minMm={0.5}
              maxMm={10000}
              disabled={effectivelyLocked}
              testId="ext-group-size-h"
              onCommitMm={(hMm) => {
                const res = store.getState().updateObjects(
                  buildScaleBoundsUpdates(
                    members,
                    bounds,
                    bounds.width_mm,
                    hMm,
                    {
                      canvas: doc.canvas,
                      headDpi,
                      feedDpi,
                      barcodeTypes,
                    },
                    effectiveObjectsById,
                  ),
                );
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          </div>

          <div className={styles.row}>
            <div style={{ flex: 1, minWidth: 0 }}>
              <NumberField
                label={t("inspector.common.rotation")}
                value={groupRotationDeg}
                min={-360}
                max={360}
                step={hasBarcode ? 90 : 15}
                decimals={0}
                unit="°"
                disabled={effectivelyLocked}
                testId="ext-group-rotation"
                onCommit={(deg) => {
                  rotateGroup(deg - groupRotationDeg);
                }}
              />
            </div>
            <div className={styles.btnRow} style={{ paddingTop: 18 }}>
              <IconButton
                icon="rotateLeft"
                label={t("inspector.common.rotateLeft")}
                {...OUTLINED_ICON_PROPS}
                disabled={effectivelyLocked}
                data-testid="ext-group-rotate-left"
                onClick={() => rotateGroup(-90)}
              />
              <IconButton
                icon="rotateRight"
                label={t("inspector.common.rotateRight")}
                {...OUTLINED_ICON_PROPS}
                disabled={effectivelyLocked}
                data-testid="ext-group-rotate-right"
                onClick={() => rotateGroup(90)}
              />
            </div>
          </div>

          {!hasBarcode && (
            <div className={styles.row}>
              <span className={styles.fieldLabel}>{t("inspector.common.flip")}</span>
              <div className={styles.btnRow}>
                <IconButton
                  icon="flipH"
                  label={t("inspector.common.flipX")}
                  {...OUTLINED_ICON_PROPS}
                  disabled={effectivelyLocked}
                  data-testid="ext-group-flip-x"
                  onClick={() => {
                    const res = store.getState().flipObjects(memberIds, "x");
                    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                  }}
                />
                <IconButton
                  icon="flipV"
                  label={t("inspector.common.flipY")}
                  {...OUTLINED_ICON_PROPS}
                  disabled={effectivelyLocked}
                  data-testid="ext-group-flip-y"
                  onClick={() => {
                    const res = store.getState().flipObjects(memberIds, "y");
                    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                  }}
                />
              </div>
            </div>
          )}
        </InspectorSection>
      )}
    </div>
  );
}
