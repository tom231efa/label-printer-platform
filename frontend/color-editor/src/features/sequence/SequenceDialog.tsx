import {
  type KeyboardEvent as ReactKeyboardEvent,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import type { SequenceSpec, UnifiedTableCellBarcode } from "../../model/index.ts";
import {
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedSequence,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { IconButton } from "../../ui/index.ts";
import { BarcodePartialSequenceTab } from "./BarcodePartialSequenceTab.tsx";
import { type DateOffsetDraftState, DateOffsetTab } from "./DateOffsetTab.tsx";
import { SequenceConfigTab } from "./SequenceConfigTab.tsx";
import styles from "./SequenceDialog.module.css";
import { SequenceIcon, type SequenceIconName } from "./SequenceIcons.tsx";
import {
  DEFAULT_PREVIEW_COUNT,
  evaluateSequencePreview,
  insertSequenceFieldIntoStore,
  normalizeSequenceDraft,
  resolveBarcodeTargets,
  resolveDateTimeTargets,
} from "./sequence-helpers.ts";
import type {
  BarcodePartialSequencePlan,
  BarcodeTargetOption,
  SequenceDialogProps,
  SequenceDialogTab,
} from "./sequence-types.ts";
import { useSequenceDialogFocus } from "./useSequenceDialogFocus.ts";

const TABS: readonly { readonly id: SequenceDialogTab; readonly icon: SequenceIconName }[] = [
  { id: "sequence", icon: "sequence" },
  { id: "barcode", icon: "barcodeSlice" },
  { id: "dateOffset", icon: "calendarOffset" },
];

const EMPTY_FIELDS: readonly string[] = [];
const EMPTY_ROW: Readonly<Record<string, string>> = {};

export function SequenceDialog({
  open,
  onClose,
  store = unifiedEditorStore,
  initialTab = "sequence",
  barcodeTargetId = null,
  barcodeSelection = null,
  dateTimeTargetId = null,
  existingFields = EMPTY_FIELDS,
  previewRow = EMPTY_ROW,
  adapter = "",
  referenceNow,
  returnFocusTo = null,
  onInsertSequenceField,
  onBatchFillColumn,
  onNotice,
  onError,
}: SequenceDialogProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const tabRefs = useRef<Partial<Record<SequenceDialogTab, HTMLButtonElement | null>>>({});

  // Subscribe only to stable store references (never unstable derived selectors).
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const storeSequence = useUnifiedEditorStore(selectUnifiedSequence, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);

  const [activeTab, setActiveTab] = useState<SequenceDialogTab>(initialTab);
  const [seqDraft, setSeqDraft] = useState<SequenceSpec>(() =>
    normalizeSequenceDraft(storeSequence),
  );
  const [selectedBarcodeId, setSelectedBarcodeId] = useState<string | null>(barcodeTargetId);
  const [selectedDateTimeId, setSelectedDateTimeId] = useState<string | null>(dateTimeTargetId);
  const [barcodePlan, setBarcodePlan] = useState<BarcodePartialSequencePlan | null>(null);
  const [barcodePlanTarget, setBarcodePlanTarget] = useState<BarcodeTargetOption | null>(null);
  const [dateDraftState, setDateDraftState] = useState<DateOffsetDraftState | null>(null);

  const formatCellLabel = useCallback(
    (tableName: string, row: number, col: number) =>
      t("uSeq.bcTableCell", { table: tableName, row, col }),
    [],
  );
  const defaultTableName = t("unified.object.table");

  const barcodeTargets = useMemo(
    () => resolveBarcodeTargets(doc, formatCellLabel, defaultTableName),
    [doc, formatCellLabel, defaultTableName],
  );
  const dateTimeTargets = useMemo(
    () => resolveDateTimeTargets(doc, formatCellLabel, defaultTableName),
    [doc, formatCellLabel, defaultTableName],
  );

  // Keyed strictly on dialog open state & external entry props so internal actions
  // (inserting a barcode/datetime/field) never reset activeTab or in-progress drafts.
  const openSyncKey = open
    ? `${initialTab}|${barcodeTargetId ?? ""}|${barcodeSelection ? `${String(barcodeSelection.start)}:${String(barcodeSelection.end)}` : ""}|${dateTimeTargetId ?? ""}`
    : "";

  useEffect(() => {
    if (!openSyncKey) return;
    const state = store.getState();
    const curDoc = state.document;
    const curBarcodes = resolveBarcodeTargets(curDoc, formatCellLabel, defaultTableName);
    const curDateTimes = resolveDateTimeTargets(curDoc, formatCellLabel, defaultTableName);

    setActiveTab(initialTab);
    setSeqDraft(normalizeSequenceDraft(curDoc.sequence));

    const currentTableCellKey =
      state.selectedTableId && state.selectedTableCell
        ? `${state.selectedTableId}:${String(state.selectedTableCell.row)}:${String(state.selectedTableCell.col)}`
        : null;
    const singleSelectedId = state.selectedIds.length === 1 ? (state.selectedIds[0] ?? null) : null;

    const preferredBc =
      barcodeTargetId ??
      (currentTableCellKey && curBarcodes.some((b) => b.id === currentTableCellKey)
        ? currentTableCellKey
        : null) ??
      (singleSelectedId && curBarcodes.some((b) => b.id === singleSelectedId)
        ? singleSelectedId
        : null) ??
      curBarcodes[0]?.id ??
      null;
    setSelectedBarcodeId(preferredBc);

    const preferredDt =
      dateTimeTargetId ??
      (currentTableCellKey && curDateTimes.some((d) => d.id === currentTableCellKey)
        ? currentTableCellKey
        : null) ??
      (singleSelectedId && curDateTimes.some((d) => d.id === singleSelectedId)
        ? singleSelectedId
        : null) ??
      curDateTimes[0]?.id ??
      null;
    setSelectedDateTimeId(preferredDt);
  }, [
    openSyncKey,
    initialTab,
    barcodeTargetId,
    dateTimeTargetId,
    store,
    formatCellLabel,
    defaultTableName,
  ]);

  useSequenceDialogFocus({
    open,
    containerRef: dialogRef,
    returnFocusTo,
    onClose,
  });

  const sequencePreview = useMemo(
    () => evaluateSequencePreview(seqDraft, DEFAULT_PREVIEW_COUNT, existingFields),
    [seqDraft, existingFields],
  );

  const handleBarcodePlanChange = useCallback(
    (plan: BarcodePartialSequencePlan | null, target: BarcodeTargetOption | null) => {
      setBarcodePlan(plan);
      setBarcodePlanTarget(target);
    },
    [],
  );

  const handleDateDraftChange = useCallback((state: DateOffsetDraftState | null) => {
    setDateDraftState(state);
  }, []);

  if (!open) return null;

  const normalizeForCommit = (draft: SequenceSpec): SequenceSpec => ({
    ...draft,
    field: draft.field.trim() || t("uSeq.fieldPlaceholder"),
    limit: draft.limit.trim(),
  });

  const handleApplySequence = () => {
    const finalSeq = normalizeForCommit(seqDraft);
    const check = evaluateSequencePreview(finalSeq, 1, existingFields);
    if (!check.ok) {
      onError?.(check.error ?? t("uSeq.fieldConflict"));
      return;
    }
    const res = store.getState().updateSequence(finalSeq);
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    onNotice?.(t("uSeq.applied"));
    onClose();
  };

  const handleInsertField = () => {
    const finalSeq = normalizeForCommit({ ...seqDraft, enabled: true });
    const check = evaluateSequencePreview(finalSeq, 1, existingFields);
    if (!check.ok) {
      onError?.(check.error ?? t("uSeq.fieldConflict"));
      return;
    }
    const state = store.getState();
    state.beginTransaction("sequence-insert-field");
    const seqRes = state.updateSequence(finalSeq);
    if (!seqRes.ok) {
      state.cancelTransaction();
      onError?.(translateUnifiedStoreError(seqRes.code));
      return;
    }
    if (onInsertSequenceField) {
      state.commitTransaction();
      onInsertSequenceField(finalSeq.field);
    } else {
      const inserted = insertSequenceFieldIntoStore(store, finalSeq.field);
      if (!inserted) {
        state.cancelTransaction();
        onError?.(t("ribbon.actionFailed"));
        return;
      }
      state.commitTransaction();
    }
    setSeqDraft(finalSeq);
    onNotice?.(t("uSeq.insertedField"));
  };

  const handleBatchFill = () => {
    if (!onBatchFillColumn) return;
    const finalSeq = normalizeForCommit(seqDraft);
    const check = evaluateSequencePreview(finalSeq, 1, existingFields);
    if (!check.ok) {
      onError?.(check.error ?? t("uSeq.fieldConflict"));
      return;
    }
    onBatchFillColumn(finalSeq);
  };

  const handleInsertBarcode = () => {
    const res = store.getState().createAndAddObject("barcode", {}, { select: true });
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    setSelectedBarcodeId(res.value.id);
  };

  const handleClearBarcodeBinding = (target: BarcodeTargetOption) => {
    if (target.kind !== "object") return;
    const res = store.getState().updateObject(target.id, { partial_sequence: null });
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    onNotice?.(t("uSeq.bcCleared"));
  };

  const handleApplyBarcodePartial = () => {
    if (!barcodePlan?.ok || !barcodePlan.sequence || !barcodePlan.boundText || !barcodePlanTarget) {
      return;
    }
    const state = store.getState();
    state.beginTransaction("barcode-partial-sequence");
    const seqRes = state.updateSequence(barcodePlan.sequence);
    if (!seqRes.ok) {
      state.cancelTransaction();
      onError?.(translateUnifiedStoreError(seqRes.code));
      return;
    }
    if (barcodePlanTarget.kind === "object") {
      const objRes = state.updateObject(barcodePlanTarget.id, {
        content: barcodePlan.boundText,
        partial_sequence: barcodePlan.partialSequence ?? null,
      });
      if (!objRes.ok) {
        state.cancelTransaction();
        onError?.(translateUnifiedStoreError(objRes.code));
        return;
      }
    } else if (barcodePlanTarget.tableId && barcodePlanTarget.cellRef) {
      const table = state.document.table_groups.find((tb) => tb.id === barcodePlanTarget.tableId);
      const cell = table?.cells.find(
        (c) => c.row === barcodePlanTarget.cellRef?.row && c.col === barcodePlanTarget.cellRef?.col,
      );
      const cellBarcode: UnifiedTableCellBarcode = cell?.barcode ?? {
        symbology: barcodePlanTarget.symbology,
        size_mode: "px",
        scale: 2,
        bar_height: 40,
        include_text: true,
        options: {},
      };
      const cellRes = state.updateTableCell(barcodePlanTarget.tableId, barcodePlanTarget.cellRef, {
        kind: "barcode",
        text: barcodePlan.boundText,
        barcode: cellBarcode,
      });
      if (!cellRes.ok) {
        state.cancelTransaction();
        onError?.(translateUnifiedStoreError(cellRes.code));
        return;
      }
    }
    state.commitTransaction();
    setSeqDraft(barcodePlan.sequence);
    onNotice?.(t("uSeq.bcApplied"));
    onClose();
  };

  const handleInsertDateTime = () => {
    const res = store.getState().createAndAddObject("datetime", {}, { select: true });
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    setSelectedDateTimeId(res.value.id);
  };

  const handleApplyDateOffset = () => {
    if (!dateDraftState?.ok) return;
    const { target, fields } = dateDraftState;
    const state = store.getState();
    const res =
      target.kind === "object"
        ? state.updateObject(target.id, (draft) => {
            if (draft.type !== "datetime") return;
            Object.assign(draft, fields);
          })
        : target.tableId && target.cellRef
          ? state.updateTableCell(target.tableId, target.cellRef, {
              kind: "datetime",
              datetime: fields,
            })
          : null;
    if (!res) return;
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    onNotice?.(t("uSeq.dtApplied"));
    onClose();
  };

  const handleTabKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>, idx: number) => {
    let nextIdx: number | null = null;
    if (event.key === "ArrowRight") nextIdx = (idx + 1) % TABS.length;
    else if (event.key === "ArrowLeft") nextIdx = (idx - 1 + TABS.length) % TABS.length;
    else if (event.key === "Home") nextIdx = 0;
    else if (event.key === "End") nextIdx = TABS.length - 1;
    if (nextIdx === null) return;
    event.preventDefault();
    const nextTab = TABS[nextIdx];
    if (!nextTab) return;
    setActiveTab(nextTab.id);
    tabRefs.current[nextTab.id]?.focus();
  };

  const primaryDisabled =
    activeTab === "sequence"
      ? !sequencePreview.ok
      : activeTab === "barcode"
        ? !barcodePlan?.ok
        : !dateDraftState?.ok;

  const primaryLabel =
    activeTab === "sequence"
      ? t("uSeq.apply")
      : activeTab === "barcode"
        ? t("uSeq.bcApply")
        : t("uSeq.dtApply");

  const handlePrimaryClick = () => {
    if (activeTab === "sequence") handleApplySequence();
    else if (activeTab === "barcode") handleApplyBarcodePartial();
    else handleApplyDateOffset();
  };

  return (
    <div
      className={styles.backdrop}
      data-testid="sequence-dialog-backdrop"
      data-color-mode={colorMode}
    >
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("uSeq.close")}
        data-testid="sequence-dialog-dismiss"
        onClick={onClose}
      />

      <div
        ref={dialogRef}
        tabIndex={-1}
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-testid="sequence-dialog"
        data-active-tab={activeTab}
        data-color-mode={colorMode}
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <span className={styles.titleIcon}>
              <SequenceIcon name="sequence" size={16} />
            </span>
            <h2 id={titleId} className={styles.title}>
              {t("uSeq.dialogTitle")}
            </h2>
          </div>
          <IconButton
            icon="close"
            label={t("uSeq.close")}
            size="compact"
            onClick={onClose}
            data-testid="sequence-dialog-close"
          />
        </div>

        <div className={styles.tabBar} role="tablist" aria-label={t("uSeq.tabsAria")}>
          {TABS.map((tab, idx) => {
            const active = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                ref={(el) => {
                  tabRefs.current[tab.id] = el;
                }}
                id={`seq-dialog-tab-${tab.id}`}
                type="button"
                role="tab"
                aria-selected={active}
                aria-controls={`seq-dialog-panel-${tab.id}`}
                tabIndex={active ? 0 : -1}
                className={active ? `${styles.tabBtn} ${styles.tabBtnActive}` : styles.tabBtn}
                data-testid={`sequence-tab-${tab.id}`}
                onClick={() => setActiveTab(tab.id)}
                onKeyDown={(e) => handleTabKeyDown(e, idx)}
              >
                <SequenceIcon name={tab.icon} size={14} />
                <span>{t(`uSeq.tab.${tab.id}`)}</span>
              </button>
            );
          })}
        </div>

        <div
          id={`seq-dialog-panel-${activeTab}`}
          role="tabpanel"
          aria-labelledby={`seq-dialog-tab-${activeTab}`}
          className={styles.body}
          data-testid={`sequence-panel-${activeTab}`}
        >
          {activeTab === "sequence" && (
            <SequenceConfigTab
              draft={seqDraft}
              preview={sequencePreview}
              onChangeDraft={setSeqDraft}
              onInsertField={handleInsertField}
              onBatchFill={onBatchFillColumn ? handleBatchFill : undefined}
            />
          )}

          {activeTab === "barcode" && (
            <BarcodePartialSequenceTab
              targets={barcodeTargets}
              selectedTargetId={selectedBarcodeId}
              onSelectTargetId={setSelectedBarcodeId}
              currentSequence={storeSequence}
              initialSelection={selectedBarcodeId === barcodeTargetId ? barcodeSelection : null}
              existingFields={existingFields}
              onInsertBarcode={handleInsertBarcode}
              onClearBinding={handleClearBarcodeBinding}
              onPlanChange={handleBarcodePlanChange}
            />
          )}

          {activeTab === "dateOffset" && (
            <DateOffsetTab
              targets={dateTimeTargets}
              selectedTargetId={selectedDateTimeId}
              onSelectTargetId={setSelectedDateTimeId}
              existingFields={existingFields}
              previewRow={previewRow}
              adapter={adapter}
              referenceNow={referenceNow}
              onInsertDateTime={handleInsertDateTime}
              onDraftStateChange={handleDateDraftChange}
            />
          )}
        </div>

        <div className={styles.footer}>
          <div className={styles.btnGroup} />
          <div className={styles.btnGroup}>
            <button
              type="button"
              className={styles.btn}
              data-testid="sequence-dialog-cancel"
              onClick={onClose}
            >
              {t("uSeq.cancel")}
            </button>
            <button
              type="button"
              className={`${styles.btn} ${styles.primaryBtn}`}
              disabled={primaryDisabled}
              data-testid="sequence-dialog-apply"
              onClick={handlePrimaryClick}
            >
              {primaryLabel}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
