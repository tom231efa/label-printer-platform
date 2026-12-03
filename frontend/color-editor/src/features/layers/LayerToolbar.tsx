import { t } from "../../i18n/index.ts";
import type { GroupZOrderDirection, UnifiedGroupNode } from "../../model/index.ts";
import { Icon, NoticeBanner } from "../../ui/index.ts";
import { CustomLayerIcon } from "./LayerIcons.tsx";
import { resolveGroupDisplayName } from "./layer-tree-utils.ts";
import styles from "./UnifiedLayersPanel.module.css";

export interface LayerToolbarProps {
  readonly canGroup: boolean;
  readonly canUngroup: boolean;
  readonly canRename: boolean;
  readonly canReorder: boolean;
  readonly canDelete: boolean;
  readonly breadcrumb: readonly UnifiedGroupNode[];
  readonly feedback: string | null;
  readonly onGroup: () => void;
  readonly onUngroup: () => void;
  readonly onRename: () => void;
  readonly onMoveZOrder: (direction: GroupZOrderDirection) => void;
  readonly onDelete: () => void;
  readonly onCollapsePanel: () => void;
  readonly onExitAllGroupEdits: () => void;
  readonly onEnterGroupScope: (groupId: string) => void;
  readonly onExitOneGroupEdit: () => void;
  readonly onDismissFeedback: () => void;
}

export function LayerToolbar({
  canGroup,
  canUngroup,
  canRename,
  canReorder,
  canDelete,
  breadcrumb,
  feedback,
  onGroup,
  onUngroup,
  onRename,
  onMoveZOrder,
  onDelete,
  onCollapsePanel,
  onExitAllGroupEdits,
  onEnterGroupScope,
  onExitOneGroupEdit,
  onDismissFeedback,
}: LayerToolbarProps) {
  return (
    <>
      <div className={styles.header}>
        <span className={styles.headerTitle}>
          <Icon name="layers" size={14} />
          <span>{t("layers.title")}</span>
        </span>
        <div className={styles.headerActions}>
          <button
            type="button"
            className={styles.toolBtn}
            title={t("layers.collapsePanel")}
            aria-label={t("layers.collapsePanel")}
            data-testid="layers-collapse-panel"
            onClick={onCollapsePanel}
          >
            <CustomLayerIcon name="collapseLeft" size={15} />
          </button>
        </div>
      </div>

      <div className={styles.toolbar} role="toolbar" aria-label={t("layers.title")}>
        <div className={styles.toolbarGroup}>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canGroup}
            title={t("layers.group")}
            aria-label={t("layers.group")}
            data-testid="layers-action-group"
            onClick={onGroup}
          >
            <CustomLayerIcon name="groupCreate" size={15} />
          </button>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canUngroup}
            title={t("layers.ungroup")}
            aria-label={t("layers.ungroup")}
            data-testid="layers-action-ungroup"
            onClick={onUngroup}
          >
            <CustomLayerIcon name="groupUngroup" size={15} />
          </button>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canRename}
            title={t("layers.rename")}
            aria-label={t("layers.rename")}
            data-testid="layers-action-rename"
            onClick={onRename}
          >
            <Icon name="rename" size={14} />
          </button>
        </div>

        <span className={styles.toolbarDivider} aria-hidden="true" />

        <div className={styles.toolbarGroup}>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canReorder}
            title={t("layers.moveFront")}
            aria-label={t("layers.moveFront")}
            data-testid="layers-action-front"
            onClick={() => onMoveZOrder("front")}
          >
            <Icon name="front" size={14} />
          </button>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canReorder}
            title={t("layers.moveForward")}
            aria-label={t("layers.moveForward")}
            data-testid="layers-action-forward"
            onClick={() => onMoveZOrder("forward")}
          >
            <Icon name="forward" size={14} />
          </button>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canReorder}
            title={t("layers.moveBackward")}
            aria-label={t("layers.moveBackward")}
            data-testid="layers-action-backward"
            onClick={() => onMoveZOrder("backward")}
          >
            <Icon name="backward" size={14} />
          </button>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canReorder}
            title={t("layers.moveBack")}
            aria-label={t("layers.moveBack")}
            data-testid="layers-action-back"
            onClick={() => onMoveZOrder("back")}
          >
            <Icon name="back" size={14} />
          </button>
        </div>

        <span className={styles.toolbarDivider} aria-hidden="true" />

        <div className={styles.toolbarGroup}>
          <button
            type="button"
            className={styles.toolBtn}
            disabled={!canDelete}
            title={t("layers.delete")}
            aria-label={t("layers.delete")}
            data-testid="layers-action-delete"
            onClick={onDelete}
          >
            <Icon name="trash" size={14} />
          </button>
        </div>
      </div>

      {breadcrumb.length > 0 && (
        <nav
          className={styles.breadcrumb}
          aria-label={t("layers.breadcrumbAria")}
          data-testid="layers-editing-breadcrumb"
        >
          <div className={styles.crumbList}>
            <button
              type="button"
              className={styles.crumbBtn}
              data-testid="layers-crumb-root"
              onClick={onExitAllGroupEdits}
            >
              {t("layers.rootScope")}
            </button>
            {breadcrumb.map((group, idx) => {
              const isCurrent = idx === breadcrumb.length - 1;
              const label = resolveGroupDisplayName(group);
              return (
                <span key={group.id} className={styles.toolbarGroup}>
                  <span className={styles.crumbSep} aria-hidden="true">
                    /
                  </span>
                  <button
                    type="button"
                    className={
                      isCurrent ? `${styles.crumbBtn} ${styles.crumbActive}` : styles.crumbBtn
                    }
                    title={label}
                    aria-current={isCurrent ? "location" : undefined}
                    data-testid={`layers-crumb-${group.id}`}
                    onClick={() => {
                      if (!isCurrent) onEnterGroupScope(group.id);
                    }}
                  >
                    {label}
                  </button>
                </span>
              );
            })}
          </div>
          <button
            type="button"
            className={styles.toolBtn}
            title={t("layers.exitGroup")}
            aria-label={t("layers.exitGroup")}
            data-testid="layers-exit-group"
            onClick={onExitOneGroupEdit}
          >
            <CustomLayerIcon name="groupExit" size={14} />
          </button>
        </nav>
      )}

      {feedback && (
        <NoticeBanner
          compact
          tone="error"
          role="status"
          message={feedback}
          dismissible
          onDismiss={onDismissFeedback}
          dismissTestId="layers-feedback-dismiss"
          testId="layers-feedback"
        />
      )}
    </>
  );
}
