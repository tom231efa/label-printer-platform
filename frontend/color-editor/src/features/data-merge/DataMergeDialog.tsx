import { useId, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { IconButton, NoticeBanner } from "../../ui/index.ts";
import { DataDatasetPanel } from "./DataDatasetPanel.tsx";
import { DataFilterSortPanel } from "./DataFilterSortPanel.tsx";
import { DataJointFieldPanel } from "./DataJointFieldPanel.tsx";
import styles from "./DataMergeDialog.module.css";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import { DataSequenceFillPanel } from "./DataSequenceFillPanel.tsx";
import type { DataMergeDialogTab } from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";
import { useDataMergeDialogFocus } from "./useDataMergeDialogFocus.ts";

export interface DataMergeDialogProps {
  readonly controller: DataMergeController;
  readonly returnFocusTo?: HTMLElement | null;
}

const DIALOG_TABS: readonly DataMergeDialogTab[] = ["dataset", "filter", "joint", "fill"];

/**
 * Full data merge modal workflow covering dataset CRUD, Excel/CSV import & export,
 * 12-operator filters, 3-level sorting, record marking, joint fields, batch transforms,
 * sequence column fill, and one-click navigation to `#data`.
 */
export function DataMergeDialog({ controller, returnFocusTo = null }: DataMergeDialogProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const [fillColIdx, setFillColIdx] = useState<number | null>(null);
  const { dialogOpen, dialogTab, confirmState, errorMessage } = controller;

  useDataMergeDialogFocus({
    open: dialogOpen,
    containerRef: dialogRef,
    returnFocusTo,
    onEscape: () => {
      if (confirmState) confirmState.onCancel();
      else controller.closeDialog();
    },
  });

  if (!dialogOpen) return null;

  const filterBadge =
    controller.viewFilter.filters.length +
    controller.viewFilter.sorts.length +
    (controller.viewFilter.query.trim().length > 0 ? 1 : 0);
  const jointBadge = controller.dataset?.data.joint_fields.length ?? 0;

  return (
    <div className={styles.backdrop} data-testid="data-merge-dialog-backdrop">
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("dataMerge.close")}
        onClick={() => {
          if (confirmState) confirmState.onCancel();
          else controller.closeDialog();
        }}
      />

      <div
        ref={dialogRef}
        tabIndex={-1}
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-testid="data-merge-dialog"
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <DataMergeIcon name="database" size={16} />
            <h2 id={titleId} className={styles.title}>
              {t("dataMerge.title")}
            </h2>
          </div>

          <div className={styles.headerRight}>
            <button
              type="button"
              className={styles.btn}
              title={t("dataMerge.openDataPageTip")}
              data-testid="data-dialog-open-page"
              onClick={controller.openDataPage}
            >
              <DataMergeIcon name="externalLink" size={14} />
              <span>{t("dataMerge.openDataPage")}</span>
            </button>
            <IconButton
              icon="close"
              label={t("dataMerge.close")}
              size="compact"
              onClick={controller.closeDialog}
              data-testid="data-merge-dialog-close"
            />
          </div>
        </div>

        <div className={styles.tabBar} role="tablist" aria-label={t("dataMerge.title")}>
          {DIALOG_TABS.map((tabId) => {
            const active = dialogTab === tabId;
            const badge = tabId === "filter" ? filterBadge : tabId === "joint" ? jointBadge : 0;
            return (
              <button
                key={tabId}
                type="button"
                role="tab"
                aria-selected={active}
                className={active ? `${styles.tabBtn} ${styles.tabBtnActive}` : styles.tabBtn}
                data-testid={`data-merge-tab-${tabId}`}
                onClick={() => controller.setDialogTab(tabId)}
              >
                <span>{t(`dataMerge.tab.${tabId}`)}</span>
                {badge > 0 && <span className={styles.tabBadge}>{badge}</span>}
              </button>
            );
          })}
        </div>

        {errorMessage && (
          <NoticeBanner
            tone="error"
            message={errorMessage}
            dismissible
            onDismiss={controller.clearError}
            testId="data-merge-error-banner"
          />
        )}

        <div className={styles.body}>
          {dialogTab === "dataset" && (
            <DataDatasetPanel
              controller={controller}
              onOpenFillForCol={(colIdx) => {
                setFillColIdx(colIdx);
                controller.setDialogTab("fill");
              }}
            />
          )}
          {dialogTab === "filter" && <DataFilterSortPanel controller={controller} />}
          {dialogTab === "joint" && <DataJointFieldPanel controller={controller} />}
          {dialogTab === "fill" && (
            <DataSequenceFillPanel
              controller={controller}
              initialColIndex={fillColIdx}
              onApplied={() => controller.setDialogTab("dataset")}
            />
          )}
        </div>

        {confirmState && (
          <div className={styles.confirmOverlay} data-testid="data-merge-confirm">
            <div className={styles.confirmCard} role="alertdialog" aria-modal="true">
              <h3 className={styles.confirmTitle}>{confirmState.title}</h3>
              <p className={styles.confirmMsg}>{confirmState.message}</p>
              <div className={styles.formFooter}>
                <button
                  type="button"
                  className={styles.btn}
                  data-testid="data-confirm-cancel"
                  onClick={confirmState.onCancel}
                >
                  {t("dataMerge.confirm.cancel")}
                </button>
                <button
                  type="button"
                  className={confirmState.danger ? styles.dangerBtn : styles.primaryBtn}
                  data-testid="data-confirm-ok"
                  onClick={confirmState.onConfirm}
                >
                  {confirmState.confirmLabel}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
