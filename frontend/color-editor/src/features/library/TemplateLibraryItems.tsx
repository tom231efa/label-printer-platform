import { memo } from "react";
import type {
  SymbolLibraryLike,
  TemplateRef,
  UnifiedTemplateMeta,
} from "../../assets/unified-catalog.ts";
import type { UnifiedTemplateListItem } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import { LibraryIcon } from "./LibraryIcons.tsx";
import styles from "./LibraryModals.module.css";
import {
  exceedsColorMode,
  formatItemDimensions,
  formatShortTimestamp,
  inferItemColorMode,
  resolveItemEditorKind,
  resolveItemSchemaVersion,
} from "./library-types.ts";
import { BuiltinTemplateThumb } from "./TemplateThumbSvg.tsx";
import type { ThumbBarcodeMetricsLoader } from "./useThumbBarcodeMetrics.ts";

export function colorModeDotClass(mode: UnifiedColorMode): string {
  if (mode === "monochrome") return `${styles.modeDot} ${styles.modeDotMono}`;
  if (mode === "bicolor_black_red") return `${styles.modeDot} ${styles.modeDotBicolor}`;
  return `${styles.modeDot} ${styles.modeDotFull}`;
}

export interface BuiltinTemplateCardProps {
  readonly meta: UnifiedTemplateMeta;
  readonly monoDoc?: UnifiedDocument | null;
  readonly barcodeLoader?: ThumbBarcodeMetricsLoader | null;
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly symbolLoading?: boolean;
  readonly isFavorite: boolean;
  readonly deviceMaxColorMode: UnifiedColorMode | null;
  readonly disabled: boolean;
  readonly onOpen: (meta: UnifiedTemplateMeta) => void;
  readonly onToggleFavorite: (ref: TemplateRef) => void;
}

export const BuiltinTemplateCard = memo(function BuiltinTemplateCard({
  meta,
  monoDoc = null,
  barcodeLoader = null,
  symbolLibrary = null,
  symbolLoading = false,
  isFavorite,
  deviceMaxColorMode,
  disabled,
  onOpen,
  onToggleFavorite,
}: BuiltinTemplateCardProps) {
  const displayName = meta.labelKey ? t(meta.labelKey) : meta.name;
  const exceeds = exceedsColorMode(meta.colorMode, deviceMaxColorMode);
  const favLabel = isFavorite ? t("uLib.tpl.unfavorite") : t("uLib.tpl.favorite");
  const sizeText = meta.dieCutSizeMm
    ? `${t("uLib.dieCut")} ${t("uLib.sizeMm", { width: meta.dieCutSizeMm[0], height: meta.dieCutSizeMm[1] })}`
    : meta.tapeWidthMm !== null
      ? t("uLib.tapeMm", { width: meta.tapeWidthMm })
      : t("uLib.sizeMm", { width: meta.widthMm, height: meta.heightMm });

  return (
    <div
      className={styles.card}
      data-testid={`tpl-builtin-card-${meta.id}`}
      data-color-mode={meta.colorMode}
      data-exceeds-device={String(exceeds)}
    >
      <button
        type="button"
        className={styles.cardThumbBtn}
        disabled={disabled}
        data-testid={`tpl-builtin-open-${meta.id}`}
        onClick={() => onOpen(meta)}
      >
        <BuiltinTemplateThumb
          meta={meta}
          documentOverride={monoDoc}
          barcodeLoader={barcodeLoader}
          symbolLibrary={symbolLibrary}
          symbolLoading={symbolLoading}
          className={styles.thumbSvg}
        />
      </button>
      <div className={styles.cardBody}>
        <div className={styles.cardTopRow}>
          <span className={styles.cardTitle} title={displayName}>
            {displayName}
          </span>
          <button
            type="button"
            className={
              isFavorite ? `${styles.iconBtn} ${styles.iconBtnStarActive}` : styles.iconBtn
            }
            aria-label={favLabel}
            title={favLabel}
            aria-pressed={isFavorite}
            data-testid={`tpl-fav-builtin-${meta.id}`}
            onClick={() => onToggleFavorite({ kind: "builtin", id: meta.id })}
          >
            <LibraryIcon name={isFavorite ? "starFilled" : "star"} size={14} />
          </button>
        </div>
        <div className={styles.cardMetaRow}>
          <span className={styles.badge}>
            <span className={colorModeDotClass(meta.colorMode)} />
            <span>{t(`colorMode.${meta.colorMode}`)}</span>
          </span>
          {exceeds && (
            <span
              className={styles.warnTag}
              title={t("uLib.exceedsDeviceTip")}
              data-testid={`tpl-exceeds-${meta.id}`}
            >
              {t("uLib.exceedsDevice")}
            </span>
          )}
          <span className={styles.badge}>{sizeText}</span>
          {meta.fields.length > 0 && (
            <span className={styles.badge}>
              {t("uLib.tpl.fieldsBadge", { count: meta.fields.length })}
            </span>
          )}
        </div>
      </div>
    </div>
  );
});

