import { t } from "../../../i18n/index.ts";
import { popoverMenuStyles } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonIcon } from "./RibbonIcons.tsx";
import type { UnifiedFontOption, UnifiedRibbonActions } from "./types.ts";

export interface RibbonFontMenuProps {
  readonly availableFonts: readonly UnifiedFontOption[];
  readonly actions: UnifiedRibbonActions;
  readonly isMixedFont: boolean;
  readonly sharedFontFamily: string | null;
  readonly onChooseFont: (family: string) => void;
  readonly onClose: () => void;
}

export function RibbonFontMenu({
  availableFonts,
  actions,
  isMixedFont,
  sharedFontFamily,
  onChooseFont,
  onClose,
}: RibbonFontMenuProps) {
  const platformFonts = availableFonts.filter(
    (f) => f.source === "platform" || f.source === "browser",
  );
  const localFonts = availableFonts.filter((f) => f.source === "local");
  const presetFonts = availableFonts.filter((f) => !f.source || f.source === "preset");
  const localStatus = actions.localFontsStatus;
  const hasGroups =
    platformFonts.length > 0 ||
    localFonts.length > 0 ||
    Boolean(actions.onRequestLocalFonts) ||
    localStatus === "denied" ||
    localStatus === "unsupported";

  const platformSet = new Set(platformFonts.map((f) => f.family.toLowerCase()));
  const localSet = new Set(localFonts.map((f) => f.family.toLowerCase()));
  const currentLocalOnly =
    !isMixedFont &&
    sharedFontFamily !== null &&
    localSet.has(sharedFontFamily.toLowerCase()) &&
    !platformSet.has(sharedFontFamily.toLowerCase())
      ? sharedFontFamily
      : null;

  const renderFontItem = (font: UnifiedFontOption) => {
    const active =
      !isMixedFont &&
      sharedFontFamily !== null &&
      sharedFontFamily.toLowerCase() === font.family.toLowerCase();
    return (
      <button
        key={`${font.source ?? "preset"}:${font.family}`}
        type="button"
        role="menuitem"
        className={popoverMenuStyles.menuItem}
        data-testid={`ribbon-home-font-${font.family}`}
        onClick={() => {
          actions.onSelectFont?.(font.family);
          onChooseFont(font.family);
        }}
      >
        <span className={styles.menuCheckSlot}>
          {active && <RibbonIcon name="check" size={13} />}
        </span>
        <span className={styles.fontSample} style={{ fontFamily: font.family }}>
          {font.label ?? font.family}
        </span>
      </button>
    );
  };

  const showFooter = Boolean(actions.onUploadFont || actions.onOpenFontManager);
  const localMutedNote =
    localStatus === "denied"
      ? t("uFonts.local.deniedNote")
      : localStatus === "unsupported"
        ? t("uFonts.local.unsupportedNote")
        : null;

  return (
    <>
      <div className={styles.fontMenuScroll}>
        {isMixedFont && (
          <>
            <div className={styles.menuEmptyNote} data-testid="ribbon-home-font-mixed">
              {t("inspector.multi.mixed")}
            </div>
            <hr className={popoverMenuStyles.divider} />
          </>
        )}

        {platformFonts.length > 0 && (
          <div data-testid="ribbon-font-group-platform">
            <div className={styles.fontMenuGroupLabel}>{t("uFonts.group.platform")}</div>
            {platformFonts.map(renderFontItem)}
          </div>
        )}

        {localFonts.length > 0 && (
          <div data-testid="ribbon-font-group-local">
            <div className={styles.fontMenuGroupLabel}>{t("uFonts.group.local")}</div>
            {localFonts.map(renderFontItem)}
          </div>
        )}

        {localFonts.length === 0 &&
          (localStatus === "idle" || localStatus === "loading") &&
          actions.onRequestLocalFonts && (
            <div data-testid="ribbon-font-group-local">
              <div className={styles.fontMenuGroupLabel}>{t("uFonts.group.local")}</div>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                disabled={localStatus === "loading"}
                data-testid="ribbon-font-load-local"
                onClick={() => {
                  actions.onRequestLocalFonts?.();
                }}
              >
                <span className={styles.menuCheckSlot} />
                <span>
                  {localStatus === "loading"
                    ? t("uFonts.queryingSystem")
                    : t("uFonts.action.loadLocal")}
                </span>
              </button>
            </div>
          )}

        {localFonts.length === 0 && localMutedNote && (
          <div className={styles.fontMenuMutedNote} data-testid="ribbon-font-local-note">
            {localMutedNote}
          </div>
        )}

        <div data-testid="ribbon-font-group-preset">
          {hasGroups && <div className={styles.fontMenuGroupLabel}>{t("uFonts.group.system")}</div>}
          {presetFonts.map(renderFontItem)}
        </div>
      </div>

      {(currentLocalOnly && actions.onUploadLocalFontToPlatform) || showFooter ? (
        <div className={styles.fontMenuFooter} data-testid="ribbon-home-font-footer">
          {currentLocalOnly && actions.onUploadLocalFontToPlatform && (
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="ribbon-font-upload-local-current"
              onClick={() => {
                actions.onUploadLocalFontToPlatform?.(currentLocalOnly);
                onClose();
              }}
            >
              <RibbonIcon name="uploadFont" size={14} />
              <span>{t("uFonts.action.uploadToPlatform")}</span>
            </button>
          )}
          {showFooter && (
            <div className={styles.fontMenuFooterActions}>
              <button
                type="button"
                role="menuitem"
                className={styles.fontMenuFooterBtn}
                data-testid="ribbon-home-font-upload"
                onClick={() => {
                  (actions.onUploadFont ?? actions.onOpenFontManager)?.();
                  onClose();
                }}
              >
                <RibbonIcon name="uploadFont" size={14} />
                <span>{t("uFonts.action.upload")}</span>
              </button>
              {actions.onOpenFontManager && (
                <button
                  type="button"
                  role="menuitem"
                  className={styles.fontMenuFooterBtn}
                  data-testid="ribbon-home-font-manage"
                  onClick={() => {
                    actions.onOpenFontManager?.();
                    onClose();
                  }}
                >
                  <RibbonIcon name="fonts" size={14} />
                  <span>{t("uFonts.action.manage")}</span>
                </button>
              )}
            </div>
          )}
        </div>
      ) : null}
    </>
  );
}
