import { type CSSProperties, useMemo, useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  buildFontFamilyStack,
  type FontPlatform,
  filterFontFamilies,
  fontCategory,
} from "../../shared-mono/editor-fonts.ts";
import {
  getUnifiedBuiltinFontCatalog,
  getUnifiedFontDisplayLabel,
  type UnifiedFontSource,
} from "../../store/index.ts";
import styles from "./FontManagerDialog.module.css";
import type { LocalFontStatus } from "./local-font-store.ts";

type SystemCategoryFilter = "all" | "sans" | "serif" | "mono";

const SYSTEM_FILTERS: readonly { readonly id: SystemCategoryFilter; readonly labelKey: string }[] =
  [
    { id: "all", labelKey: "uFonts.category.all" },
    { id: "sans", labelKey: "uFonts.category.sans" },
    { id: "serif", labelKey: "uFonts.category.serif" },
    { id: "mono", labelKey: "uFonts.category.mono" },
  ];

export interface FontManagerLocalTabProps {
  readonly platform: FontPlatform;
  readonly localStatus: LocalFontStatus;
  readonly localSupported: boolean;
  readonly localFamilies: readonly string[];
  readonly platformFamilySet: ReadonlySet<string>;
  readonly recentFonts: readonly string[];
  readonly uploadingFamily: string | null;
  readonly hasSelectedTextObject: boolean;
  readonly sampleDisplay: string;
  readonly sampleStyleBase: CSSProperties;
  readonly onQueryLocalFonts: () => void;
  readonly onUploadLocalFont: (family: string) => void;
  readonly onApplyFont: (family: string) => void;
  readonly onApplyCustomName: (name: string) => void;
  readonly onCountChange?: (count: number) => void;
}

