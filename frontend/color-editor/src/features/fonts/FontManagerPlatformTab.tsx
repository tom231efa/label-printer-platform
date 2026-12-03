import { type CSSProperties, type DragEvent, useEffect, useMemo, useState } from "react";
import { t } from "../../i18n/index.ts";
import { buildFontFamilyStack, type FontPlatform } from "../../shared-mono/editor-fonts.ts";
import styles from "./FontManagerDialog.module.css";
import type { CustomFontSummary } from "./font-types.ts";

export interface FontManagerPlatformTabProps {
  readonly uid: string;
  readonly fonts: readonly CustomFontSummary[];
  readonly platform: FontPlatform;
  readonly familyDraft: string;
  readonly uploading: boolean;
  readonly hasSelectedTextObject: boolean;
  readonly sampleDisplay: string;
  readonly sampleStyleBase: CSSProperties;
  readonly onFamilyDraftChange: (value: string) => void;
  readonly onTriggerFilePicker: () => void;
  readonly onDropFiles: (files: FileList | null) => void;
  readonly onApplyFont: (family: string) => void;
  readonly onDeleteFont: (id: string) => void;
  readonly onEnsureFontLoaded?: (id: string) => void;
}

const MAX_AUTO_PREVIEW_LOAD = 24;

export function FontManagerPlatformTab({
  uid,
  fonts,
  platform,
  familyDraft,
  uploading,
  hasSelectedTextObject,
  sampleDisplay,
  sampleStyleBase,
  onFamilyDraftChange,
  onTriggerFilePicker,
  onDropFiles,
  onApplyFont,
  onDeleteFont,
  onEnsureFontLoaded,
}: FontManagerPlatformTabProps) {
  const [dragActive, setDragActive] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");

  const filteredFonts = useMemo(() => {
    const terms = searchQuery.trim().toLowerCase().split(/\s+/).filter(Boolean);
    if (terms.length === 0) return fonts;
    return fonts.filter((font) => {
      const hay = `${font.family} ${font.label} ${font.fileName}`.toLowerCase();
      return terms.every((term) => hay.includes(term));
    });
  }, [fonts, searchQuery]);

  // Lazy-load visible platform font binaries only while the Font Manager preview list is open.
  useEffect(() => {
    if (!onEnsureFontLoaded) return;
    for (const font of filteredFonts.slice(0, MAX_AUTO_PREVIEW_LOAD)) {
      if (font.source === "platform") {
        onEnsureFontLoaded(font.id);
      }
    }
  }, [filteredFonts, onEnsureFontLoaded]);

  const handleDrop = (event: DragEvent<HTMLElement>) => {
    event.preventDefault();
    setDragActive(false);
    onDropFiles(event.dataTransfer?.files ?? null);
  };

  return (
    <div className={styles.tabPanel} data-testid="font-manager-custom-panel">
      <section
        className={
          dragActive ? `${styles.uploadZone} ${styles.uploadZoneActive}` : styles.uploadZone
        }
        aria-label={t("uFonts.upload")}
        data-testid="font-manager-dropzone"
        onDragOver={(e) => {
          e.preventDefault();
          setDragActive(true);
        }}
        onDragLeave={() => setDragActive(false)}
        onDrop={handleDrop}
      >
        <div className={styles.uploadRow}>
          <div className={styles.nameField}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-family`}>
              {t("uFonts.familyInput")}
            </label>
            <input
              id={`${uid}-family`}
              type="text"
              className={styles.input}
              maxLength={80}
              value={familyDraft}
              placeholder={t("uFonts.familyPlaceholder")}
              data-testid="font-manager-family-input"
              onChange={(e) => onFamilyDraftChange(e.target.value)}
            />
          </div>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            disabled={uploading}
            data-testid="font-manager-upload-btn"
            onClick={onTriggerFilePicker}
          >
            {uploading ? t("uFonts.uploading") : t("uFonts.upload")}
          </button>
        </div>
        <span className={styles.uploadHint}>{t("uFonts.uploadHint")}</span>
      </section>

      {fonts.length > 0 && (
        <input
          type="search"
          className={styles.input}
          value={searchQuery}
          placeholder={t("uFonts.searchPlaceholder")}
          aria-label={t("uFonts.searchPlaceholder")}
          data-testid="font-manager-platform-search"
          onChange={(e) => setSearchQuery(e.target.value)}
        />
      )}

      {filteredFonts.length > 0 && (
        <ul className={styles.fontList} data-testid="font-manager-custom-list">
          {filteredFonts.map((font) => (
            <li
              key={font.id}
              className={styles.fontCard}
              data-testid={`font-manager-item-${font.id}`}
            >
              <div className={styles.fontMetaRow}>
                <div className={styles.fontTitleGroup}>
                  <span className={styles.fontName}>{font.label}</span>
                  <span className={styles.formatBadge}>
                    {t(
                      font.source === "browser"
                        ? "uFonts.source.browser"
                        : "uFonts.source.platform",
                    )}
                  </span>
                  <span className={styles.formatBadge}>{font.format.toUpperCase()}</span>
                </div>
                <div className={styles.fontActions}>
                  <button
                    type="button"
                    className={styles.smallBtn}
                    disabled={!hasSelectedTextObject}
                    data-testid={`font-manager-apply-${font.id}`}
                    onClick={() => onApplyFont(font.family)}
                  >
                    {t("uFonts.applyToSelection")}
                  </button>
                  <button
                    type="button"
                    className={`${styles.smallBtn} ${styles.dangerBtn}`}
                    data-testid={`font-manager-delete-${font.id}`}
                    onClick={() => onDeleteFont(font.id)}
                  >
                    {t("uFonts.delete")}
                  </button>
                </div>
              </div>
              <div
                className={styles.specimen}
                style={{
                  ...sampleStyleBase,
                  fontFamily: buildFontFamilyStack(font.family, { platform }),
                }}
                data-testid={`font-manager-specimen-${font.id}`}
              >
                {sampleDisplay}
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
