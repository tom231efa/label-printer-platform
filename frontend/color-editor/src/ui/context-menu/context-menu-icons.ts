import { ICON_PATHS } from "../index.ts";

/**
 * Original 20x20 stroke SVG icon paths for unified canvas & layers context menu items.
 * Reuses existing project hand-drawn paths from ui/icons/icon-paths.ts and supplements
 * missing editor actions in the same 1.5px geometric stroke style.
 */
export const CONTEXT_MENU_ICON_PATHS = {
  cut: "M6.5 14.5a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM6.5 5.5a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM6 6.8L16.5 15M16.5 5L6 13.2",
  copy: "M7 7h9v10H7zM4 13V4h9",
  paste: "M7 4h6v2H7zM5 5H4v12h12V5h-1M8 10h4M8 13h4",
  duplicate: ICON_PATHS.duplicate,
  snippet: "M10 3.5l1.8 4.2 4.5.4-3.4 3 1 4.4L10 13.2 6.1 15.5l1-4.4-3.4-3 4.5-.4z",
  trash: ICON_PATHS.trash,
  selectAll: ICON_PATHS.selectAll,
  undo: ICON_PATHS.undo,
  redo: ICON_PATHS.redo,
  fit: ICON_PATHS.fit,
  autoLength: "M3 10h14M6 7l-3 3 3 3M14 7l3 3-3 3M3 4v2M17 4v2",
  text: ICON_PATHS.text,
  check: ICON_PATHS.check,
  rename: ICON_PATHS.rename,
  group: "M3 3h4v4H3zM13 3h4v4h-4zM3 13h4v4H3zM13 13h4v4h-4zM7 5h6M7 15h6M5 7v6M15 7v6",
  ungroup: "M3 3h5v5H3zM12 12h5v5h-5zM11 5h4v4M9 15H5v-4",
  enterGroup: "M4 4h12v12H4zM8 10h6M11 7l3 3-3 3",
  exitGroup: "M4 4h12v12H4zM12 10H6M9 7l-3 3 3 3",
  link: "M8.5 11.5l3-3M6.5 13.5a3 3 0 0 1 0-4.2l1.8-1.8a3 3 0 0 1 4.2 0M13.5 6.5a3 3 0 0 1 0 4.2l-1.8 1.8a3 3 0 0 1-4.2 0",
  unlink: "M6.5 13.5a3 3 0 0 1 0-4.2l1.5-1.5M13.5 6.5a3 3 0 0 1 0 4.2L12 12.2M4 4l12 12",
  table: "M3 4h14v12H3zM3 8h14M3 12h14M8 4v12M13 4v12",
  rowAdd: "M3 4.5h14v4H3zM3 11.5h8M14 10v6M11 13h6",
  colAdd: "M4.5 3v14h4V3zM11.5 3v8M10 14h6M13 11v6",
  cellMerge: "M3 4h14v12H3zM3 10h4M13 10h4M8 7l2 3-2 3M12 7l-2 3 2 3",
  cellSplit: "M3 4h14v12H3zM10 4v12M7 10H5M15 10h-2",
  layers: ICON_PATHS.layers,
  front: ICON_PATHS.front,
  forward: ICON_PATHS.forward,
  backward: ICON_PATHS.backward,
  back: ICON_PATHS.back,
  arrange: ICON_PATHS.arrange,
  alignLeft: ICON_PATHS.alignObjLeft,
  alignCenterX: ICON_PATHS.alignObjCenterX,
  alignRight: ICON_PATHS.alignObjRight,
  alignTop: ICON_PATHS.alignObjTop,
  alignCenterY: ICON_PATHS.alignObjCenterY,
  alignBottom: ICON_PATHS.alignObjBottom,
  distributeH: ICON_PATHS.distributeH,
  distributeV: ICON_PATHS.distributeV,
  flipH: ICON_PATHS.flipH,
  flipV: ICON_PATHS.flipV,
  resetAspect: ICON_PATHS.restoreImage,
  show: ICON_PATHS.eye,
  hide: ICON_PATHS.eyeOff,
  lock: ICON_PATHS.lock,
  unlock: ICON_PATHS.unlock,
  chevronRight: "M8 5l5 5-5 5",
} as const;

export type ContextMenuIconName = keyof typeof CONTEXT_MENU_ICON_PATHS;
