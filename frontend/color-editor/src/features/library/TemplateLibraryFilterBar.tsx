import {
  DIE_CUT_GROUP,
  type TemplateWidthGroup,
  UNIFIED_COLOR_ROLL_WIDTHS,
  UNIFIED_MONO_TAPE_WIDTHS,
  UNIFIED_TEMPLATE_CATEGORIES,
  type UnifiedTemplateCategoryId,
  type UnifiedTemplateMediaKind,
} from "../../assets/unified-catalog.ts";
import { t } from "../../i18n/index.ts";
import { UNIFIED_COLOR_MODES, type UnifiedColorMode } from "../../model/index.ts";
import { LibraryIcon } from "./LibraryIcons.tsx";
import styles from "./LibraryModals.module.css";
import { TEMPLATE_MEDIA_FILTER_OPTIONS } from "./library-media.ts";
import { exceedsColorMode } from "./library-types.ts";
import { colorModeDotClass } from "./TemplateLibraryItems.tsx";

const WIDTH_FILTER_OPTIONS: readonly TemplateWidthGroup[] = (() => {
  const nums = Array.from(
    new Set<number>([...UNIFIED_MONO_TAPE_WIDTHS, ...UNIFIED_COLOR_ROLL_WIDTHS]),
  ).sort((a, b) => a - b);
  return [...nums, DIE_CUT_GROUP];
})();

export interface TemplateLibraryFilterBarProps {
  readonly showBuiltinFilters: boolean;
  readonly deviceMaxColorMode: UnifiedColorMode | null;
  readonly colorFilter: UnifiedColorMode | "all";
  readonly categoryFilter: UnifiedTemplateCategoryId | "";
  readonly widthFilter: TemplateWidthGroup | "all";
  readonly mediaFilter: UnifiedTemplateMediaKind | "";
  readonly onColorFilterChange: (next: UnifiedColorMode | "all") => void;
  readonly onCategoryFilterChange: (next: UnifiedTemplateCategoryId | "") => void;
  readonly onWidthFilterChange: (next: TemplateWidthGroup | "all") => void;
  readonly onMediaFilterChange: (next: UnifiedTemplateMediaKind | "") => void;
}

export function TemplateLibraryFilterBar({
  showBuiltinFilters,
  deviceMaxColorMode,
  colorFilter,
  categoryFilter,
  widthFilter,
  mediaFilter,
  onColorFilterChange,
  onCategoryFilterChange,
  onWidthFilterChange,
  onMediaFilterChange,
}: TemplateLibraryFilterBarProps) {
  return (
    <div className={styles.filterBar}>
      <div className={styles.filterRow}>
        <span className={styles.filterLabel}>{t("uLib.tpl.filterColor")}</span>
        <div className={styles.chipGroup}>
          <button
            type="button"
            className={styles.chip}
            aria-pressed={colorFilter === "all"}
            data-testid="tpl-filter-color-all"
            onClick={() => onColorFilterChange("all")}
          >
            {t("uLib.all")}
          </button>
          {UNIFIED_COLOR_MODES.map((mode) => {
            const exceeds = exceedsColorMode(mode, deviceMaxColorMode);
            return (
              <button
                key={mode}
                type="button"
                className={exceeds ? `${styles.chip} ${styles.chipWarn}` : styles.chip}
                aria-pressed={colorFilter === mode}
                data-testid={`tpl-filter-color-${mode}`}
                data-exceeds-device={String(exceeds)}
                title={exceeds ? t("uLib.exceedsDeviceTip") : undefined}
                onClick={() => onColorFilterChange(mode)}
              >
                <span className={colorModeDotClass(mode)} />
                <span>{t(`colorMode.${mode}`)}</span>
                {exceeds && <span className={styles.warnTag}>{t("uLib.exceedsDevice")}</span>}
              </button>
            );
          })}
        </div>

        {showBuiltinFilters && (
          <label className={styles.mediaFilterWrap} title={t("uLib.tpl.filterMediaTip")}>
            <span className={styles.filterLabelIcon}>
              <LibraryIcon name="media" size={13} />
              <span>{t("uLib.tpl.filterMedia")}</span>
            </span>
            <select
              className={styles.mediaSelect}
              aria-label={t("uLib.tpl.filterMedia")}
              title={t("uLib.tpl.filterMediaTip")}
              data-testid="tpl-filter-media"
              value={mediaFilter}
              onChange={(e) => onMediaFilterChange(e.target.value as UnifiedTemplateMediaKind | "")}
            >
              <option value="">{t("uLib.tpl.media.current")}</option>
              {TEMPLATE_MEDIA_FILTER_OPTIONS.map((kind) => (
                <option key={kind} value={kind}>
                  {t(`uLib.tpl.media.${kind}`)}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>

      {showBuiltinFilters && (
        <>
          <div className={styles.filterRow}>
            <span className={styles.filterLabel}>{t("uLib.tpl.filterCategory")}</span>
            <div className={styles.chipGroup}>
              <button
                type="button"
                className={styles.chip}
                aria-pressed={categoryFilter === ""}
                data-testid="tpl-filter-cat-all"
                onClick={() => onCategoryFilterChange("")}
              >
                {t("uLib.all")}
              </button>
              {UNIFIED_TEMPLATE_CATEGORIES.map((cat) => (
                <button
                  key={cat.id}
                  type="button"
                  className={styles.chip}
                  aria-pressed={categoryFilter === cat.id}
                  data-testid={`tpl-filter-cat-${cat.id}`}
                  onClick={() => onCategoryFilterChange(cat.id)}
                >
                  {t(cat.labelKey)}
                </button>
              ))}
            </div>
          </div>

          <div className={styles.filterRow}>
            <span className={styles.filterLabel}>{t("uLib.tpl.filterWidth")}</span>
            <div className={styles.chipGroup}>
              <button
                type="button"
                className={styles.chip}
                aria-pressed={widthFilter === "all"}
                data-testid="tpl-filter-width-all"
                onClick={() => onWidthFilterChange("all")}
              >
                {t("uLib.all")}
              </button>
              {WIDTH_FILTER_OPTIONS.map((w) => (
                <button
                  key={String(w)}
                  type="button"
                  className={styles.chip}
                  aria-pressed={widthFilter === w}
                  data-testid={`tpl-filter-width-${String(w)}`}
                  onClick={() => onWidthFilterChange(w)}
                >
                  {w === DIE_CUT_GROUP ? t("uLib.dieCut") : t("uLib.tapeMm", { width: w })}
                </button>
              ))}
            </div>
          </div>
        </>
      )}
    </div>
  );
}
