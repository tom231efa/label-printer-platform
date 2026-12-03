import {
  getUnifiedSticker,
  isStickerAvailableInMode,
  resolveUnifiedStickerPalette,
} from "../../../assets/unified-catalog.ts";
import { t, translateStickerSlot } from "../../../i18n/index.ts";
import {
  isEffectivelyLocked,
  MONO_BLACK,
  type UnifiedColorMode,
  type UnifiedStickerObject,
} from "../../../model/index.ts";
import {
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { VectorPreview } from "../../../ui/index.ts";
import {
  coreInspectorStyles as cs,
  InspectorSection,
  UnifiedColorPicker,
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "../core/index.ts";
import styles from "./ExtendedInspector.module.css";
import { type ExtendedInspectorEnv, translateUnifiedStoreError } from "./extended-types.ts";

export interface UnifiedStickerInspectorProps extends ExtendedInspectorEnv {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedStickerObject;
  readonly colorMode: UnifiedColorMode;
}

export function UnifiedStickerInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  onOpenStickerPicker,
  onFitToPrintArea,
  onError,
}: UnifiedStickerInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const effectivelyLocked = isEffectivelyLocked(doc, object);
  const def = getUnifiedSticker(object.sticker_id);
  const canReplaceSticker = isStickerAvailableInMode(colorMode);

  const resolvedPalette = def
    ? resolveUnifiedStickerPalette(def, colorMode, object.palette_overrides)
    : {};
  const slots = def
    ? Object.keys(colorMode === "bicolor_black_red" ? def.bicolorPalette : def.palette)
    : [];
  const hasOverrides = Object.keys(object.palette_overrides).length > 0;

  const updateSlot = (slot: string, hex: string) => {
    const res = store.getState().updateObject(object.id, {
      palette_overrides: {
        ...object.palette_overrides,
        [slot]: hex,
      },
    });
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  return (
    <div className={cs.panel} data-testid="inspector-extended-sticker">
      <div className={cs.header}>
        <h3 className={cs.title}>{t("inspector.sticker.title")}</h3>
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      {def && (
        <InspectorSection
          title={t("inspector.sticker.colors")}
          first
          testId="ext-sticker-main"
          rightSlot={
            hasOverrides ? (
              <button
                type="button"
                className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                disabled={effectivelyLocked}
                data-testid="ext-sticker-reset"
                onClick={() => {
                  const res = store.getState().updateObject(object.id, { palette_overrides: {} });
                  if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
                }}
              >
                {t("inspector.sticker.resetPalette")}
              </button>
            ) : undefined
          }
        >
          <div className={styles.previewCard}>
            <div className={styles.previewMain}>
              <VectorPreview
                viewBoxWidth={def.box.width}
                viewBoxHeight={def.box.height}
                paths={def.paths}
                palette={resolvedPalette}
                width={36}
                height={36}
              />
              <span className={styles.previewTitle} data-testid="ext-sticker-name">
                {t(def.labelKey)}
              </span>
            </div>
            {canReplaceSticker && (
              <button
                type="button"
                className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                disabled={effectivelyLocked || !onOpenStickerPicker}
                data-testid="ext-sticker-replace"
                onClick={() => onOpenStickerPicker?.(object.id)}
              >
                {t("inspector.sticker.replace")}
              </button>
            )}
          </div>

          {slots.map((slot) => (
            <UnifiedColorPicker
              key={slot}
              label={translateStickerSlot(slot)}
              value={resolvedPalette[slot] ?? MONO_BLACK}
              colorMode={colorMode}
              disabled={effectivelyLocked}
              testId={`ext-sticker-slot-${slot}`}
              onChangeStart={() => {
                store.getState().beginTransaction("sticker-color");
              }}
              onChange={(hex) => updateSlot(slot, hex)}
              onChangeEnd={() => {
                store.getState().commitTransaction();
              }}
            />
          ))}
        </InspectorSection>
      )}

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
