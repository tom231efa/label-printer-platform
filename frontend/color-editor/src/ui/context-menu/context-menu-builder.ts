import {
  getGroupObjects,
  isAutoFitEligibleTextObject,
  isEffectivelyLocked,
} from "../../model/index.ts";
import { buildEmptyContextMenu } from "./context-menu-empty.ts";
import {
  canMoveSelectedZOrder,
  countCanvasSelectionUnits,
  countLayerSelectionUnits,
  inspectTableContext,
} from "./context-menu-selection.ts";
import {
  type CanvasContextMenuEntry,
  type CanvasContextMenuInput,
  type CanvasContextMenuItem,
  isAspectResettableObject,
  joinContextMenuSections,
} from "./context-menu-types.ts";

/**
 * Single source of truth for unified canvas and layers panel context menus.
 * Produces identical item IDs, icons, i18n labels, shortcut hints, and availability rules.
 */
export function buildSharedContextMenu(
  input: CanvasContextMenuInput,
): readonly CanvasContextMenuEntry[] {
  const {
    surface = "canvas",
    document: doc,
    selectedIds,
    selectedGroupIds = [],
    hitObjectId,
    hitTargetKind = null,
    hitTableId = null,
    emptyArea = false,
    editingGroupId,
    hasClipboard,
  } = input;

  const isLayers = surface === "layers";
  const allowSnippet = input.canAddSnippet ?? !isLayers;
  const allowTableEdit = input.canEditTable ?? !isLayers;
  const allowAlignArea = input.canAlignArea ?? !isLayers;
  const allowResetAspect = input.canResetAspect ?? !isLayers;

  if (emptyArea || (!isLayers && !hitObjectId)) {
    return buildEmptyContextMenu(input);
  }

  const selectedSet = new Set(selectedIds);
  if (isLayers) {
    for (const gid of selectedGroupIds) {
      for (const m of getGroupObjects(doc, gid)) {
        selectedSet.add(m.id);
      }
    }
  }
  const selectedObjects = doc.objects.filter((o) => selectedSet.has(o.id));
  if (isLayers && selectedObjects.length === 0 && selectedGroupIds.length === 0) {
    return buildEmptyContextMenu(input);
  }

  const unlockedObjects = selectedObjects.filter((o) => !isEffectivelyLocked(doc, o));
  const hasUnlocked = unlockedObjects.length > 0;

  const units = isLayers
    ? countLayerSelectionUnits(doc, selectedObjects, selectedGroupIds)
    : countCanvasSelectionUnits(doc, selectedObjects, unlockedObjects, editingGroupId);

  const { allUnitKeys, unlockedUnitKeys, childGroupIds } = units;
  const isMultiSelect = allUnitKeys.size >= 2;
  const singleChildGroupId =
    allUnitKeys.size === 1 && childGroupIds.size === 1 ? ([...childGroupIds][0] ?? null) : null;
  const hasUngroupableGroup = childGroupIds.size > 0;
  const allLocked = isLayers
    ? units.allOwnLocked
    : selectedObjects.length > 0 && unlockedObjects.length === 0;
  const allHidden = units.allOwnHidden;

  const hitObject = hitObjectId ? (doc.objects.find((o) => o.id === hitObjectId) ?? null) : null;
  const singleText =
    !isLayers && selectedObjects.length === 1 && selectedObjects[0]?.type === "text"
      ? selectedObjects[0]
      : null;
  const tableCtx = inspectTableContext(doc, selectedObjects, hitObject, hitTableId);

  const linkableTypes =
    selectedObjects.length > 0 &&
    selectedObjects.every((o) => o.type === "text" || o.type === "barcode");
  const canLinkContent = linkableTypes && selectedObjects.length >= 2;
  const hasExistingLink = selectedObjects.some(
    (o) => (o.type === "text" || o.type === "barcode") && Boolean(o.link_id),
  );

  // 1. Clipboard & delete section
  const clipboardSection: CanvasContextMenuItem[] = [
    {
      kind: "item",
      id: "cut",
      labelKey: "canvas.menu.cut",
      icon: "cut",
      shortcut: "Ctrl+X",
      disabled: !hasUnlocked,
    },
    {
      kind: "item",
      id: "copy",
      labelKey: "canvas.menu.copy",
      icon: "copy",
      shortcut: "Ctrl+C",
      disabled: selectedObjects.length === 0,
    },
    {
      kind: "item",
      id: "paste",
      labelKey: "canvas.menu.paste",
      icon: "paste",
      shortcut: "Ctrl+V",
      disabled: !hasClipboard,
    },
    {
      kind: "item",
      id: "duplicate",
      labelKey: "canvas.menu.duplicate",
      icon: "duplicate",
      shortcut: "Ctrl+D",
      disabled: selectedObjects.length === 0,
    },
  ];
  if (allowSnippet) {
    clipboardSection.push({
      kind: "item",
      id: "add-snippet",
      labelKey: "canvas.menu.addSnippet",
      icon: "snippet",
      disabled: selectedObjects.length === 0,
    });
  }
  clipboardSection.push({
    kind: "item",
    id: "delete",
    labelKey: "canvas.menu.delete",
    icon: "trash",
    shortcut: "Delete",
    danger: true,
    disabled: !hasUnlocked,
  });

  // 2. Context-specific section
  const contextSection: CanvasContextMenuItem[] = [];
  if (isLayers && allUnitKeys.size === 1 && hitTargetKind !== "table-cell") {
    contextSection.push({
      kind: "item",
      id: "rename",
      labelKey: "canvas.menu.rename",
      icon: "rename",
      shortcut: "F2",
      disabled: false,
    });
  }
  if (singleText) {
    const editLocked = Boolean(singleText.edit_locked);
    contextSection.push({
      kind: "item",
      id: "edit-text",
      labelKey: "canvas.menu.editText",
      icon: "text",
      shortcut: "F2",
      disabled: editLocked,
      ...(editLocked ? { tipKey: "canvas.inlineText.editLocked" } : {}),
      meta: { objectId: singleText.id },
    });
  }
  const autoFitTargets = selectedObjects.filter(isAutoFitEligibleTextObject);
  if (autoFitTargets.length > 0) {
    const unlockedAutoFitTargets = unlockedObjects.filter(isAutoFitEligibleTextObject);
    const checkedSource =
      unlockedAutoFitTargets.length > 0 ? unlockedAutoFitTargets : autoFitTargets;
    const allAutoFitOn = checkedSource.every((o) => o.auto_fit === true);
    contextSection.push({
      kind: "item",
      id: "auto-fit",
      labelKey: "canvas.menu.autoFit",
      ...(allAutoFitOn ? { icon: "check" as const } : {}),
      disabled: unlockedAutoFitTargets.length === 0,
    });
  }
  if (singleChildGroupId) {
    const groupNode = doc.groups.find((g) => g.id === singleChildGroupId);
    const enterDisabled = isLayers && groupNode ? isEffectivelyLocked(doc, groupNode) : false;
    contextSection.push({
      kind: "item",
      id: "enter-group",
      labelKey: "canvas.menu.enterGroup",
      icon: "enterGroup",
      disabled: enterDisabled,
      meta: { groupId: singleChildGroupId },
    });
  }
  if (editingGroupId !== null) {
    contextSection.push({
      kind: "item",
      id: "exit-group",
      labelKey: "canvas.menu.exitGroup",
      icon: "exitGroup",
      shortcut: "Esc",
      disabled: false,
    });
  }
  if (tableCtx && (!isLayers || allowTableEdit)) {
    if (!isLayers) {
      contextSection.push(
        {
          kind: "item",
          id: "table-merge",
          labelKey: "canvas.menu.tableMerge",
          icon: "cellMerge",
          disabled: !tableCtx.canMerge,
          ...(tableCtx.mergeTipKey ? { tipKey: tableCtx.mergeTipKey } : {}),
          meta: { tableId: tableCtx.tableId, cells: tableCtx.cells },
        },
        {
          kind: "item",
          id: "table-split",
          labelKey: "canvas.menu.tableSplit",
          icon: "cellSplit",
          disabled: !tableCtx.canSplit,
          ...(tableCtx.splitTipKey ? { tipKey: tableCtx.splitTipKey } : {}),
          meta: { tableId: tableCtx.tableId, cells: tableCtx.cells },
        },
      );
    }
    if (allowTableEdit) {
      contextSection.push({
        kind: "item",
        id: "table-edit",
        labelKey: "canvas.menu.tableEdit",
        icon: "table",
        disabled: tableCtx.locked,
        ...(tableCtx.editTipKey ? { tipKey: tableCtx.editTipKey } : {}),
        meta: { tableId: tableCtx.tableId },
      });
    }
  }
  if (canLinkContent) {
    const allEditLocked = selectedObjects.every((o) => Boolean(o.edit_locked));
    contextSection.push({
      kind: "item",
      id: "link-content",
      labelKey: "canvas.menu.link",
      icon: "link",
      disabled: allEditLocked,
      ...(allEditLocked ? { tipKey: "canvas.inlineText.editLocked" } : {}),
    });
  }
  if (hasExistingLink) {
    contextSection.push({
      kind: "item",
      id: "unlink-content",
      labelKey: "canvas.menu.unlink",
      icon: "unlink",
      disabled: false,
    });
  }

  // 3. Grouping section
  const groupSection: CanvasContextMenuItem[] = [];
  if (isMultiSelect) {
    groupSection.push({
      kind: "item",
      id: "group",
      labelKey: "canvas.menu.group",
      icon: "group",
      shortcut: "Ctrl+G",
      disabled: unlockedUnitKeys.size < 2,
    });
  }
  if (hasUngroupableGroup) {
    groupSection.push({
      kind: "item",
      id: "ungroup",
      labelKey: "canvas.menu.ungroup",
      icon: "ungroup",
      shortcut: "Ctrl+Shift+G",
      disabled: !hasUnlocked,
      ...(singleChildGroupId ? { meta: { groupId: singleChildGroupId } } : {}),
    });
  }

  // 4. Layering, alignment, transform, visibility & locking section
  const orderGroupIds = isLayers ? [...childGroupIds] : [];
  const canFront = hasUnlocked && canMoveSelectedZOrder(doc, selectedSet, orderGroupIds, "front");
  const canForward =
    hasUnlocked && canMoveSelectedZOrder(doc, selectedSet, orderGroupIds, "forward");
  const canBackward =
    hasUnlocked && canMoveSelectedZOrder(doc, selectedSet, orderGroupIds, "backward");
  const canBack = hasUnlocked && canMoveSelectedZOrder(doc, selectedSet, orderGroupIds, "back");

  const orderSubmenu: CanvasContextMenuItem = {
    kind: "item",
    id: "order",
    labelKey: "canvas.menu.order",
    icon: "layers",
    disabled: !canFront && !canForward && !canBackward && !canBack,
    children: [
      {
        kind: "item",
        id: "order-front",
        labelKey: "canvas.menu.orderFront",
        icon: "front",
        shortcut: "Ctrl+Shift+]",
        disabled: !canFront,
      },
      {
        kind: "item",
        id: "order-forward",
        labelKey: "canvas.menu.orderForward",
        icon: "forward",
        shortcut: "Ctrl+]",
        disabled: !canForward,
      },
      {
        kind: "item",
        id: "order-backward",
        labelKey: "canvas.menu.orderBackward",
        icon: "backward",
        shortcut: "Ctrl+[",
        disabled: !canBackward,
      },
      {
        kind: "item",
        id: "order-back",
        labelKey: "canvas.menu.orderBack",
        icon: "back",
        shortcut: "Ctrl+Shift+[",
        disabled: !canBack,
      },
    ],
  };

  const arrangeSection: CanvasContextMenuItem[] = [orderSubmenu];

  if (!isLayers || isMultiSelect) {
    const alignChildren: CanvasContextMenuEntry[] = [
      {
        kind: "item",
        id: "align-left",
        labelKey: "canvas.menu.alignLeft",
        icon: "alignLeft",
        disabled: !hasUnlocked,
      },
      {
        kind: "item",
        id: "align-center-x",
        labelKey: "canvas.menu.alignCenterX",
        icon: "alignCenterX",
        disabled: !hasUnlocked,
      },
      {
        kind: "item",
        id: "align-right",
        labelKey: "canvas.menu.alignRight",
        icon: "alignRight",
        disabled: !hasUnlocked,
      },
      { kind: "separator", id: "align-sep-1" },
      {
        kind: "item",
        id: "align-top",
        labelKey: "canvas.menu.alignTop",
        icon: "alignTop",
        disabled: !hasUnlocked,
      },
      {
        kind: "item",
        id: "align-center-y",
        labelKey: "canvas.menu.alignCenterY",
        icon: "alignCenterY",
        disabled: !hasUnlocked,
      },
      {
        kind: "item",
        id: "align-bottom",
        labelKey: "canvas.menu.alignBottom",
        icon: "alignBottom",
        disabled: !hasUnlocked,
      },
    ];

    if (allUnitKeys.size >= 3) {
      alignChildren.push(
        { kind: "separator", id: "align-sep-dist" },
        {
          kind: "item",
          id: "distribute-horizontal",
          labelKey: "canvas.menu.distributeH",
          icon: "distributeH",
          disabled: unlockedUnitKeys.size < 3,
        },
        {
          kind: "item",
          id: "distribute-vertical",
          labelKey: "canvas.menu.distributeV",
          icon: "distributeV",
          disabled: unlockedUnitKeys.size < 3,
        },
      );
    }

    if (allowAlignArea) {
      alignChildren.push(
        { kind: "separator", id: "align-sep-area" },
        {
          kind: "item",
          id: "align-area-center",
          labelKey: "canvas.menu.alignAreaCenter",
          disabled: !hasUnlocked,
        },
        {
          kind: "item",
          id: "align-area-middle",
          labelKey: "canvas.menu.alignAreaMiddle",
          disabled: !hasUnlocked,
        },
        {
          kind: "item",
          id: "align-tape-start",
          labelKey: "canvas.menu.alignTapeStart",
          disabled: !hasUnlocked,
        },
        {
          kind: "item",
          id: "align-tape-end",
          labelKey: "canvas.menu.alignTapeEnd",
          disabled: !hasUnlocked,
        },
      );
    }

    arrangeSection.push({
      kind: "item",
      id: "align",
      labelKey: "canvas.menu.align",
      icon: "arrange",
      disabled: !hasUnlocked,
      children: alignChildren,
    });
  }

  const canFlipAny = selectedObjects.some((o) => o.type !== "barcode");
  const canFlipUnlocked = unlockedObjects.some((o) => o.type !== "barcode");

  if (canFlipAny) {
    arrangeSection.push({
      kind: "item",
      id: "flip",
      labelKey: "canvas.menu.flip",
      icon: "flipH",
      disabled: !canFlipUnlocked,
      children: [
        {
          kind: "item",
          id: "flip-h",
          labelKey: "canvas.menu.flipH",
          icon: "flipH",
          disabled: !canFlipUnlocked,
        },
        {
          kind: "item",
          id: "flip-v",
          labelKey: "canvas.menu.flipV",
          icon: "flipV",
          disabled: !canFlipUnlocked,
        },
      ],
    });
  }

  if (allowResetAspect) {
    const canResetAspectAny = selectedObjects.some(isAspectResettableObject);
    const canResetAspectUnlocked = unlockedObjects.some(isAspectResettableObject);

    if (canResetAspectAny) {
      arrangeSection.push({
        kind: "item",
        id: "reset-aspect",
        labelKey: "canvas.menu.resetAspect",
        icon: "resetAspect",
        disabled: !canResetAspectUnlocked,
      });
    }
  }

  if (isLayers) {
    arrangeSection.push({
      kind: "item",
      id: allHidden ? "show" : "hide",
      labelKey: allHidden ? "canvas.menu.show" : "canvas.menu.hide",
      icon: allHidden ? "show" : "hide",
      disabled: selectedObjects.length === 0 && selectedGroupIds.length === 0,
    });
  }

  arrangeSection.push({
    kind: "item",
    id: allLocked ? "unlock" : "lock",
    labelKey: allLocked ? "canvas.menu.unlock" : "canvas.menu.lock",
    icon: allLocked ? "unlock" : "lock",
    disabled: selectedObjects.length === 0 && selectedGroupIds.length === 0,
  });

  return joinContextMenuSections([clipboardSection, contextSection, groupSection, arrangeSection]);
}
