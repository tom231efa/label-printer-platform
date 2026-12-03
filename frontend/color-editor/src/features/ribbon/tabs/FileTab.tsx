import { t } from "../../../i18n/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonButton } from "./RibbonButton.tsx";
import { RibbonIcon } from "./RibbonIcons.tsx";
import type { UnifiedExportFormat, UnifiedRibbonTabContext } from "./types.ts";

const EXPORT_ITEMS: readonly {
  readonly format: UnifiedExportFormat;
  readonly labelKey: string;
}[] = [
  { format: "png", labelKey: "uRibbon.file.exportPng" },
  { format: "pdf", labelKey: "uRibbon.file.exportPdf" },
  { format: "json", labelKey: "uRibbon.file.exportJson" },
];

export function FileTab({ ctx }: { readonly ctx: UnifiedRibbonTabContext }) {
  const { store, actions, onRunAction, onOpenImportPicker } = ctx;

  const handleNew = () => {
    if (actions.onNewDocument) {
      onRunAction(actions.onNewDocument);
    } else {
      store.getState().newDocument({ colorMode: ctx.colorMode });
    }
  };

  const handleImport = () => {
    if (actions.onImportFile) {
      onOpenImportPicker();
    }
  };

  const handleProperties = () => {
    if (actions.onOpenDocumentProperties) {
      actions.onOpenDocumentProperties();
    } else {
      store.getState().clearSelection();
    }
  };

  return (
    <>
      <div className={styles.group}>
        <RibbonButton
          icon="document"
          label={t("uRibbon.file.new")}
          showLabel
          accentIcon
          onClick={handleNew}
          data-testid="ribbon-file-new"
        />
        <RibbonButton
          icon="template"
          label={t("uRibbon.file.templates")}
          showLabel
          accentIcon
          returnFocusToCanvas={false}
          onClick={() => onRunAction(actions.onOpenTemplates)}
          data-testid="ribbon-file-templates"
        />
        <RibbonButton
          icon="draft"
          label={t("uRibbon.file.drafts")}
          showLabel
          returnFocusToCanvas={false}
          onClick={() => onRunAction(actions.onOpenDrafts)}
          data-testid="ribbon-file-drafts"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="save"
          label={t("uRibbon.file.save")}
          showLabel
          accentIcon
          onClick={() => onRunAction(actions.onSaveTemplate)}
          data-testid="ribbon-file-save"
        />
        <RibbonButton
          icon="saveAs"
          label={t("uRibbon.file.saveAs")}
          showLabel
          returnFocusToCanvas={false}
          onClick={() => onRunAction(actions.onSaveTemplateAs)}
          data-testid="ribbon-file-save-as"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="importFile"
          label={t("uRibbon.file.import")}
          tooltip={t("uRibbon.file.importTip")}
          showLabel
          returnFocusToCanvas={false}
          onClick={handleImport}
          data-testid="ribbon-file-import"
        />
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="exportFile"
              label={t("uRibbon.file.export")}
              showLabel
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-file-export"
            />
          )}
        >
          {(close) =>
            EXPORT_ITEMS.map((item) => (
              <button
                key={item.format}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`ribbon-file-export-${item.format}`}
                onClick={() => {
                  onRunAction(() => actions.onExport?.(item.format));
                  close();
                }}
              >
                <RibbonIcon name="exportFile" size={15} />
                <span>{t(item.labelKey)}</span>
              </button>
            ))
          }
        </PopoverMenu>
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="docProps"
          label={t("uRibbon.file.properties")}
          showLabel
          onClick={handleProperties}
          data-testid="ribbon-file-properties"
        />
      </div>
    </>
  );
}
