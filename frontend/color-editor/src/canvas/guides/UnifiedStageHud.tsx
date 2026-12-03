import { t } from "../../i18n/index.ts";
import type { UnifiedGroupNode } from "../../model/index.ts";
import type { TapePreviewState } from "../../shared-mono/editor-tape-preview.ts";
import styles from "./UnifiedStageHud.module.css";

export interface UnifiedStageHudProps {
  readonly breadcrumb: readonly UnifiedGroupNode[];
  readonly tapePreview: TapePreviewState;
  readonly onSelectGroupScope: (groupId: string | null) => void;
}

export function UnifiedStageHud({
  breadcrumb,
  tapePreview,
  onSelectGroupScope,
}: UnifiedStageHudProps) {
  if (breadcrumb.length === 0 && !tapePreview.active) {
    return null;
  }

  return (
    <div className={styles.floatingBar}>
      {breadcrumb.length > 0 && (
        <nav
          className={styles.groupBreadcrumb}
          data-testid="group-editing-breadcrumb"
          aria-label={t("canvas.group.editingAria")}
        >
          <button
            type="button"
            className={styles.crumbButton}
            data-testid="group-crumb-root"
            onClick={() => onSelectGroupScope(null)}
          >
            {t("canvas.group.root")}
          </button>
          {breadcrumb.map((grp, idx) => {
            const isLast = idx === breadcrumb.length - 1;
            return (
              <span key={grp.id}>
                <span className={styles.crumbSep}>/</span>
                {isLast ? (
                  <span className={styles.crumbCurrent}>{grp.name}</span>
                ) : (
                  <button
                    type="button"
                    className={styles.crumbButton}
                    onClick={() => onSelectGroupScope(grp.id)}
                  >
                    {grp.name}
                  </button>
                )}
              </span>
            );
          })}
          <button
            type="button"
            className={styles.exitGroupBtn}
            data-testid="group-editing-exit"
            title={t("canvas.group.exitTip")}
            onClick={() => onSelectGroupScope(null)}
          >
            {t("canvas.group.exit")}
          </button>
        </nav>
      )}

      {tapePreview.active && (
        <output
          className={styles.tapeBadge}
          data-testid="tape-preview-badge"
          aria-label={t("canvas.tapePreview.aria")}
        >
          <span
            className={styles.tapeSwatch}
            style={{
              backgroundColor: tapePreview.isClear ? "#e2e8f0" : tapePreview.tapeRgb,
              color: tapePreview.inkRgb,
            }}
          >
            A
          </span>
          <span>{tapePreview.label || t("canvas.tapePreview.badge")}</span>
        </output>
      )}
    </div>
  );
}
