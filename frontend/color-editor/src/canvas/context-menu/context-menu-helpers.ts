import type { UnifiedDocument } from "../../model/index.ts";
import {
  buildEmptyContextMenu as buildEmptyCanvasContextMenu,
  type CanvasContextMenuActionId,
  type CanvasContextMenuEntry,
  type CanvasContextMenuGroupId,
  type CanvasContextMenuInput,
  type CanvasContextMenuItem,
  type CanvasContextMenuMeta,
  type CanvasContextMenuSeparator,
  isAspectResettableObject,
  isNativeEditableElement,
  joinContextMenuSections,
} from "../../ui/context-menu/index.ts";
import { resolveSelectionForObjectClick } from "../guides/group-editing.ts";

export {
  buildEmptyCanvasContextMenu,
  type CanvasContextMenuActionId,
  type CanvasContextMenuEntry,
  type CanvasContextMenuGroupId,
  type CanvasContextMenuInput,
  type CanvasContextMenuItem,
  type CanvasContextMenuMeta,
  type CanvasContextMenuSeparator,
  isAspectResettableObject,
  isNativeEditableElement,
  joinContextMenuSections,
};

export interface ContextSelectionResolution {
  readonly selectedIds: readonly string[];
  readonly changed: boolean;
  readonly exitedScope: boolean;
}

/**
 * Resolves selection when right-clicking the canvas:
 * - Right-clicking an already-selected object preserves multi-selection.
 * - Right-clicking an unselected object selects it (or its group in current scope).
 * - Right-clicking empty canvas preserves current selection.
 */
export function resolveContextMenuSelection(
  doc: Pick<UnifiedDocument, "groups" | "objects">,
  currentSelectedIds: readonly string[],
  hitObjectId: string | null,
  editingGroupId: string | null,
): ContextSelectionResolution {
  if (!hitObjectId) {
    return { selectedIds: [...currentSelectedIds], changed: false, exitedScope: false };
  }
  if (currentSelectedIds.includes(hitObjectId)) {
    return { selectedIds: [...currentSelectedIds], changed: false, exitedScope: false };
  }
  const resolved = resolveSelectionForObjectClick(doc, hitObjectId, editingGroupId);
  return {
    selectedIds: resolved.ids,
    changed: resolved.ids.length > 0,
    exitedScope: resolved.exitedScope,
  };
}
