import { useMemo } from "react";
import {
  DEFAULT_FRAME_STROKE_MM,
  FRAME_CORNER_RANGE,
  FRAME_STROKE_RANGE,
  framePaths,
  frameStyle,
  UNIFIED_MONO_FRAMES,
} from "../../../assets/unified-catalog.ts";
import { t } from "../../../i18n/index.ts";
import {
  isEffectivelyLocked,
  MONO_BLACK,
  type UnifiedColorMode,
  type UnifiedFrameObject,
  type UnifiedMonoFrameId,
} from "../../../model/index.ts";
import {
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import {
  coreInspectorStyles as cs,
  InspectorSection,
  UnifiedColorPicker,
  UnifiedCommonTransformSection,
  UnifiedLengthField,
  UnifiedLockedBanner,
} from "../core/index.ts";
import styles from "./ExtendedInspector.module.css";
import { type ExtendedInspectorEnv, translateUnifiedStoreError } from "./extended-types.ts";

export interface UnifiedFrameInspectorProps extends ExtendedInspectorEnv {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedFrameObject;
  readonly colorMode: UnifiedColorMode;
}

const PREVIEW_W = 120;
const PREVIEW_H = 44;

export function UnifiedFrameInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  onFitToPrintArea,
  onError,
}: UnifiedFrameInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const effectivelyLocked = isEffectivelyLocked(doc, object);
  const styleSpec = frameStyle(object.frame_id);
  const showColorPicker = colorMode !== "monochrome";
  const previewColor = colorMode === "monochrome" ? MONO_BLACK : object.color;

  const previewPaths = useMemo(() => {
    const strokeMm = object.stroke_mm ?? DEFAULT_FRAME_STROKE_MM;
    const cornerMm = object.corner_mm ?? styleSpec?.corner_mm ?? 2;
    const strokePx = Math.max(1.5, Math.min(6, strokeMm * 4));
    const cornerPx = Math.max(strokePx, Math.min(18, cornerMm * 3));
    try {
      return framePaths(object.frame_id, PREVIEW_W, PREVIEW_H, strokePx, cornerPx);
    } catch {
      return [];
    }
  }, [object.frame_id, object.stroke_mm, object.corner_mm, styleSpec?.corner_mm]);

  const handleStyleChange = (nextId: UnifiedMonoFrameId) => {
    const nextSpec = frameStyle(nextId);
    const res = store.getState().updateObject(object.id, (draft) => {
      if (draft.type !== "frame") return;
      draft.frame_id = nextId;
      if (nextSpec?.fixedCorner) {
        draft.corner_mm = draft.corner_mm ?? nextSpec.corner_mm;
      } else {
        delete draft.corner_mm;
      }
    });
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  return (
    <div className={cs.panel} data-testid="inspector-extended-frame">
      <div className={cs.header}>
        <h3 className={cs.title}>{t("inspector.objFrame.title")}</h3>
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      <InspectorSection title={t("inspector.objFrame.styleSection")} first testId="ext-frame-main">
        <div className={styles.framePreviewBox} data-testid="ext-frame-preview">
          <svg
            width={PREVIEW_W}
            height={PREVIEW_H}
            viewBox={`0 0 ${String(PREVIEW_W)} ${String(PREVIEW_H)}`}
            fill={previewColor}
            aria-hidden="true"
            focusable="false"
          >
            {previewPaths.map((d, idx) => (
              <path key={`frame-${d.slice(0, 16)}-${String(idx)}`} d={d} />
            ))}
          </svg>
        </div>

        <div className={cs.field}>
          <span className={cs.fieldLabel}>{t("inspector.objFrame.style")}</span>
          <select
            className={cs.select}
            aria-label={t("inspector.objFrame.style")}
            data-testid="ext-frame-style"
            value={object.frame_id}
            disabled={effectivelyLocked}
            onChange={(e) => handleStyleChange(e.target.value as UnifiedMonoFrameId)}
          >
            {UNIFIED_MONO_FRAMES.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {t(entry.labelKey)}
              </option>
            ))}
          </select>
        </div>

        <div className={cs.grid2}>
          <UnifiedLengthField
            label={t("inspector.objFrame.stroke")}
            valueMm={object.stroke_mm ?? DEFAULT_FRAME_STROKE_MM}
            unit={unit}
            minMm={FRAME_STROKE_RANGE[0]}
            maxMm={FRAME_STROKE_RANGE[1]}
            fine
            disabled={effectivelyLocked}
            testId="ext-frame-stroke"
            onCommitMm={(stroke_mm) => {
              const res = store.getState().updateObject(object.id, { stroke_mm });
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
          {styleSpec?.fixedCorner && (
            <UnifiedLengthField
              label={t("inspector.objFrame.corner")}
              valueMm={object.corner_mm ?? styleSpec.corner_mm}
              unit={unit}
              minMm={FRAME_CORNER_RANGE[0]}
              maxMm={FRAME_CORNER_RANGE[1]}
              fine
              disabled={effectivelyLocked}
              testId="ext-frame-corner"
              onCommitMm={(corner_mm) => {
                const res = store.getState().updateObject(object.id, { corner_mm });
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          )}
        </div>

        {showColorPicker && (
          <UnifiedColorPicker
            label={t("inspector.ext.color")}
            value={object.color}
            colorMode={colorMode}
            disabled={effectivelyLocked}
            testId="ext-frame-color"
            onChangeStart={() => {
              store.getState().beginTransaction("frame-color");
            }}
            onChange={(color) => {
              const res = store.getState().updateObject(object.id, { color });
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
        )}
      </InspectorSection>

      <UnifiedCommonTransformSection
        store={store}
        object={object}
        colorMode={colorMode}
        unit={unit}
        testIdPrefix="ext"
        onFitToPrintArea={onFitToPrintArea}
        onError={onError}
      />
    </div>
  );
}
