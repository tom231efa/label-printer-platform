import {
  buildSharedContextMenu,
  type CanvasContextMenuEntry,
  type CanvasContextMenuInput,
} from "../../ui/context-menu/index.ts";
import { resolveContextMenuSelection } from "./context-menu-helpers.ts";

export {
  type CanvasContextMenuActionId,
  type CanvasContextMenuEntry,
  type CanvasContextMenuGroupId,
  type CanvasContextMenuInput,
  type CanvasContextMenuItem,
  type CanvasContextMenuMeta,
  type CanvasContextMenuSeparator,
  type ContextSelectionResolution,
  isAspectResettableObject,
  isNativeEditableElement,
  resolveContextMenuSelection,
} from "./context-menu-helpers.ts";

/**
 * Resolves canvas right-click selection and delegates to the shared context-menu builder.
 */
export function buildUnifiedContextMenu(
  input: CanvasContextMenuInput,
): readonly CanvasContextMenuEntry[] {
  if (!input.hitObjectId) {
    return buildSharedContextMenu({ ...input, surface: input.surface ?? "canvas" });
  }
  const resolvedSel = resolveContextMenuSelection(
    input.document,
    input.selectedIds,
    input.hitObjectId,
    input.editingGroupId,
  );
  return buildSharedContextMenu({
    ...input,
    surface: input.surface ?? "canvas",
    selectedIds: resolvedSel.selectedIds,
    editingGroupId: resolvedSel.exitedScope ? null : input.editingGroupId,
  });
}
