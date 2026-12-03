import { t, translateUnifiedStoreError } from "../../../i18n/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonButton, returnRibbonFocusToCanvas } from "./RibbonButton.tsx";
import { RibbonIcon } from "./RibbonIcons.tsx";
import type { UnifiedRibbonTabContext } from "./types.ts";

export function DataTab({ ctx }: { readonly ctx: UnifiedRibbonTabContext }) {
  const { store, actions, datasetFields, activeDatasetName, dataBarOpen, onRunAction, onError } =
    ctx;

  const insertPlaceholder = (fieldName: string) => {
    if (actions.onInsertFieldPlaceholder) {
      actions.onInsertFieldPlaceholder(fieldName);
      return;
    }
    const token = `{{${fieldName}}}`;
    const state = store.getState();
    const firstSelected =
      state.selectedIds.length === 1
        ? state.document.objects.find((o) => o.id === state.selectedIds[0])
        : undefined;
    if (firstSelected && (firstSelected.type === "text" || firstSelected.type === "barcode")) {
      const res = state.updateObject(firstSelected.id, {
        content: `${firstSelected.content}${token}`,
      });
      if (!res.ok) onError(translateUnifiedStoreError(res.code));
      return;
    }
    const res = state.createAndAddObject("text", { content: token }, { select: true });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  return (
    <>
      <div className={styles.group}>
        <RibbonButton
          icon="database"
          label={t("uRibbon.data.selectDataset")}
          showLabel
          accentIcon
          returnFocusToCanvas={false}
          onClick={() => actions.onOpenDatasetManager?.()}
          data-testid="ribbon-data-dataset"
        />
        {activeDatasetName && (
          <span
            className={styles.datasetChip}
            title={activeDatasetName}
            data-testid="ribbon-data-active-name"
          >
            {activeDatasetName}
          </span>
        )}
        <RibbonButton
          icon="table"
          label={t("uRibbon.data.openDataPage")}
          showLabel
          onClick={() => actions.onOpenDataPage?.()}
          data-testid="ribbon-data-open-page"
        />
        <RibbonButton
          icon="importFile"
          label={t("uRibbon.data.import")}
          showLabel
          returnFocusToCanvas={false}
          onClick={() => {
            if (!activeDatasetName && actions.onImportDatasetFile) {
              ctx.onOpenDatasetImportPicker();
            } else {
              onRunAction(actions.onImportDataset);
            }
          }}
          data-testid="ribbon-data-import"
        />
      </div>

      <div className={styles.group}>
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="field"
              label={t("uRibbon.data.insertField")}
              showLabel
              accentIcon
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-data-insert-field"
            />
          )}
        >
          {(close) =>
            datasetFields.length === 0 ? (
              <>
                <div className={styles.menuEmptyNote}>{t("uRibbon.data.noFields")}</div>
                {actions.onOpenDatasetManager && (
                  <button
                    type="button"
                    role="menuitem"
                    className={popoverMenuStyles.menuItem}
                    onClick={() => {
                      actions.onOpenDatasetManager?.();
                      close();
                    }}
                  >
                    <RibbonIcon name="database" size={15} />
                    <span>{t("uRibbon.data.manageDatasets")}</span>
                  </button>
                )}
              </>
            ) : (
              datasetFields.map((field) => (
                <button
                  key={field.name}
                  type="button"
                  role="menuitem"
                  className={popoverMenuStyles.menuItem}
                  data-testid={`ribbon-data-field-${field.name}`}
                  onClick={() => {
                    insertPlaceholder(field.name);
                    close();
                    returnRibbonFocusToCanvas();
                  }}
                >
                  <RibbonIcon name="field" size={14} />
                  <span>{`{{${field.name}}}`}</span>
                </button>
              ))
            )
          }
        </PopoverMenu>

        <RibbonButton
          icon="sequence"
          label={t("uRibbon.data.sequence")}
          showLabel
          accentIcon
          returnFocusToCanvas={false}
          onClick={() => actions.onOpenSequenceDialog?.()}
          data-testid="ribbon-data-sequence"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="filter"
          label={t("uRibbon.data.filterSort")}
          showLabel
          returnFocusToCanvas={false}
          onClick={() => actions.onOpenDataFilter?.()}
          data-testid="ribbon-data-filter"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="dataDock"
          label={t("uRibbon.data.toggleBar")}
          tooltip={t("uRibbon.data.toggleBarTip")}
          showLabel
          active={dataBarOpen}
          onClick={() => actions.onToggleDataBar?.()}
          data-testid="ribbon-data-toggle-bar"
        />
      </div>
    </>
  );
}
