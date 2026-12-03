import { useEffect, useMemo, useState } from "react";
import {
  createPageFrameSpec,
  DEFAULT_FRAME_STROKE_MM,
  FRAME_WEIGHT_RANGE,
  isMonoFrameId,
  listUnifiedFrames,
  resolveUnifiedFrameDefaults,
  type UnifiedFrameEntry,
  type UnifiedFrameScope,
} from "../../assets/unified-catalog.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  type LabelShape,
  MONO_BLACK,
  type PageFrameContourKind,
  resolveMaxPageFrameInsetMm,
  resolvePageFramePrintableBoxMm,
  type UnifiedMonoFrameId,
} from "../../model/index.ts";
import {
  getUnitPreference,
  type LengthUnit,
  mmToUnit,
  UNIT_STORAGE_KEY,
  unitDecimals,
  unitSuffix,
  unitToMm,
} from "../../shared-mono/editor-page.ts";
import {
  selectUnifiedCanvas,
  selectUnifiedColorMode,
  selectUnifiedPageFrame,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { Icon, SliderField, VectorPreview } from "../../ui/index.ts";
import { LibraryColorPicker } from "./LibraryColorPicker.tsx";
import styles from "./LibraryDrawers.module.css";

export interface FramesDrawerProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly initialScope?: UnifiedFrameScope;
  readonly allowScopeSwitch?: boolean;
  readonly unit?: LengthUnit;
  /** Effective active label shape from device/profile; falls back to `canvas.label_shape`. */
  readonly labelShape?: LabelShape | null;
  readonly onInsertedObject?: (objectId: string) => void;
  readonly onError?: (message: string) => void;
}

