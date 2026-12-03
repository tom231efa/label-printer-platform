import {
  type CanvasContextMenuEntry,
  type CanvasContextMenuItem,
  joinContextMenuSections,
} from "../../ui/context-menu/index.ts";

export type DataBarRowMenuActionId = "row-insert-above" | "row-insert-below" | "row-delete";

export type DataBarColMenuActionId =
  | "col-insert-left"
  | "col-insert-right"
  | "col-rename"
  | "col-delete";

export type DataBarContextMenuActionId = DataBarRowMenuActionId | DataBarColMenuActionId;

export function buildDataBarRowMenuEntries(options: {
  readonly selectedCount: number;
}): CanvasContextMenuEntry<DataBarContextMenuActionId>[] {
  const count = Math.max(1, Math.trunc(options.selectedCount));
  const insertSection: CanvasContextMenuItem<DataBarContextMenuActionId>[] = [
    {
      kind: "item",
      id: "row-insert-above",
      labelKey: "dataMerge.bar.insertRowAbove",
      icon: "rowAdd",
      disabled: false,
    },
    {
      kind: "item",
      id: "row-insert-below",
      labelKey: "dataMerge.bar.insertRowBelow",
      icon: "rowAdd",
      disabled: false,
    },
  ];
  const deleteSection: CanvasContextMenuItem<DataBarContextMenuActionId>[] = [
    count > 1
      ? {
          kind: "item",
          id: "row-delete",
          labelKey: "dataMerge.bar.deleteRowsCount",
          labelParams: { count },
          icon: "trash",
          danger: true,
          disabled: false,
        }
      : {
          kind: "item",
          id: "row-delete",
          labelKey: "dataMerge.bar.deleteRow",
          icon: "trash",
          danger: true,
          disabled: false,
        },
  ];
  return joinContextMenuSections([insertSection, deleteSection]);
}

export function buildDataBarColMenuEntries(options: {
  readonly canDelete: boolean;
}): CanvasContextMenuEntry<DataBarContextMenuActionId>[] {
  const insertSection: CanvasContextMenuItem<DataBarContextMenuActionId>[] = [
    {
      kind: "item",
      id: "col-insert-left",
      labelKey: "dataMerge.ds.insertColLeft",
      icon: "colAdd",
      disabled: false,
    },
    {
      kind: "item",
      id: "col-insert-right",
      labelKey: "dataMerge.ds.insertColRight",
      icon: "colAdd",
      disabled: false,
    },
  ];
  const editSection: CanvasContextMenuItem<DataBarContextMenuActionId>[] = [
    {
      kind: "item",
      id: "col-rename",
      labelKey: "dataMerge.ds.renameCol",
      icon: "rename",
      disabled: false,
    },
    {
      kind: "item",
      id: "col-delete",
      labelKey: "dataMerge.ds.deleteCol",
      icon: "trash",
      danger: true,
      disabled: !options.canDelete,
    },
  ];
  return joinContextMenuSections([insertSection, editSection]);
}