export interface UserTemplateRowProps {
  readonly item: UnifiedTemplateListItem;
  readonly isFavorite: boolean;
  readonly deviceMaxColorMode: UnifiedColorMode | null;
  readonly disabled: boolean;
  readonly canDelete: boolean;
  readonly confirmingDelete: boolean;
  readonly onOpen: (item: UnifiedTemplateListItem) => void;
  readonly onToggleFavorite: (ref: TemplateRef) => void;
  readonly onStartDelete: (id: string) => void;
  readonly onCancelDelete: () => void;
  readonly onConfirmDelete: (item: UnifiedTemplateListItem) => void;
}

export function UserTemplateRow({
  item,
  isFavorite,
  deviceMaxColorMode,
  disabled,
  canDelete,
  confirmingDelete,
  onOpen,
  onToggleFavorite,
  onStartDelete,
  onCancelDelete,
  onConfirmDelete,
}: UserTemplateRowProps) {
  const mode = inferItemColorMode(item);
  const editorKind = resolveItemEditorKind(item);
  const schemaVer = resolveItemSchemaVersion(item);
  const exceeds = exceedsColorMode(mode, deviceMaxColorMode);
  const dimText = formatItemDimensions(item.summary);
  const timeText = formatShortTimestamp(item.updated_at);

  return (
    <div
      className={styles.listRow}
      data-testid={`tpl-user-row-${item.id}`}
      data-editor-kind={editorKind}
      data-exceeds-device={String(exceeds)}
    >
      <div className={styles.listMain}>
        <div className={styles.cardTopRow}>
          <span className={styles.cardTitle} title={item.name}>
            {item.name}
          </span>
        </div>
        <div className={styles.cardMetaRow}>
          <span className={styles.badge}>
            <span className={colorModeDotClass(mode)} />
            <span>{t(`colorMode.${mode}`)}</span>
          </span>
          {exceeds && (
            <span className={styles.warnTag} title={t("uLib.exceedsDeviceTip")}>
              {t("uLib.exceedsDevice")}
            </span>
          )}
          {schemaVer === 1 && (
            <span className={`${styles.badge} ${styles.badgeLegacy}`}>{t("uLib.legacyV1")}</span>
          )}
          {schemaVer === 2 && (
            <span className={`${styles.badge} ${styles.badgeLegacy}`}>{t("uLib.legacyV2")}</span>
          )}
          {dimText && <span className={styles.badge}>{dimText}</span>}
          {typeof item.summary?.objects === "number" && (
            <span className={styles.badge}>
              {t("uLib.objectsCount", { count: item.summary.objects })}
            </span>
          )}
          {timeText && <span className={styles.badge}>{timeText}</span>}
        </div>
      </div>

      <div className={styles.listActions}>
        <button
          type="button"
          className={isFavorite ? `${styles.iconBtn} ${styles.iconBtnStarActive}` : styles.iconBtn}
          aria-label={isFavorite ? t("uLib.tpl.unfavorite") : t("uLib.tpl.favorite")}
          title={isFavorite ? t("uLib.tpl.unfavorite") : t("uLib.tpl.favorite")}
          aria-pressed={isFavorite}
          data-testid={`tpl-fav-user-${item.id}`}
          onClick={() => onToggleFavorite({ kind: "user", id: item.id })}
        >
          <LibraryIcon name={isFavorite ? "starFilled" : "star"} size={14} />
        </button>
        <button
          type="button"
          className={`${styles.btn} ${styles.btnCompact} ${styles.btnPrimary}`}
          disabled={disabled}
          data-testid={`tpl-user-open-${item.id}`}
          onClick={() => onOpen(item)}
        >
          {t("uLib.open")}
        </button>
        {canDelete &&
          (confirmingDelete ? (
            <>
              <button
                type="button"
                className={`${styles.btn} ${styles.btnCompact} ${styles.btnDanger}`}
                disabled={disabled}
                data-testid={`tpl-user-confirm-delete-${item.id}`}
                onClick={() => onConfirmDelete(item)}
              >
                {t("uLib.confirmDelete")}
              </button>
              <button
                type="button"
                className={`${styles.btn} ${styles.btnCompact}`}
                onClick={onCancelDelete}
              >
                {t("uLib.cancel")}
              </button>
            </>
          ) : (
            <button
              type="button"
              className={`${styles.btn} ${styles.btnCompact} ${styles.btnDanger}`}
              disabled={disabled}
              data-testid={`tpl-user-delete-${item.id}`}
              onClick={() => onStartDelete(item.id)}
            >
              {t("uLib.delete")}
            </button>
          ))}
      </div>
    </div>
  );
}
