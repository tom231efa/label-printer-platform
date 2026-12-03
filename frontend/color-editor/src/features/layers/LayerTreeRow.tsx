import {
  type CSSProperties,
  type DragEvent,
  type KeyboardEvent,
  type MouseEvent,
  useEffect,
  useRef,
} from "react";
import { t } from "../../i18n/index.ts";
import { UNIFIED_MAX_OBJECT_NAME_LENGTH } from "../../model/index.ts";
import { Icon } from "../../ui/index.ts";
import { CustomLayerIcon, LayerObjectIcon, TableCellKindIcon } from "./LayerIcons.tsx";
import {
  type DropIndicatorState,
  type FlattenedLayerRow,
  resolveGroupDisplayName,
  resolveTableCellDisplayName,
  resolveTableDisplayName,
  resolveUnifiedObjectDisplayName,
} from "./layer-tree-utils.ts";
import styles from "./UnifiedLayersPanel.module.css";

export interface LayerTreeRowProps {
  readonly row: FlattenedLayerRow;
  readonly isSelected: boolean;
  readonly isAncestorSelected: boolean;
  readonly isEditingGroup: boolean;
  readonly hasSelectedDescendant: boolean;
  readonly isFocused: boolean;
  readonly isRenaming: boolean;
  readonly renameDraft: string;
  readonly isDragging: boolean;
  readonly dropIndicator: DropIndicatorState | null;
  readonly registerRowRef: (key: string, el: HTMLDivElement | null) => void;
  readonly onSelect: (row: FlattenedLayerRow, e: MouseEvent) => void;
  readonly onContextMenu?: (row: FlattenedLayerRow, e: MouseEvent<HTMLDivElement>) => void;
  readonly onDoubleClickRow: (row: FlattenedLayerRow) => void;
  readonly onStartRename: (row: FlattenedLayerRow) => void;
  readonly onRenameDraftChange: (value: string) => void;
  readonly onCommitRename: (row: FlattenedLayerRow) => void;
  readonly onCancelRename: () => void;
  readonly onToggleCollapse: (row: Extract<FlattenedLayerRow, { kind: "group" | "table" }>) => void;
  readonly onToggleVisible: (
    row: Extract<FlattenedLayerRow, { kind: "group" | "table" | "object" }>,
  ) => void;
  readonly onToggleLocked: (
    row: Extract<FlattenedLayerRow, { kind: "group" | "table" | "object" }>,
  ) => void;
  readonly onDragStart: (
    row: Extract<FlattenedLayerRow, { kind: "group" | "table" | "object" }>,
    e: DragEvent<HTMLDivElement>,
  ) => void;
  readonly onDragOver: (row: FlattenedLayerRow, e: DragEvent<HTMLDivElement>) => void;
  readonly onDragLeave: (row: FlattenedLayerRow, e: DragEvent<HTMLDivElement>) => void;
  readonly onDrop: (row: FlattenedLayerRow, e: DragEvent<HTMLDivElement>) => void;
  readonly onDragEnd: () => void;
  readonly onKeyDown: (row: FlattenedLayerRow, e: KeyboardEvent<HTMLDivElement>) => void;
}

function getRowDisplayName(row: FlattenedLayerRow): string {
  switch (row.kind) {
    case "group":
      return resolveGroupDisplayName(row.group);
    case "table":
      return resolveTableDisplayName(row.table);
    case "table-cell":
      return resolveTableCellDisplayName(row.cell);
    case "object":
      return resolveUnifiedObjectDisplayName(row.object);
  }
}