export function FontManagerLocalTab({
  platform,
  localStatus,
  localSupported,
  localFamilies,
  platformFamilySet,
  recentFonts,
  uploadingFamily,
  hasSelectedTextObject,
  sampleDisplay,
  sampleStyleBase,
  onQueryLocalFonts,
  onUploadLocalFont,
  onApplyFont,
  onApplyCustomName,
}: FontManagerLocalTabProps) {
  const [searchQuery, setSearchQuery] = useState("");
  const [customNameDraft, setCustomNameDraft] = useState("");
  const [categoryFilter, setCategoryFilter] = useState<SystemCategoryFilter>("all");

  const builtinFonts = useMemo(() => getUnifiedBuiltinFontCatalog({ platform }), [platform]);

  const filteredItems = useMemo(() => {
    const seen = new Set<string>();
    const combined: {
      readonly family: string;
      readonly label: string;
      readonly category: "sans" | "serif" | "mono";
      readonly source: Exclude<UnifiedFontSource, "custom">;
    }[] = [];

    // Show user-installed local fonts first so they are immediately visible once authorized.
    for (const fam of localFamilies) {
      const key = fam.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      combined.push({
        family: fam,
        label: getUnifiedFontDisplayLabel(fam),
        category: fontCategory(fam),
        source: "local",
      });
    }
    for (const p of builtinFonts) {
      const key = p.family.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      combined.push({
        family: p.family,
        label: p.label,
        category: p.category,
        source: p.source === "generic" ? "generic" : "preset",
      });
    }

    const byCategory =
      categoryFilter === "all"
        ? combined
        : combined.filter((item) => item.category === categoryFilter);
    const trimmedQuery = searchQuery.trim().toLowerCase();
    if (!trimmedQuery) return byCategory;
    const matchingFamilies = new Set(
      filterFontFamilies(
        byCategory.map((item) => item.family),
        searchQuery,
      ).map((f) => f.toLowerCase()),
    );
    return byCategory.filter(
      (item) =>
        matchingFamilies.has(item.family.toLowerCase()) ||
        item.label.toLowerCase().includes(trimmedQuery),
    );
  }, [builtinFonts, localFamilies, categoryFilter, searchQuery]);

  const handleApplyDraft = () => {
    if (!customNameDraft.trim()) return;
    onApplyCustomName(customNameDraft);
    setCustomNameDraft("");
  };

  const localNote =
    localStatus === "denied"
      ? t("uFonts.local.deniedNote")
      : localStatus === "unsupported"
        ? t("uFonts.local.unsupportedNote")
        : null;

  return (
    <div className={styles.tabPanel} data-testid="font-manager-system-panel">
      <div className={styles.systemControls}>
        <input
          type="search"
          className={styles.input}
          value={searchQuery}
          placeholder={t("uFonts.searchPlaceholder")}
          aria-label={t("uFonts.searchPlaceholder")}
          data-testid="font-manager-search"
          onChange={(e) => setSearchQuery(e.target.value)}
        />
        {localSupported && (
          <button
            type="button"
            className={styles.smallBtn}
            disabled={localStatus === "loading"}
            data-testid="font-manager-query-local"
            onClick={onQueryLocalFonts}
          >
            {localStatus === "loading" ? t("uFonts.queryingSystem") : t("uFonts.querySystem")}
          </button>
        )}
      </div>

      {localNote && (
        <div className={styles.mutedNote} data-testid="font-manager-local-note">
          {localNote}
        </div>
      )}

      <div className={styles.systemControls}>
        <input
          type="text"
          className={styles.input}
          maxLength={120}
          value={customNameDraft}
          placeholder={t("uFonts.customNamePlaceholder")}
          aria-label={t("uFonts.customNameLabel")}
          data-testid="font-manager-custom-name-input"
          onChange={(e) => setCustomNameDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              handleApplyDraft();
            }
          }}
        />
        <button
          type="button"
          className={styles.smallBtn}
          disabled={!hasSelectedTextObject || !customNameDraft.trim()}
          data-testid="font-manager-custom-name-apply"
          onClick={handleApplyDraft}
        >
          {t("uFonts.customNameApply")}
        </button>
      </div>

      <div className={styles.filterPills}>
        {SYSTEM_FILTERS.map((flt) => (
          <button
            key={flt.id}
            type="button"
            className={styles.pillBtn}
            aria-pressed={categoryFilter === flt.id}
            data-testid={`font-manager-filter-${flt.id}`}
            onClick={() => setCategoryFilter(flt.id)}
          >
            {t(flt.labelKey)}
          </button>
        ))}
      </div>

      {recentFonts.length > 0 && !searchQuery.trim() && categoryFilter === "all" && (
        <div className={styles.recentStrip} data-testid="font-manager-recent">
          <span className={styles.groupHeading}>{t("uFonts.group.recent")}</span>
          <div className={styles.recentChips}>
            {recentFonts.map((fam) => (
              <button
                key={fam}
                type="button"
                className={styles.recentChip}
                disabled={!hasSelectedTextObject}
                onClick={() => onApplyFont(fam)}
              >
                {getUnifiedFontDisplayLabel(fam)}
              </button>
            ))}
          </div>
        </div>
      )}

      <ul className={styles.fontList} data-testid="font-manager-system-list">
        {filteredItems.map((item) => {
          const canUploadLocal =
            item.source === "local" && !platformFamilySet.has(item.family.toLowerCase());
          const isUploadingThis = uploadingFamily === item.family;
          return (
            <li key={item.family} className={styles.fontCard}>
              <div className={styles.fontMetaRow}>
                <div className={styles.fontTitleGroup}>
                  <span className={styles.fontName}>{item.label}</span>
                  <span className={styles.formatBadge}>{t(`uFonts.source.${item.source}`)}</span>
                </div>
                <div className={styles.fontActions}>
                  {canUploadLocal && (
                    <button
                      type="button"
                      className={styles.smallBtn}
                      disabled={isUploadingThis}
                      data-testid={`font-manager-upload-local-${item.family}`}
                      onClick={() => onUploadLocalFont(item.family)}
                    >
                      {isUploadingThis
                        ? t("uFonts.uploading")
                        : t("uFonts.action.uploadToPlatform")}
                    </button>
                  )}
                  <button
                    type="button"
                    className={styles.smallBtn}
                    disabled={!hasSelectedTextObject}
                    data-testid={`font-manager-sys-apply-${item.family}`}
                    onClick={() => onApplyFont(item.family)}
                  >
                    {t("uFonts.applyToSelection")}
                  </button>
                </div>
              </div>
              <div
                className={styles.specimen}
                style={{
                  ...sampleStyleBase,
                  fontFamily: buildFontFamilyStack(item.family, { platform }),
                }}
              >
                {sampleDisplay}
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
