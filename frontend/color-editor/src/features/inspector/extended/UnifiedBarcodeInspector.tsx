import { t } from "../../../i18n/index.ts";
import {
  getModeCapabilities,
  isEffectivelyLocked,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
} from "../../../model/index.ts";
import {
  getAllBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  selectUnifiedCanvas,
  selectUnifiedDocument,
  selectUnifiedSequence,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import {
  coreInspectorStyles as cs,
  InspectorSection,
  UnifiedColorPicker,
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "../core/index.ts";
import { BarcodeFieldsForm } from "./BarcodeFieldsForm.tsx";
import {
  type BarcodeFieldValues,
  barcodeObjectToFieldValues,
  isLowContrastBarcodeColor,
} from "./barcode-helpers.ts";
import styles from "./ExtendedInspector.module.css";
import { type ExtendedInspectorEnv, translateUnifiedStoreError } from "./extended-types.ts";

export interface UnifiedBarcodeInspectorProps extends ExtendedInspectorEnv {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedBarcodeObject;
  readonly colorMode: UnifiedColorMode;
}

export function UnifiedBarcodeInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  headDpi,
  feedDpi,
  barcodeTypes = [],
  dataContext,
  onOpenBarcodeSequence,
  onFitToPrintArea,
  onError,
  onNotice,
}: UnifiedBarcodeInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const sequence = useUnifiedEditorStore(selectUnifiedSequence, store);

  const effectivelyLocked = isEffectivelyLocked(doc, object);
  const caps = getModeCapabilities(colorMode);

  const commitBarcodeFields = (next: BarcodeFieldValues) => {
    const isContentOnly =
      next.content !== object.content &&
      next.symbology === object.symbology &&
      next.size_mode === object.size_mode &&
      next.scale === object.scale &&
      next.bar_height === object.bar_height &&
      next.narrow_bar_mm === object.narrow_bar_mm &&
      next.bar_height_mm === object.bar_height_mm &&
      next.include_text === object.include_text &&
      JSON.stringify(next.options) === JSON.stringify(object.options);
    const allowLocked = isContentOnly && !object.edit_locked;
    const res = store.getState().updateObject(
      object.id,
      (draft) => {
        if (draft.type !== "barcode") return;
        draft.content = next.content;
        draft.symbology = next.symbology;
        draft.size_mode = next.size_mode;
        draft.scale = next.scale;
        draft.bar_height = next.bar_height;
        draft.include_text = next.include_text;
        draft.options = { ...next.options };
        if (next.narrow_bar_mm !== undefined) draft.narrow_bar_mm = next.narrow_bar_mm;
        else delete draft.narrow_bar_mm;
        if (next.bar_height_mm !== undefined) draft.bar_height_mm = next.bar_height_mm;
        else delete draft.bar_height_mm;
      },
      allowLocked ? { allowLocked: true } : undefined,
    );
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleAddLinkedCaption = () => {
    const state = store.getState();
    const ctx = state.textMeasureContext;
    const media = state.editingMediaContext;
    const layout = resolveEffectiveDocumentLayout(state.document, {
      capabilities: media?.capabilities ?? null,
      profile: media?.profile ?? null,
      row: ctx?.row ?? {},
      sequence: ctx?.sequence ?? state.document.sequence,
      index: ctx?.index ?? 0,
      ...(ctx?.now ? { now: ctx.now } : {}),
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: state.document.canvas.dpi,
    });
    const eff = layout.objectsById.get(object.id)?.effectiveObject ?? object;
    state.beginTransaction("barcode-caption");
    const created = state.createAndAddObject(
      "text",
      {
        content: object.content,
        x_mm: eff.x_mm,
        y_mm: Math.min(canvas.height_mm - 2, eff.y_mm + eff.height_mm + 0.5),
        width_mm: eff.width_mm,
        height_mm: Math.max(3, Math.min(6, eff.height_mm * 0.35)),
        align: "center",
        font_size_mm: 2.5,
      },
      { select: false, parentId: object.parent_id, stagger: false },
    );
    if (!created.ok) {
      state.cancelTransaction();
      onError?.(translateUnifiedStoreError(created.code));
      return;
    }
    const linked = state.linkObjects([object.id, created.value.id]);
    if (!linked.ok) {
      state.cancelTransaction();
      onError?.(translateUnifiedStoreError(linked.code));
      return;
    }
    state.commitTransaction();
    onNotice?.(t("inspector.barcode.captionAdded"));
  };

  const showColorPicker = !caps.barcodeColorLocked;
  const lowContrast = showColorPicker && isLowContrastBarcodeColor(object.color);

  return (
    <div className={cs.panel} data-testid="inspector-extended-barcode" data-color-mode={colorMode}>
      <div className={cs.header}>
        <h3 className={cs.title}>{t("inspector.barcode.title")}</h3>
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      <InspectorSection title={t("inspector.barcode.options")} first testId="ext-barcode-section">
        <BarcodeFieldsForm
          values={barcodeObjectToFieldValues(object)}
          dpi={headDpi ?? canvas.dpi}
          unit={unit}
          barcodeTypes={barcodeTypes}
          sequence={sequence}
          partialSequence={object.partial_sequence ?? null}
          fields={dataContext?.fields}
          disabled={effectivelyLocked}
          contentDisabled={Boolean(object.edit_locked)}
          testIdPrefix="ext-barcode"
          onChangeValues={commitBarcodeFields}
          onApplyPartialSequence={({ boundText, sequencePatch, partialSequence }) => {
            const state = store.getState();
            state.beginTransaction("barcode-partial-sequence");
            const seqRes = state.updateSequence(sequencePatch);
            if (!seqRes.ok) {
              state.cancelTransaction();
              onError?.(translateUnifiedStoreError(seqRes.code));
              return;
            }
            const objRes = state.updateObject(
              object.id,
              {
                content: boundText,
                partial_sequence: partialSequence,
              },
              !object.edit_locked ? { allowLocked: true } : undefined,
            );
            if (!objRes.ok) {
              state.cancelTransaction();
              onError?.(translateUnifiedStoreError(objRes.code));
              return;
            }
            state.commitTransaction();
            onNotice?.(t("inspector.barcode.partialSeqApplied"));
          }}
          onClearPartialSequence={() => {
            const res = store
              .getState()
              .updateObject(
                object.id,
                { partial_sequence: null },
                !object.edit_locked ? { allowLocked: true } : undefined,
              );
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
          onOpenPartialSequenceDialog={
            onOpenBarcodeSequence ? (sel) => onOpenBarcodeSequence(object.id, sel) : undefined
          }
          onError={onError}
        />

        <div className={cs.btnRow}>
          <button
            type="button"
            className={cs.actionBtn}
            disabled={effectivelyLocked}
            data-testid="ext-barcode-add-caption"
            onClick={handleAddLinkedCaption}
          >
            {t("inspector.barcode.addCaption")}
          </button>
        </div>
      </InspectorSection>

      {showColorPicker && (
        <InspectorSection title={t("inspector.barcode.color")} testId="ext-barcode-color-section">
          <UnifiedColorPicker
            label={t("inspector.ext.color")}
            value={object.color}
            colorMode={colorMode}
            disabled={effectivelyLocked}
            testId="ext-barcode-color"
            onChangeStart={() => {
              store.getState().beginTransaction("barcode-color");
            }}
            onChange={(color) => {
              const res = store.getState().updateObject(object.id, { color });
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
          {lowContrast && (
            <div className={styles.warnChip} data-testid="ext-barcode-low-contrast">
              {t("inspector.barcode.lowContrast")}
            </div>
          )}
        </InspectorSection>
      )}

      <UnifiedCommonTransformSection
        store={store}
        object={object}
        colorMode={colorMode}
        unit={unit}
        allowFlip={false}
        showEditLock
        rotationStep={90}
        testIdPrefix="ext"
        barcodeTypes={barcodeTypes}
        headDpi={headDpi}
        feedDpi={feedDpi}
        onFitToPrintArea={onFitToPrintArea}
        onNotice={onNotice}
        onError={onError}
      />
    </div>
  );
}