export function LayerTreeRow({
  row,
  isSelected,
  isAncestorSelected,
  isEditingGroup,
  hasSelectedDescendant,
  isFocused,
  isRenaming,
  renameDraft,
  isDragging,
  dropIndicator,
  registerRowRef,
  onSelect,
  onContextMenu,
  onDoubleClickRow,
  onStartRename,
  onRenameDraftChange,
  onCommitRename,
  onCancelRename,
  onToggleCollapse,
  onToggleVisible,
  onToggleLocked,
  onDragStart,
  onDragOver,
  onDragLeave,
  onDrop,
  onDragEnd,
  onKeyDown,
}: LayerTreeRowProps) {
  const renameInputRef = useRef<HTMLInputElement | null>(null);
  const renameCancelledRef = useRef(false);

  useEffect(() => {
    if (isRenaming && renameInputRef.current) {
      renameCancelledRef.current = false;
      renameInputRef.current.focus();
      renameInputRef.current.select();
    }
  }, [isRenaming]);

  const displayName = getRowDisplayName(row);
  const isExpandable = row.kind === "group" || row.kind === "table";
  const isDraggable = row.kind !== "table-cell" && !isRenaming;
  const isDropTarget = dropIndicator !== null && dropIndicator.rowKey === row.key;

  const dropClass = isDropTarget
    ? dropIndicator.forbidden
      ? styles.rowDropForbidden
      : dropIndicator.position === "above"
        ? styles.rowDropAbove
        : dropIndicator.position === "below"
          ? styles.rowDropBelow
          : styles.rowDropInside
    : "";

  const rowClasses = [
    styles.row,
    row.kind === "table-cell" ? styles.rowCell : "",
    isSelected ? styles.rowSelected : "",
    !isSelected && isAncestorSelected ? styles.rowAncestorSelected : "",
    isEditingGroup ? styles.rowEditingGroup : "",
    hasSelectedDescendant ? styles.rowHasSelectedDescendant : "",
    !row.effectiveVisible ? styles.rowHidden : "",
    row.effectiveLocked ? styles.rowLocked : "",
    isDragging ? styles.rowDragging : "",
    dropClass,
  ]
    .filter(Boolean)
    .join(" ");

  const depthStyle = { "--layer-depth": row.depth } as CSSProperties;
  const testIdSuffix = row.kind === "table-cell" ? row.key : row.id;

  const indentLevels = row.depth > 0 ? Array.from({ length: row.depth }, (_, idx) => idx) : [];

  return (
    <div
      ref={(el) => registerRowRef(row.key, el)}
      role="treeitem"
      tabIndex={isFocused ? 0 : -1}
      aria-level={row.depth + 1}
      aria-selected={isSelected}
      aria-expanded={isExpandable ? !row.collapsed : undefined}
      className={rowClasses}
      style={depthStyle}
      draggable={isDraggable}
      data-testid={`layer-row-${testIdSuffix}`}
      data-layer-kind={row.kind}
      data-layer-depth={row.depth}
      data-effective-visible={row.effectiveVisible ? "true" : "false"}
      data-effective-locked={row.effectiveLocked ? "true" : "false"}
      data-inherited-hidden={row.kind !== "table-cell" && row.inheritedHidden ? "true" : "false"}
      data-inherited-locked={row.kind !== "table-cell" && row.inheritedLocked ? "true" : "false"}
      data-editing-group={isEditingGroup ? "true" : "false"}
      data-has-selected-descendant={hasSelectedDescendant ? "true" : "false"}
      data-drop-position={isDropTarget ? dropIndicator.position : undefined}
      data-drop-forbidden={isDropTarget && dropIndicator.forbidden ? "true" : undefined}
      onClick={(e) => onSelect(row, e)}
      onContextMenu={(e) => onContextMenu?.(row, e)}
      onDoubleClick={() => {
        if (!isRenaming) onDoubleClickRow(row);
      }}
      onKeyDown={(e) => onKeyDown(row, e)}
      onDragStart={(e) => {
        if (row.kind !== "table-cell" && !isRenaming) {
          onDragStart(row, e);
        }
      }}
      onDragOver={(e) => onDragOver(row, e)}
      onDragLeave={(e) => onDragLeave(row, e)}
      onDrop={(e) => onDrop(row, e)}
      onDragEnd={onDragEnd}
    >
      {indentLevels.length > 0 && (
        <span className={styles.indentGuides} aria-hidden="true">
          {indentLevels.map((lvl) => (
            <span key={lvl} className={styles.indentGuide} style={{ left: `${12 + lvl * 14}px` }} />
          ))}
        </span>
      )}

      {isExpandable ? (
        <button
          type="button"
          tabIndex={-1}
          className={styles.chevronBtn}
          title={row.collapsed ? t("layers.expandGroup") : t("layers.collapseGroup")}
          aria-label={row.collapsed ? t("layers.expandGroup") : t("layers.collapseGroup")}
          data-testid={`layer-toggle-${row.id}`}
          onClick={(e) => {
            e.stopPropagation();
            onToggleCollapse(row);
          }}
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <CustomLayerIcon name={row.collapsed ? "chevronRight" : "chevronDown"} size={13} />
        </button>
      ) : (
        <span className={styles.chevronSpacer} aria-hidden="true" />
      )}

      <span
        className={[
          styles.rowIcon,
          row.kind === "group" ? styles.rowIconGroup : "",
          row.kind === "table" ? styles.rowIconTable : "",
        ]
          .filter(Boolean)
          .join(" ")}
        aria-hidden="true"
        data-testid={`layer-icon-${testIdSuffix}`}
      >
        {row.kind === "group" && (
          <CustomLayerIcon name={row.collapsed ? "folderClosed" : "folderOpen"} size={14} />
        )}
        {row.kind === "table" && <CustomLayerIcon name="table" size={14} />}
        {row.kind === "table-cell" && <TableCellKindIcon kind={row.cell.kind} size={13} />}
        {row.kind === "object" && <LayerObjectIcon object={row.object} size={14} />}
      </span>

      {isRenaming ? (
        <input
          ref={renameInputRef}
          type="text"
          maxLength={UNIFIED_MAX_OBJECT_NAME_LENGTH}
          className={styles.renameInput}
          aria-label={t("layers.rename")}
          data-testid={`layer-rename-input-${testIdSuffix}`}
          value={renameDraft}
          onChange={(e) => onRenameDraftChange(e.target.value)}
          onClick={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          onBlur={() => {
            if (!renameCancelledRef.current) {
              onCommitRename(row);
            }
          }}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") {
              e.preventDefault();
              renameCancelledRef.current = true;
              onCommitRename(row);
            } else if (e.key === "Escape") {
              e.preventDefault();
              renameCancelledRef.current = true;
              onCancelRename();
            }
          }}
        />
      ) : (
        <button
          type="button"
          tabIndex={-1}
          className={
            row.kind === "group" ? `${styles.nameBtn} ${styles.nameBtnGroup}` : styles.nameBtn
          }
          title={displayName}
          data-testid={`layer-name-${testIdSuffix}`}
          onDoubleClick={(e) => {
            if (row.kind === "table-cell") return;
            e.stopPropagation();
            onStartRename(row);
          }}
        >
          {displayName}
        </button>
      )}

      {!isRenaming && row.kind === "group" && (
        <span className={styles.countBadge} data-testid={`layer-count-${row.id}`}>
          {row.memberCount}
        </span>
      )}

      {!isRenaming && row.kind === "table" && (
        <span className={styles.countBadge} data-testid={`layer-count-${row.id}`}>
          {row.table.rows}×{row.table.columns}
        </span>
      )}

      {row.kind !== "table-cell" && !isRenaming && (
        <div className={styles.rowActions}>
          <button
            type="button"
            tabIndex={-1}
            className={[
              styles.rowActionBtn,
              !row.ownVisible ? styles.rowActionBtnActive : "",
              row.inheritedHidden && row.ownVisible ? styles.rowActionBtnInherited : "",
            ]
              .filter(Boolean)
              .join(" ")}
            title={row.ownVisible ? t("layers.hide") : t("layers.show")}
            aria-label={row.ownVisible ? t("layers.hide") : t("layers.show")}
            aria-pressed={!row.ownVisible}
            data-testid={`layer-vis-${row.id}`}
            data-own-visible={row.ownVisible ? "true" : "false"}
            onClick={(e) => {
              e.stopPropagation();
              onToggleVisible(row);
            }}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            <Icon name={row.ownVisible ? "eye" : "eyeOff"} size={13} />
          </button>

          <button
            type="button"
            tabIndex={-1}
            className={[
              styles.rowActionBtn,
              row.ownLocked ? styles.rowActionBtnActive : "",
              row.inheritedLocked && !row.ownLocked ? styles.rowActionBtnInherited : "",
            ]
              .filter(Boolean)
              .join(" ")}
            title={row.ownLocked ? t("layers.unlock") : t("layers.lock")}
            aria-label={row.ownLocked ? t("layers.unlock") : t("layers.lock")}
            aria-pressed={row.ownLocked}
            data-testid={`layer-lock-${row.id}`}
            data-own-locked={row.ownLocked ? "true" : "false"}
            onClick={(e) => {
              e.stopPropagation();
              onToggleLocked(row);
            }}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            <Icon name={row.effectiveLocked ? "lock" : "unlock"} size={13} />
          </button>
        </div>
      )}
    </div>
  );
}
