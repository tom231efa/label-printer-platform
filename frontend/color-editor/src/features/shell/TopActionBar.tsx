import { type KeyboardEvent, type ReactNode, useCallback } from "react";
import { t } from "../../i18n/index.ts";
import {
  selectUnifiedCanRedo,
  selectUnifiedCanUndo,
  selectUnifiedColorMode,
  selectUnifiedDocumentName,
  selectUnifiedIsDirty,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { Icon, IconButton } from "../../ui/index.ts";
import styles from "./UnifiedEditorShell.module.css";

export type TopBarDeviceStatus = "ready" | "busy" | "offline" | "warning" | "none";

export interface TopActionBarProps {
  readonly store?: UnifiedEditorStoreApi;
  /** Controlled document title; defaults to `store.documentName` when omitted. */
  readonly documentTitle?: string;
  readonly onDocumentTitleChange?: (title: string) => void;
  readonly onDocumentTitleBlur?: () => void;
  /** Override dirty dot indicator; defaults to `selectUnifiedIsDirty(store)`. */
  readonly isDirty?: boolean;
  /**
   * Color mode switcher element from `features/color-mode/` (`<ColorModeSwitcher size="compact" />`),
   * injected by the app assembler without cross-feature imports.
   */
  readonly colorModeSlot?: ReactNode;
  /** Custom device & supply quick-selector element; overrides the built-in summary button. */
  readonly deviceSlot?: ReactNode;
  readonly deviceSummary?: string | null;
  readonly deviceStatus?: TopBarDeviceStatus;
  readonly onOpenDevicePicker?: () => void;
  readonly onSave?: () => void | Promise<void>;
  readonly onPrint?: () => void | Promise<void>;
  readonly saveDisabled?: boolean;
  readonly printDisabled?: boolean;
  readonly printTooltip?: string;
  readonly layersOpen?: boolean;
  readonly onToggleLayers?: () => void;
  readonly inspectorOpen?: boolean;
  readonly onToggleInspector?: () => void;
  readonly onError?: (message: string) => void;
}

export function TopActionBar({
  store = unifiedEditorStore,
  documentTitle,
  onDocumentTitleChange,
  onDocumentTitleBlur,
  isDirty: controlledDirty,
  colorModeSlot,
  deviceSlot,
  deviceSummary,
  deviceStatus = "none",
  onOpenDevicePicker,
  onSave,
  onPrint,
  saveDisabled = false,
  printDisabled = false,
  printTooltip,
  layersOpen = true,
  onToggleLayers,
  inspectorOpen = true,
  onToggleInspector,
  onError,
}: TopActionBarProps) {
  const storeName = useUnifiedEditorStore(selectUnifiedDocumentName, store);
  const storeDirty = useUnifiedEditorStore(selectUnifiedIsDirty, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const canUndo = useUnifiedEditorStore(selectUnifiedCanUndo, store);
  const canRedo = useUnifiedEditorStore(selectUnifiedCanRedo, store);

  const titleValue = documentTitle !== undefined ? documentTitle : storeName;
  const dirty = controlledDirty !== undefined ? controlledDirty : storeDirty;
  const titleDisplay = titleValue || t("uShell.docTitlePlaceholder");

  const handleTitleChange = useCallback(
    (next: string) => {
      if (onDocumentTitleChange) onDocumentTitleChange(next);
      else store.getState().setDocumentName(next);
    },
    [onDocumentTitleChange, store],
  );

  const handleTitleKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter" || e.key === "Escape") {
      e.currentTarget.blur();
    }
  };

  const runAsync = (fn?: () => void | Promise<void>) => {
    if (!fn) return;
    Promise.resolve(fn()).catch((err: unknown) => {
      const msg = err instanceof Error && err.message ? err.message : t("ribbon.actionFailed");
      onError?.(msg);
    });
  };

  const handleUndo = () => {
    const res = store.getState().undo();
    if (!res.ok && res.code !== "HISTORY_EMPTY") {
      onError?.(t("ribbon.actionFailed"));
    }
  };

  const handleRedo = () => {
    const res = store.getState().redo();
    if (!res.ok && res.code !== "HISTORY_EMPTY") {
      onError?.(t("ribbon.actionFailed"));
    }
  };

  const deviceDotClass = [
    styles.deviceDot,
    deviceStatus === "ready" ? styles.deviceDotReady : "",
    deviceStatus === "busy" || deviceStatus === "warning" ? styles.deviceDotWarn : "",
    deviceStatus === "offline" ? styles.deviceDotOffline : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <header className={styles.topBar} data-testid="unified-top-action-bar">
      <div className={styles.topBarLeft}>
        {onToggleLayers && (
          <IconButton
            icon="panelLeft"
            label={t("uShell.toggleLayers")}
            active={layersOpen}
            size="compact"
            onClick={onToggleLayers}
            data-testid="topbar-toggle-layers"
          />
        )}

        <div className={styles.docTitleWrap}>
          <input
            type="text"
            className={styles.docTitleInput}
            aria-label={t("uShell.docTitleLabel")}
            title={titleDisplay}
            placeholder={t("uShell.docTitlePlaceholder")}
            maxLength={120}
            size={1}
            value={titleValue}
            onChange={(e) => handleTitleChange(e.target.value)}
            onBlur={onDocumentTitleBlur}
            onKeyDown={handleTitleKeyDown}
            data-testid="topbar-doc-title"
          />
          {dirty && (
            <span
              role="status"
              className={styles.dirtyDot}
              title={t("uShell.unsavedMark")}
              aria-label={t("uShell.unsavedMark")}
              data-testid="topbar-dirty-dot"
            />
          )}
        </div>

        <span className={styles.topBarDivider} aria-hidden="true" />

        <div className={styles.historyGroup}>
          <IconButton
            icon="undo"
            label={t("ribbon.undo")}
            size="compact"
            disabled={!canUndo}
            onClick={handleUndo}
            data-testid="topbar-undo"
          />
          <IconButton
            icon="redo"
            label={t("ribbon.redo")}
            size="compact"
            disabled={!canRedo}
            onClick={handleRedo}
            data-testid="topbar-redo"
          />
        </div>

        <span
          className={styles.topBarDivider}
          aria-hidden="true"
          data-testid="topbar-color-mode-divider"
        />

        <div className={styles.colorModeSlot} data-testid="topbar-color-mode-slot">
          {colorModeSlot ?? (
            <span
              className={
                colorMode === "bicolor_black_red"
                  ? `${styles.modePill} ${styles.modePillBicolor}`
                  : colorMode === "full_color"
                    ? `${styles.modePill} ${styles.modePillFullColor}`
                    : styles.modePill
              }
              data-testid="topbar-mode-fallback"
            >
              {t(`colorMode.${colorMode}`)}
            </span>
          )}
        </div>
      </div>

      <div className={styles.topBarRight}>
        <div className={styles.deviceSlot} data-testid="topbar-device-slot">
          {deviceSlot ?? (
            <button
              type="button"
              className={styles.deviceButton}
              title={deviceSummary || t("uShell.deviceSelect")}
              aria-label={t("uShell.deviceSelect")}
              onClick={onOpenDevicePicker}
              data-testid="topbar-device-button"
            >
              {deviceStatus !== "none" && <span className={deviceDotClass} aria-hidden="true" />}
              <Icon name="printer" size={14} />
              <span className={styles.deviceText}>
                {deviceSummary || t("uShell.deviceUnselected")}
              </span>
              <Icon name="chevronDown" size={12} />
            </button>
          )}
        </div>

        <IconButton
          icon="save"
          label={t("uShell.save")}
          showLabel
          variant="outlined"
          className={styles.saveBtn}
          disabled={saveDisabled}
          onClick={() => runAsync(onSave)}
          data-testid="topbar-save"
        />

        <button
          type="button"
          className={styles.printBtn}
          title={printTooltip || t("uShell.print")}
          aria-label={t("uShell.print")}
          disabled={printDisabled}
          onClick={() => runAsync(onPrint)}
          data-testid="topbar-print"
        >
          <Icon name="printer" size={18} />
          <span>{t("uShell.print")}</span>
        </button>

        {onToggleInspector && (
          <IconButton
            icon="panelRight"
            label={t("uShell.toggleInspector")}
            active={inspectorOpen}
            size="compact"
            onClick={onToggleInspector}
            data-testid="topbar-toggle-inspector"
          />
        )}
      </div>
    </header>
  );
}
