import { useMemo, useState } from "react";
import {
  isStickerAvailableInMode,
  listUnifiedStickers,
  resolveUnifiedStickerPalette,
  STICKER_CATEGORIES,
  type StickerCategory,
  type StickerDef,
} from "../../assets/unified-catalog.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  selectUnifiedCanvas,
  selectUnifiedColorMode,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { Icon, VectorPreview } from "../../ui/index.ts";
import styles from "./LibraryDrawers.module.css";
import type { LibraryColorModeTransitionRequest } from "./library-types.ts";

export interface StickersDrawerProps {
  readonly store?: UnifiedEditorStoreApi;
  /** When set, clicking a sticker replaces this existing sticker object instead of inserting a new one. */
  readonly replaceObjectId?: string | null;
  readonly onApplied?: (stickerId: string) => void;
  readonly onRequestColorModeChange?: (request: LibraryColorModeTransitionRequest) => void;
  readonly onError?: (message: string) => void;
}

export function StickersDrawer({
  store = unifiedEditorStore,
  replaceObjectId = null,
  onApplied,
  onRequestColorModeChange,
  onError,
}: StickersDrawerProps) {
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const [category, setCategory] = useState<StickerCategory | "">("");
  const [query, setQuery] = useState("");

  const available = isStickerAvailableInMode(colorMode);

  const items = useMemo(
    () =>
      listUnifiedStickers({
        colorMode,
        category: category || undefined,
        query: query || undefined,
        resolveLabel: (key) => t(key),
      }),
    [colorMode, category, query],
  );

  const handleSelectSticker = (sticker: StickerDef) => {
    const label = t(sticker.labelKey);
    if (replaceObjectId) {
      const res = store.getState().updateObject(replaceObjectId, {
        sticker_id: sticker.id,
        palette_overrides: {},
        name: label,
      });
      if (!res.ok) {
        onError?.(translateUnifiedStoreError(res.code));
        return;
      }
      onApplied?.(sticker.id);
      return;
    }

    const safeW = Math.max(4, canvas.width_mm - canvas.margins_mm.left - canvas.margins_mm.right);
    const safeH = Math.max(4, canvas.height_mm - canvas.margins_mm.top - canvas.margins_mm.bottom);
    const size = Number(Math.max(4, Math.min(16, safeW * 0.65, safeH * 0.75)).toFixed(2));
    const res = store.getState().createAndAddObject(
      "sticker",
      {
        sticker_id: sticker.id,
        name: label,
        x_mm: Number((canvas.margins_mm.left + (safeW - size) / 2).toFixed(2)),
        y_mm: Number((canvas.margins_mm.top + (safeH - size) / 2).toFixed(2)),
        width_mm: size,
        height_mm: size,
        palette_overrides: {},
      },
      { select: true },
    );
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    onApplied?.(sticker.id);
  };

  if (!available) {
    return (
      <div className={styles.drawerBody} data-testid="drawer-stickers" data-color-mode={colorMode}>
        <div className={styles.drawerHeader}>
          <h3 className={styles.drawerTitle}>{t("uLib.drawer.stickers")}</h3>
        </div>
        <div className={styles.gateBox} data-testid="drawer-stickers-mono-gate">
          <p className={styles.mutedText}>{t("uLib.sticker.monoGate")}</p>
          {onRequestColorModeChange && (
            <button
              type="button"
              className={`${styles.btn} ${styles.btnPrimary}`}
              data-testid="drawer-stickers-upgrade-mode"
              onClick={() =>
                onRequestColorModeChange({
                  source: "drawer",
                  previousMode: colorMode,
                  targetMode: "bicolor_black_red",
                  exceedsDevice: false,
                })
              }
            >
              {t("uLib.upgradeMode")}
            </button>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className={styles.drawerBody} data-testid="drawer-stickers" data-color-mode={colorMode}>
      <div className={styles.drawerHeader}>
        <h3 className={styles.drawerTitle}>
          {replaceObjectId ? t("uLib.sticker.replaceTitle") : t("uLib.drawer.stickers")}
        </h3>
      </div>

      <div className={styles.searchWrap}>
        <Icon name="search" size={14} className={styles.searchIcon} />
        <input
          type="search"
          className={styles.searchInput}
          placeholder={t("uLib.sticker.search")}
          aria-label={t("uLib.sticker.search")}
          data-testid="drawer-sticker-search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>

      <div className={styles.chipRow}>
        <button
          type="button"
          className={styles.chip}
          aria-pressed={category === ""}
          data-testid="drawer-sticker-cat-all"
          onClick={() => setCategory("")}
        >
          {t("uLib.all")}
        </button>
        {STICKER_CATEGORIES.map((cat) => (
          <button
            key={cat}
            type="button"
            className={styles.chip}
            aria-pressed={category === cat}
            data-testid={`drawer-sticker-cat-${cat}`}
            onClick={() => setCategory(cat)}
          >
            {t(`assets.category.${cat}`)}
          </button>
        ))}
      </div>

      {items.length === 0 ? (
        <p className={styles.mutedText}>{t("uLib.noMatches")}</p>
      ) : (
        <div className={styles.threeColGrid} data-testid="drawer-sticker-grid">
          {items.map((sticker) => (
            <button
              key={sticker.id}
              type="button"
              className={styles.assetTile}
              title={t(sticker.labelKey)}
              data-testid={`drawer-sticker-${sticker.id}`}
              onClick={() => handleSelectSticker(sticker)}
            >
              <VectorPreview
                viewBoxWidth={sticker.box.width}
                viewBoxHeight={sticker.box.height}
                paths={sticker.paths}
                palette={resolveUnifiedStickerPalette(sticker, colorMode)}
                width={32}
                height={32}
              />
              <span className={styles.tileLabel}>{t(sticker.labelKey)}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