export function FramesDrawer({
  store = unifiedEditorStore,
  initialScope = "page",
  allowScopeSwitch = true,
  unit,
  labelShape,
  onInsertedObject,
  onError,
}: FramesDrawerProps) {
  const [scope, setScope] = useState<UnifiedFrameScope>(initialScope);
  const [query, setQuery] = useState("");
  const [storedUnit, setStoredUnit] = useState<LengthUnit>(() => getUnitPreference());
  useEffect(() => {
    if (unit !== undefined) return;
    setStoredUnit(getUnitPreference());
    const onStorage = (event: StorageEvent) => {
      if (event.key === null || event.key === UNIT_STORAGE_KEY) {
        setStoredUnit(getUnitPreference());
      }
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, [unit]);
  const activeUnit: LengthUnit = unit ?? storedUnit;
  const insetDecimals = activeUnit === "in" ? 3 : 1;
  const insetStepDisplay = activeUnit === "in" ? 0.01 : 0.5;
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const pageFrame = useUnifiedEditorStore(selectUnifiedPageFrame, store);

  const effectiveLabelShape = labelShape ?? canvas.label_shape ?? null;
  const pageFrameContour: PageFrameContourKind =
    effectiveLabelShape?.kind === "round"
      ? "round"
      : effectiveLabelShape?.kind === "oval"
        ? "oval"
        : "rect";

  const printableBox = useMemo(
    () =>
      resolvePageFramePrintableBoxMm({
        widthMm: canvas.width_mm,
        heightMm: canvas.height_mm,
        marginsMm: canvas.margins_mm,
        labelShape: effectiveLabelShape,
        orientation: canvas.orientation,
      }),
    [canvas.height_mm, canvas.margins_mm, canvas.orientation, canvas.width_mm, effectiveLabelShape],
  );
  const insetMaxMm = Math.min(10, Number(resolveMaxPageFrameInsetMm(printableBox).toFixed(2)));
  const insetMaxDisplay = Number(
    mmToUnit(insetMaxMm, activeUnit).toFixed(unitDecimals(activeUnit)),
  );

  const items = useMemo(
    () =>
      listUnifiedFrames({
        colorMode,
        scope,
        labelShape: scope === "page" ? effectiveLabelShape : undefined,
        query: query || undefined,
        resolveLabel: (key) => t(key),
      }),
    [colorMode, scope, effectiveLabelShape, query],
  );

  const applyPageFrame = (entry: UnifiedFrameEntry | null) => {
    if (!entry) {
      const res = store.getState().setPageFrame(null);
      if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    const spec = createPageFrameSpec(entry.id, colorMode, {
      insetMm: pageFrame ? pageFrame.inset_mm : 0,
      strokeScale: pageFrame ? pageFrame.stroke_scale : 1,
    });
    if (!spec) return;
    const res = store.getState().setPageFrame(spec);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const insertObjectFrame = (entry: UnifiedFrameEntry) => {
    if (!isMonoFrameId(entry.id)) return;
    const defaults = resolveUnifiedFrameDefaults(entry, colorMode);
    const safeW = printableBox.widthMm;
    const safeH = printableBox.heightMm;
    if (safeW <= 0 || safeH <= 0) return;
    const w = Number(Math.min(safeW, Math.max(Math.min(6, safeW), safeW * 0.72)).toFixed(2));
    const h = Number(Math.min(safeH, Math.max(Math.min(4, safeH), safeH * 0.72)).toFixed(2));
    const x = Number((printableBox.xMm + (safeW - w) / 2).toFixed(2));
    const y = Number((printableBox.yMm + (safeH - h) / 2).toFixed(2));
    const res = store.getState().createAndAddObject(
      "frame",
      {
        name: t(entry.labelKey),
        frame_id: entry.id as UnifiedMonoFrameId,
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        stroke_mm: entry.defaultStrokeMm ?? DEFAULT_FRAME_STROKE_MM,
        ...(entry.fixedCorner && entry.defaultCornerMm !== undefined
          ? { corner_mm: entry.defaultCornerMm }
          : {}),
        color: colorMode === "monochrome" ? MONO_BLACK : defaults.primary,
      },
      { select: true },
    );
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    onInsertedObject?.(res.value.id);
  };

  const activeIsTwoTone = pageFrame !== null && !isMonoFrameId(pageFrame.frame_id);

  return (
    <div className={styles.drawerBody} data-testid="drawer-frames" data-color-mode={colorMode}>
      <div className={styles.drawerHeader}>
        <h3 className={styles.drawerTitle}>{t("uLib.drawer.frames")}</h3>
      </div>

      {allowScopeSwitch && (
        <fieldset className={styles.segGroup} aria-label={t("uLib.drawer.frames")}>
          <button
            type="button"
            className={styles.segBtn}
            aria-pressed={scope === "page"}
            data-testid="drawer-frame-scope-page"
            onClick={() => setScope("page")}
          >
            {t("uLib.frame.scopePage")}
          </button>
          <button
            type="button"
            className={styles.segBtn}
            aria-pressed={scope === "object"}
            data-testid="drawer-frame-scope-object"
            onClick={() => setScope("object")}
          >
            {t("uLib.frame.scopeObject")}
          </button>
        </fieldset>
      )}

      <div className={styles.searchWrap}>
        <Icon name="search" size={14} className={styles.searchIcon} />
        <input
          type="search"
          className={styles.searchInput}
          placeholder={t("uLib.frame.search")}
          aria-label={t("uLib.frame.search")}
          data-testid="drawer-frame-search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>

      <div className={styles.twoColGrid} data-testid="drawer-frame-grid">
        {scope === "page" && !query.trim() && (
          <button
            type="button"
            className={styles.assetTile}
            aria-pressed={pageFrame === null}
            data-testid="drawer-frame-none"
            onClick={() => applyPageFrame(null)}
          >
            <Icon name="close" size={20} />
            <span className={styles.tileLabel}>{t("uLib.frame.none")}</span>
          </button>
        )}

        {items.map((item) => {
          const active = scope === "page" && pageFrame?.frame_id === item.id;
          const defaults = resolveUnifiedFrameDefaults(item, colorMode);
          const previewContour: PageFrameContourKind = scope === "page" ? pageFrameContour : "rect";
          const previewW = previewContour === "round" ? 20 : 36;
          const previewH = previewContour === "round" ? 20 : 18;
          const paths = item.render({
            widthMm: previewW,
            heightMm: previewH,
            strokeScale: 1,
            contour: previewContour,
          });
          const palette = active
            ? { primary: pageFrame.primary_color, secondary: pageFrame.secondary_color }
            : { primary: defaults.primary, secondary: defaults.secondary };
          return (
            <button
              key={`${scope}:${item.id}`}
              type="button"
              className={styles.assetTile}
              aria-pressed={scope === "page" ? active : undefined}
              data-testid={`drawer-frame-${scope}-${item.id}`}
              onClick={() => (scope === "page" ? applyPageFrame(item) : insertObjectFrame(item))}
            >
              <VectorPreview
                viewBoxWidth={previewW}
                viewBoxHeight={previewH}
                paths={paths}
                palette={palette}
                className={styles.frameSvg}
              />
              <span className={styles.tileLabel}>{t(item.labelKey)}</span>
            </button>
          );
        })}
      </div>

      {scope === "page" && pageFrame && (
        <section className={styles.section} data-testid="drawer-page-frame-controls">
          {colorMode !== "monochrome" && (
            <>
              <LibraryColorPicker
                label={t("uLib.frame.primary")}
                value={pageFrame.primary_color}
                colorMode={colorMode}
                testId="drawer-frame-primary-color"
                onChangeStart={() => {
                  store.getState().beginTransaction("drawer-frame-color");
                }}
                onChange={(primary_color) => {
                  const res = store.getState().setPageFrame({ ...pageFrame, primary_color });
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              {activeIsTwoTone && (
                <LibraryColorPicker
                  label={t("uLib.frame.secondary")}
                  value={pageFrame.secondary_color}
                  colorMode={colorMode}
                  testId="drawer-frame-secondary-color"
                  onChangeStart={() => {
                    store.getState().beginTransaction("drawer-frame-color");
                  }}
                  onChange={(secondary_color) => {
                    const res = store.getState().setPageFrame({ ...pageFrame, secondary_color });
                    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                  }}
                  onChangeEnd={() => {
                    store.getState().commitTransaction();
                  }}
                />
              )}
            </>
          )}
          <SliderField
            label={t("uLib.frame.weight")}
            value={pageFrame.stroke_scale}
            min={FRAME_WEIGHT_RANGE.min}
            max={FRAME_WEIGHT_RANGE.max}
            step={0.05}
            formatValue={(v) => `${v.toFixed(2)}×`}
            testId="drawer-frame-weight"
            onChangeStart={() => {
              store.getState().beginTransaction("drawer-frame-weight");
            }}
            onChange={(stroke_scale) => {
              const res = store.getState().setPageFrame({ ...pageFrame, stroke_scale });
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
          <SliderField
            label={t("uLib.frame.inset")}
            value={mmToUnit(pageFrame.inset_mm, activeUnit)}
            min={0}
            max={insetMaxDisplay}
            step={insetStepDisplay}
            formatValue={(v) =>
              `${String(Number(v.toFixed(insetDecimals)))} ${unitSuffix(activeUnit)}`
            }
            testId="drawer-frame-inset"
            onChangeStart={() => {
              store.getState().beginTransaction("drawer-frame-inset");
            }}
            onChange={(displayVal) => {
              const inset_mm = Math.max(
                0,
                Math.min(insetMaxMm, Number(unitToMm(displayVal, activeUnit).toFixed(3))),
              );
              const res = store.getState().setPageFrame({ ...pageFrame, inset_mm });
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
        </section>
      )}
    </div>
  );
}
