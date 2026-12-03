import { useCallback, useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  selectUnifiedCanRedo,
  selectUnifiedCanUndo,
  selectUnifiedDocument,
  selectUnifiedEditingGroupId,
  selectUnifiedLayerTree,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSelectedTableCell,
  selectUnifiedSelectedTableId,
  type UnifiedEditorStoreApi,
  type UnifiedMutationResult,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import {
  type CanvasContextMenuActionEvent,
  FloatingContextMenu,
} from "../../ui/context-menu/index.ts";
import { Icon } from "../../ui/index.ts";
import { CustomLayerIcon } from "./LayerIcons.tsx";
import { LayerToolbar } from "./LayerToolbar.tsx";
import { LayerTreeRow } from "./LayerTreeRow.tsx";
import {
  buildEditingGroupBreadcrumb,
  flattenVisibleLayerTree,
  groupHasSelectedDescendant,
  translateUnifiedLayerError,
} from "./layer-tree-utils.ts";
import styles from "./UnifiedLayersPanel.module.css";
import { useLayerContextMenu } from "./use-layer-context-menu.ts";
import { useLayerTreeActions } from "./use-layer-tree-actions.ts";
import { useLayerTreeDnd } from "./use-layer-tree-dnd.ts";
import { useLayerTreeKeyboard } from "./use-layer-tree-keyboard.ts";
import { useLayerTreeSelection } from "./use-layer-tree-selection.ts";

export interface UnifiedLayersPanelProps {
  /** Unified editor store instance; defaults to `unifiedEditorStore`. */
  readonly store?: UnifiedEditorStoreApi;
  /** Controlled collapsed state for the left panel. */
  readonly collapsed?: boolean;
  /** Initial collapsed state when uncontrolled (default: false). */
  readonly defaultCollapsed?: boolean;
  /** Called when the user toggles the collapse/expand rail button. */
  readonly onCollapsedChange?: (collapsed: boolean) => void;
  /** Optional toast/notification callback for concise errors (e.g. `TABLE_DROP_FORBIDDEN`). */
  readonly onNotify?: (message: string) => void;
  /** Alias for `onNotify` (compatible with legacy `LayersPanelProps.onError`). */
  readonly onError?: (message: string) => void;
  /** Optional quick-add callback shown in empty state if provided by shell. */
  readonly onRequestAddObject?: () => void;
  /** Optional shared app-level context-menu action handler (snippets, table edit, area align, aspect reset). */
  readonly onContextAction?: (event: CanvasContextMenuActionEvent) => void;
  readonly className?: string;
}

export function UnifiedLayersPanel({
  store = unifiedEditorStore,
  collapsed: controlledCollapsed,
  defaultCollapsed = false,
  onCollapsedChange,
  onNotify,
  onError,
  onRequestAddObject,
  onContextAction,
  className,
}: UnifiedLayersPanelProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const layerTree = useUnifiedEditorStore(selectUnifiedLayerTree, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const selectedGroupIds = useUnifiedEditorStore(selectUnifiedSelectedGroupIds, store);
  const editingGroupId = useUnifiedEditorStore(selectUnifiedEditingGroupId, store);
  const selectedTableId = useUnifiedEditorStore(selectUnifiedSelectedTableId, store);
  const selectedTableCell = useUnifiedEditorStore(selectUnifiedSelectedTableCell, store);
  const hasClipboard = useUnifiedEditorStore((s) => s.clipboard.objects.length > 0, store);
  const canUndo = useUnifiedEditorStore(selectUnifiedCanUndo, store);
  const canRedo = useUnifiedEditorStore(selectUnifiedCanRedo, store);

  const flatRows = useMemo(() => flattenVisibleLayerTree(layerTree, doc), [layerTree, doc]);
  const breadcrumb = useMemo(
    () => buildEditingGroupBreadcrumb(doc.groups, editingGroupId),
    [doc.groups, editingGroupId],
  );

  const [internalCollapsed, setInternalCollapsed] = useState(defaultCollapsed);
  const isCollapsed = controlledCollapsed ?? internalCollapsed;
  const setPanelCollapsed = useCallback(
    (next: boolean) => {
      if (controlledCollapsed === undefined) setInternalCollapsed(next);
      onCollapsedChange?.(next);
    },
    [controlledCollapsed, onCollapsedChange],
  );

  const [feedback, setFeedback] = useState<string | null>(null);
  const rowRefs = useRef<Map<string, HTMLDivElement>>(new Map());

  const reportFailure = useCallback(
    <T,>(res: UnifiedMutationResult<T>): boolean => {
      if (res.ok) {
        setFeedback(null);
        return true;
      }
      const msg = translateUnifiedLayerError(res.code);
      setFeedback(msg);
      (onNotify ?? onError)?.(msg);
      return false;
    },
    [onError, onNotify],
  );

  const registerRowRef = useCallback((key: string, el: HTMLDivElement | null) => {
    if (el) rowRefs.current.set(key, el);
    else rowRefs.current.delete(key);
  }, []);

  const selection = useLayerTreeSelection({
    store,
    doc,
    flatRows,
    selectedIds,
    selectedGroupIds,
    editingGroupId,
    selectedTableId,
    selectedTableCell,
    rowRefs,
  });

  const actions = useLayerTreeActions({
    store,
    doc,
    selectedIds,
    selectedGroupIds,
    getSelectedUnitBreakdown: selection.getSelectedUnitBreakdown,
    getSelectedTopIds: selection.getSelectedTopIds,
    reportFailure,
  });

  const menu = useLayerContextMenu({
    store,
    doc,
    selectedIds,
    selectedGroupIds,
    editingGroupId,
    hasClipboard,
    canUndo,
    canRedo,
    effectiveFocusedKey: selection.effectiveFocusedKey,
    singleRenameableRow: selection.singleRenameableRow,
    rowRefs,
    isRowSelected: selection.isRowSelected,
    selectSingleRow: selection.selectSingleRow,
    selectAllInCurrentScope: selection.selectAllInCurrentScope,
    setFocusedKey: selection.setFocusedKey,
    setAnchorKey: selection.setAnchorKey,
    focusRowElement: selection.focusRowElement,
    getSelectedTopIds: selection.getSelectedTopIds,
    startRenameRow: actions.startRenameRow,
    handleEnterGroupEdit: actions.handleEnterGroupEdit,
    handleGroupSelection: actions.handleGroupSelection,
    handleUngroupSelection: actions.handleUngroupSelection,
    handleMoveZOrder: actions.handleMoveZOrder,
    handleDeleteSelection: actions.handleDeleteSelection,
    handleSetSelectionLocked: actions.handleSetSelectionLocked,
    handleSetSelectionVisible: actions.handleSetSelectionVisible,
    reportFailure,
    onContextAction,
  });

  const dnd = useLayerTreeDnd({
    store,
    doc,
    selectedIds,
    selectedGroupIds,
    selectedTableId,
    reportFailure,
  });

  const handleKeyDownRow = useLayerTreeKeyboard({
    store,
    flatRows,
    editingGroupId,
    renamingKey: actions.renamingKey,
    focusRowElement: selection.focusRowElement,
    setAnchorKey: selection.setAnchorKey,
    selectSingleRow: selection.selectSingleRow,
    toggleRowSelection: selection.toggleRowSelection,
    selectRangeToRow: selection.selectRangeToRow,
    selectAllInCurrentScope: selection.selectAllInCurrentScope,
    onOpenContextMenu: menu.openContextMenuFromKeyboard,
    startRenameRow: actions.startRenameRow,
    handleEnterGroupEdit: actions.handleEnterGroupEdit,
    handleGroupSelection: actions.handleGroupSelection,
    handleUngroupSelection: actions.handleUngroupSelection,
    handleMoveZOrder: actions.handleMoveZOrder,
    handleDeleteSelection: actions.handleDeleteSelection,
    reportFailure,
  });

  const canGroup = selectedIds.length > 0 || selectedGroupIds.length > 0;
  const canUngroup =
    selectedGroupIds.length > 0 ||
    selectedIds.some((id) => Boolean(doc.objects.find((o) => o.id === id)?.parent_id));
  const canReorder = selectedIds.length > 0 || selectedGroupIds.length > 0;
  const canDelete = selectedIds.length > 0 || selectedGroupIds.length > 0;

  if (isCollapsed) {
    return (
      <aside
        className={[styles.panelCollapsed, className ?? ""].filter(Boolean).join(" ")}
        aria-label={t("layers.ariaLabel")}
        data-testid="unified-layers-panel"
        data-collapsed="true"
      >
        <button
          type="button"
          className={styles.toolBtn}
          title={t("layers.expandPanel")}
          aria-label={t("layers.expandPanel")}
          data-testid="layers-expand-panel"
          onClick={() => setPanelCollapsed(false)}
        >
          <CustomLayerIcon name="expandRight" size={15} />
        </button>
        <Icon name="layers" size={16} />
      </aside>
    );
  }

  return (
    <aside
      className={[styles.panel, className ?? ""].filter(Boolean).join(" ")}
      aria-label={t("layers.ariaLabel")}
      data-testid="unified-layers-panel"
      data-collapsed="false"
    >
      <LayerToolbar
        canGroup={canGroup}
        canUngroup={canUngroup}
        canRename={selection.singleRenameableRow !== null}
        canReorder={canReorder}
        canDelete={canDelete}
        breadcrumb={breadcrumb}
        feedback={feedback}
        onGroup={actions.handleGroupSelection}
        onUngroup={actions.handleUngroupSelection}
        onRename={() => {
          if (selection.singleRenameableRow) actions.startRenameRow(selection.singleRenameableRow);
        }}
        onMoveZOrder={actions.handleMoveZOrder}
        onDelete={actions.handleDeleteSelection}
        onCollapsePanel={() => setPanelCollapsed(true)}
        onExitAllGroupEdits={() => store.getState().exitAllGroupEdits()}
        onEnterGroupScope={actions.handleEnterGroupEdit}
        onExitOneGroupEdit={() => store.getState().exitGroupEdit()}
        onDismissFeedback={() => setFeedback(null)}
      />

      <section
        className={styles.body}
        aria-label={t("layers.ariaLabel")}
        onContextMenu={menu.handleEmptyContextMenu}
      >
        {flatRows.length === 0 ? (
          <div className={styles.emptyState} data-testid="layers-empty">
            {onRequestAddObject && (
              <button
                type="button"
                className={styles.emptyAddBtn}
                data-testid="layers-empty-add"
                onClick={onRequestAddObject}
              >
                <Icon name="zoomIn" size={14} />
                <span>{t("layers.addObject")}</span>
              </button>
            )}
          </div>
        ) : (
          <>
            <div
              role="tree"
              aria-label={t("layers.ariaLabel")}
              aria-multiselectable="true"
              className={styles.tree}
              data-testid="unified-layers-tree"
            >
              {flatRows.map((row) => (
                <LayerTreeRow
                  key={row.key}
                  row={row}
                  isSelected={selection.isRowSelected(row)}
                  isAncestorSelected={selection.isRowAncestorSelected(row)}
                  isEditingGroup={row.kind === "group" && editingGroupId === row.id}
                  hasSelectedDescendant={
                    row.kind === "group" &&
                    row.collapsed &&
                    groupHasSelectedDescendant(
                      doc,
                      row.id,
                      selection.selectedIdSet,
                      selection.selectedGroupSet,
                    )
                  }
                  isFocused={selection.effectiveFocusedKey === row.key}
                  isRenaming={actions.renamingKey === row.key}
                  renameDraft={actions.renameDraft}
                  isDragging={row.kind !== "table-cell" && dnd.dragSourceSet.has(row.id)}
                  dropIndicator={dnd.dropIndicator}
                  registerRowRef={registerRowRef}
                  onSelect={selection.handleSelectRow}
                  onContextMenu={menu.handleRowContextMenu}
                  onDoubleClickRow={actions.handleDoubleClickRow}
                  onStartRename={actions.startRenameRow}
                  onRenameDraftChange={actions.setRenameDraft}
                  onCommitRename={actions.commitRenameRow}
                  onCancelRename={actions.cancelRenameRow}
                  onToggleCollapse={actions.handleToggleCollapse}
                  onToggleVisible={actions.handleToggleVisible}
                  onToggleLocked={actions.handleToggleLocked}
                  onDragStart={dnd.handleDragStart}
                  onDragOver={dnd.handleDragOverRow}
                  onDragLeave={dnd.handleDragLeaveRow}
                  onDrop={dnd.handleDropOnRow}
                  onDragEnd={dnd.clearDragState}
                  onKeyDown={handleKeyDownRow}
                />
              ))}
            </div>

            <section
              className={
                dnd.rootDropActive
                  ? `${styles.rootDropZone} ${styles.rootDropZoneActive}`
                  : styles.rootDropZone
              }
              aria-label={t("layers.rootDropZone")}
              data-testid="layer-root-drop-zone"
              onMouseDown={(e) => {
                if (e.button === 0) store.getState().clearSelection();
              }}
              onDragOver={dnd.handleDragOverRoot}
              onDragLeave={dnd.handleDragLeaveRoot}
              onDrop={dnd.handleDropOnRoot}
            />
          </>
        )}
      </section>

      {menu.contextMenu && (
        <FloatingContextMenu
          x={menu.contextMenu.x}
          y={menu.contextMenu.y}
          entries={menu.contextMenuEntries}
          testId="layers-context-menu"
          ariaLabel={t("layers.menu.aria")}
          autoFocusFirstItem={menu.contextMenu.openedByKeyboard}
          onSelect={menu.handleContextMenuSelect}
          onClose={menu.closeContextMenu}
        />
      )}
    </aside>
  );
}
