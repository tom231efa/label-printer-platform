import { useId } from "react";
import {
  resolveSymbolColorForMode,
  UNIFIED_SYMBOL_GRID,
  type UnifiedSymbolRecord,
} from "../../../assets/unified-catalog.ts";
import { t } from "../../../i18n/index.ts";
import {
  isEffectivelyLocked,
  type UnifiedColorMode,
  type UnifiedSymbolObject,
} from "../../../model/index.ts";
import {
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import {
  CoreIcon,
  coreInspectorStyles as cs,
  InspectorSection,
  UnifiedColorPicker,
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "../core/index.ts";
import styles from "./ExtendedInspector.module.css";
import { type ExtendedInspectorEnv, translateUnifiedStoreError } from "./extended-types.ts";

export interface UnifiedSymbolInspectorProps extends ExtendedInspectorEnv {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedSymbolObject;
  readonly colorMode: UnifiedColorMode;
}

function SymbolThumbnail({
  record,
  color,
}: {
  readonly record: UnifiedSymbolRecord | undefined;
  readonly color: string;
}) {
  const maskId = useId();
  if (!record) {
    return <CoreIcon name="symbol" size={28} />;
  }

  const cutPaths = record.layers.filter((l) => l.cut).flatMap((l) => l.paths);
  const rawInkPaths = record.layers.filter((l) => !l.cut).flatMap((l) => l.paths);
  const inkPaths = rawInkPaths.length > 0 ? rawInkPaths : record.d ? [record.d] : [];

  return (
    <svg
      width={32}
      height={32}
      viewBox={`0 0 ${String(UNIFIED_SYMBOL_GRID)} ${String(UNIFIED_SYMBOL_GRID)}`}
      aria-hidden="true"
      focusable="false"
    >
      {cutPaths.length > 0 && (
        <defs>
          <mask id={maskId}>
            <rect
              x={0}
              y={0}
              width={UNIFIED_SYMBOL_GRID}
              height={UNIFIED_SYMBOL_GRID}
              fill="#FFFFFF"
            />
            {cutPaths.map((d, idx) => (
              <path key={`cut-${d.slice(0, 16)}-${String(idx)}`} d={d} fill="#000000" />
            ))}
          </mask>
        </defs>
      )}
      <g fill={color} mask={cutPaths.length > 0 ? `url(#${maskId})` : undefined}>
        {inkPaths.map((d, idx) => (
          <path key={`ink-${d.slice(0, 16)}-${String(idx)}`} d={d} />
        ))}
      </g>
    </svg>
  );
}

export function UnifiedSymbolInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  symbolLibrary = null,
  onOpenSymbolPicker,
  onFitToPrintArea,
  onError,
}: UnifiedSymbolInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const effectivelyLocked = isEffectivelyLocked(doc, object);
  const record = symbolLibrary?.byId.get(object.symbol_id);
  const previewColor = resolveSymbolColorForMode(object.color, colorMode);
  const showColorPicker = colorMode !== "monochrome";

  return (
    <div className={cs.panel} data-testid="inspector-extended-symbol">
      <div className={cs.header}>
        <h3 className={cs.title}>{t("inspector.symbol.title")}</h3>
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      <InspectorSection title={t("inspector.symbol.title")} first testId="ext-symbol-main">
        <div className={styles.previewCard}>
          <div className={styles.previewMain}>
            <SymbolThumbnail record={record} color={previewColor} />
            <div style={{ minWidth: 0 }}>
              <div className={styles.previewTitle} data-testid="ext-symbol-name">
                {record?.name ?? object.symbol_id ?? t("inspector.symbol.unknown")}
              </div>
              {record?.categoryName && (
                <div className={styles.previewSub}>{record.categoryName}</div>
              )}
            </div>
          </div>
          <button
            type="button"
            className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
            disabled={effectivelyLocked || !onOpenSymbolPicker}
            data-testid="ext-symbol-replace"
            onClick={() => onOpenSymbolPicker?.(object.id)}
          >
            {t("inspector.symbol.replace")}
          </button>
        </div>

        {showColorPicker && (
          <UnifiedColorPicker
            label={t("inspector.ext.color")}
            value={object.color}
            colorMode={colorMode}
            disabled={effectivelyLocked}
            testId="ext-symbol-color"
            onChangeStart={() => {
              store.getState().beginTransaction("symbol-color");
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
