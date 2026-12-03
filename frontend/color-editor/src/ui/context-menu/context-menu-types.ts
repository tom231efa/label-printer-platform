import type { UnifiedDocument, UnifiedObject, UnifiedTableCellRef } from "../../model/index.ts";
import type { ContextMenuIconName } from "./context-menu-icons.ts";

export type ContextMenuSurface = "canvas" | "layers";

export type CanvasContextMenuActionId =
  | "cut"
  | "copy"
  | "paste"
  | "paste-at"
  | "duplicate"
  | "add-snippet"
  | "delete"
  | "select-all"
  | "undo"
  | "redo"
  | "fit"
  | "auto-length"
  | "edit-text"
  | "auto-fit"
  | "rename"
  | "enter-group"
  | "exit-group"
  | "group"
  | "ungroup"
  | "link-content"
  | "unlink-content"
  | "table-merge"
  | "table-split"
  | "table-edit"
  | "order-front"
  | "order-forward"
  | "order-backward"
  | "order-back"
  | "align-left"
  | "align-center-x"
  | "align-right"
  | "align-top"
  | "align-center-y"
  | "align-bottom"
  | "distribute-horizontal"
  | "distribute-vertical"
  | "align-area-center"
  | "align-area-middle"
  | "align-tape-start"
  | "align-tape-end"
  | "flip-h"
  | "flip-v"
  | "reset-aspect"
  | "show"
  | "hide"
  | "lock"
  | "unlock";

export type CanvasContextMenuGroupId = "order" | "align" | "align-area" | "flip";

export interface CanvasContextMenuMeta {
  readonly groupId?: string;
  readonly objectId?: string;
  readonly tableId?: string;
  readonly cells?: readonly UnifiedTableCellRef[];
}

export interface CanvasContextMenuItem<ActionId extends string = CanvasContextMenuActionId> {
  readonly kind: "item";
  readonly id: ActionId | CanvasContextMenuGroupId;
  readonly labelKey: string;
  readonly labelParams?: Readonly<Record<string, string | number>>;
  readonly icon?: ContextMenuIconName;
  readonly shortcut?: string;
  readonly danger?: boolean;
  readonly disabled: boolean;
  readonly tipKey?: string;
  readonly meta?: CanvasContextMenuMeta;
  readonly children?: readonly CanvasContextMenuEntry<ActionId>[];
}

export interface CanvasContextMenuSeparator {
  readonly kind: "separator";
  readonly id: string;
}

export type CanvasContextMenuEntry<ActionId extends string = CanvasContextMenuActionId> =
  | CanvasContextMenuItem<ActionId>
  | CanvasContextMenuSeparator;

export interface CanvasContextMenuActionEvent<ActionId extends string = CanvasContextMenuActionId> {
  readonly actionId: ActionId;
  readonly meta?: CanvasContextMenuMeta;
  readonly pointMm?: { readonly x: number; readonly y: number } | null;
  readonly insidePaper?: boolean;
}

export interface CanvasContextMenuInput {
  readonly surface?: ContextMenuSurface;
  readonly document: UnifiedDocument;
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds?: readonly string[];
  readonly hitObjectId: string | null;
  readonly hitTargetKind?: "group" | "table" | "table-cell" | "object" | null;
  readonly hitTableId?: string | null;
  readonly emptyArea?: boolean;
  readonly editingGroupId: string | null;
  readonly hasClipboard: boolean;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  readonly fixedLength?: boolean;
  /** Optional app-level capabilities; default to `true` on canvas and opt-in on layers. */
  readonly canAddSnippet?: boolean;
  readonly canEditTable?: boolean;
  readonly canAlignArea?: boolean;
  readonly canResetAspect?: boolean;
}

export function joinContextMenuSections<ActionId extends string = CanvasContextMenuActionId>(
  sections: readonly (readonly CanvasContextMenuItem<ActionId>[])[],
): CanvasContextMenuEntry<ActionId>[] {
  const entries: CanvasContextMenuEntry<ActionId>[] = [];
  let sepIdx = 0;
  for (const section of sections) {
    if (section.length === 0) continue;
    if (entries.length > 0) {
      entries.push({ kind: "separator", id: `sep-${String(++sepIdx)}` });
    }
    entries.push(...section);
  }
  return entries;
}

/**
 * Shared availability predicate for context-menu "恢复原始比例" (`reset-aspect`):
 * applies only to standalone (non-table-cell) objects with an intrinsic aspect ratio
 * (`image`, `sticker`, `symbol`).
 */
export function isAspectResettableObject(obj: UnifiedObject): boolean {
  if (obj.table_group) return false;
  return obj.type === "image" || obj.type === "sticker" || obj.type === "symbol";
}

/** Returns true when a right-click originated inside a native text input control. */
export function isNativeEditableElement(target: EventTarget | null): boolean {
  if (!target || typeof (target as Element).closest !== "function") return false;
  return Boolean((target as Element).closest("input, textarea, select, [contenteditable]"));
}
