import { isEffectivelyVisible } from "../../model/index.ts";
import {
  type CanvasContextMenuEntry,
  type CanvasContextMenuInput,
  type CanvasContextMenuItem,
  joinContextMenuSections,
} from "./context-menu-types.ts";

/**
 * Shared empty-area context menu builder for both canvas and layers panel.
 * Layers surface includes only selection-independent items (paste, select-all, undo/redo, exit-group).
 */
export function buildEmptyContextMenu(
  input: Pick<
    CanvasContextMenuInput,
    | "surface"
    | "document"
    | "editingGroupId"
    | "hasClipboard"
    | "canUndo"
    | "canRedo"
    | "fixedLength"
  >,
): CanvasContextMenuEntry[] {
  const {
    surface = "canvas",
    document: doc,
    editingGroupId,
    hasClipboard,
    canUndo,
    canRedo,
    fixedLength,
  } = input;

  const isLayers = surface === "layers";
  const hasObjectsInScope =
    isLayers && editingGroupId !== null
      ? doc.objects.some((o) => o.parent_id === editingGroupId) ||
        doc.groups.some((g) => g.parent_id === editingGroupId)
      : doc.objects.length > 0;
  const hasVisibleObjects = doc.objects.some((o) => isEffectivelyVisible(doc, o));

  const sections: CanvasContextMenuItem[][] = [
    [
      {
        kind: "item",
        id: isLayers ? "paste" : "paste-at",
        labelKey: "canvas.menu.paste",
        icon: "paste",
        shortcut: "Ctrl+V",
        disabled: !hasClipboard,
      },
      {
        kind: "item",
        id: "select-all",
        labelKey: "canvas.menu.selectAll",
        icon: "selectAll",
        shortcut: "Ctrl+A",
        disabled: !hasObjectsInScope,
      },
    ],
    [
      {
        kind: "item",
        id: "undo",
        labelKey: "canvas.menu.undo",
        icon: "undo",
        shortcut: "Ctrl+Z",
        disabled: !canUndo,
      },
      {
        kind: "item",
        id: "redo",
        labelKey: "canvas.menu.redo",
        icon: "redo",
        shortcut: "Ctrl+Y",
        disabled: !canRedo,
      },
    ],
  ];

  if (editingGroupId !== null) {
    sections.push([
      {
        kind: "item",
        id: "exit-group",
        labelKey: "canvas.menu.exitGroup",
        icon: "exitGroup",
        shortcut: "Esc",
        disabled: false,
      },
    ]);
  }

  if (!isLayers) {
    sections.push([
      {
        kind: "item",
        id: "fit",
        labelKey: "canvas.menu.fit",
        icon: "fit",
        disabled: false,
      },
      {
        kind: "item",
        id: "auto-length",
        labelKey: "canvas.menu.autoLength",
        icon: "autoLength",
        disabled: Boolean(fixedLength) || !hasVisibleObjects,
        ...(fixedLength
          ? { tipKey: "canvas.menu.autoLengthFixedTip" }
          : !hasVisibleObjects
            ? { tipKey: "canvas.menu.autoLengthEmptyTip" }
            : {}),
      },
    ]);
  }

  return joinContextMenuSections(sections);
}
