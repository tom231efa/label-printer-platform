import { useEffect, useRef, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  isEffectivelyLocked,
  type UnifiedColorMode,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import {
  selectUnifiedDocument,
  selectUnifiedEditingTextId,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { CoreIcon } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";
import { type CorePanelBaseProps, translateUnifiedStoreError } from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { ObjectDefaultsActions } from "./ObjectDefaultsActions.tsx";
import { TextStyleSection } from "./TextStyleSection.tsx";
import {
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "./UnifiedCommonTransformSection.tsx";

export interface UnifiedTextInspectorProps extends CorePanelBaseProps {
  readonly object: UnifiedTextObject;
  readonly colorMode: UnifiedColorMode;
}

export function UnifiedTextInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  dataFields = [],
  customFonts = [],
  fontActions,
  barcodeTypes = [],
  onCreateLinkedBarcode,
  onFitToPrintArea,
  onSaveObjectAsDefault,
  onResetObjectDefaults,
  onNotice,
  onError,
}: UnifiedTextInspectorProps) {
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const [selectedField, setSelectedField] = useState("");
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const editingTextId = useUnifiedEditorStore(selectUnifiedEditingTextId, store);
  const locked = isEffectivelyLocked(doc, object);
  const contentDisabled = Boolean(object.edit_locked);

  useEffect(() => {
    if (editingTextId === object.id && textareaRef.current) {
      textareaRef.current.focus();
      textareaRef.current.select();
    }
  }, [editingTextId, object.id]);

  const patch = (next: Record<string, unknown>, allowLocked = false) => {
    const res = store
      .getState()
      .updateObject(object.id, next, allowLocked ? { allowLocked } : undefined);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleInsertField = (fieldName: string) => {
    const trimmed = fieldName.trim();
    if (!trimmed || contentDisabled) return;
    const token = `{{${trimmed}}}`;
    const el = textareaRef.current;
    if (el && typeof el.selectionStart === "number" && typeof el.selectionEnd === "number") {
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const nextContent = `${object.content.slice(0, start)}${token}${object.content.slice(end)}`;
      patch({ content: nextContent }, true);
      const cursor = start + token.length;
      requestAnimationFrame(() => {
        el.focus();
        el.setSelectionRange(cursor, cursor);
      });
    } else {
      patch({ content: `${object.content}${token}` }, true);
    }
  };

  const handleCreateLinkedBarcode = () => {
    if (onCreateLinkedBarcode) {
      onCreateLinkedBarcode(object.id);
      return;
    }
    const state = store.getState();
    const { canvas } = state.document;
    const symbology =
      barcodeTypes.find((b) => b.id === "CODE_128")?.id ?? barcodeTypes[0]?.id ?? "CODE_128";
    const width_mm = Number(
      Math.max(10, Math.min(canvas.width_mm, object.width_mm || 24)).toFixed(2),
    );
    const height_mm = Number(Math.max(6, Math.min(12, canvas.height_mm * 0.45)).toFixed(2));
    const y_mm = Number(
      Math.max(
        0,
        Math.min(canvas.height_mm - height_mm, object.y_mm + object.height_mm + 1),
      ).toFixed(2),
    );
    const x_mm = Number(Math.max(0, Math.min(canvas.width_mm - width_mm, object.x_mm)).toFixed(2));
    state.beginTransaction("text-linked-barcode");
    const created = state.createAndAddObject(
      "barcode",
      {
        symbology,
        content: object.content || "123456",
        x_mm,
        y_mm,
        width_mm,
        height_mm,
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
    state.selectObject(created.value.id);
    state.commitTransaction();
    onNotice?.(t("uInsp.text.linkedBarcodeCreated"));
  };

  return (
    <div className={styles.panel} data-testid="unified-inspector-text" data-color-mode={colorMode}>
      <div className={styles.header}>
        <h3 className={styles.title}>{t("uInsp.text.title")}</h3>
        <ObjectDefaultsActions
          object={object}
          onSaveObjectAsDefault={onSaveObjectAsDefault}
          onResetObjectDefaults={onResetObjectDefaults}
        />
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      <InspectorSection title={t("inspector.text.content")} first testId="unified-text-content-sec">
        <textarea
          ref={textareaRef}
          className={styles.textarea}
          data-testid="unified-text-content"
          placeholder={t("inspector.text.contentPlaceholder")}
          value={object.content}
          disabled={contentDisabled}
          onChange={(e) => patch({ content: e.target.value }, true)}
          onBlur={() => {
            if (store.getState().editingTextId === object.id) {
              store.getState().setEditingTextId(null);
            }
          }}
        />

        {dataFields.length > 0 && (
          <div className={styles.rowTight} data-testid="unified-text-field-inserter">
            <select
              className={`${styles.select} ${styles.grow}`}
              aria-label={t("uInsp.text.insertField")}
              data-testid="unified-text-field-select"
              value={selectedField}
              disabled={contentDisabled}
              onChange={(e) => setSelectedField(e.target.value)}
            >
              <option value="">{t("uInsp.text.fieldPlaceholder")}</option>
              {dataFields.map((field) => (
                <option key={field} value={field}>
                  {field}
                </option>
              ))}
            </select>
            <button
              type="button"
              className={styles.actionBtn}
              disabled={contentDisabled || !selectedField}
              title={t("uInsp.text.insertField")}
              data-testid="unified-text-field-insert-btn"
              onClick={() => handleInsertField(selectedField)}
            >
              <CoreIcon name="fieldInsert" size={14} />
              <span>{t("uInsp.text.insertField")}</span>
            </button>
          </div>
        )}
        <div className={styles.btnRow}>
          <button
            type="button"
            className={styles.actionBtn}
            disabled={locked}
            data-testid="unified-text-create-barcode"
            onClick={handleCreateLinkedBarcode}
          >
            {t("uInsp.text.createLinkedBarcode")}
          </button>
        </div>
      </InspectorSection>

      <TextStyleSection
        store={store}
        object={object}
        colorMode={colorMode}
        locked={locked}
        unit={unit}
        includeArc
        showThousandSep
        customFonts={customFonts}
        fontActions={fontActions}
        onError={onError}
      />

      <UnifiedCommonTransformSection
        store={store}
        object={object}
        colorMode={colorMode}
        unit={unit}
        onFitToPrintArea={onFitToPrintArea}
        onError={onError}
      />
    </div>
  );
}
