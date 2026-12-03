import { useEffect, useRef } from "react";
import { translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  getGroupAncestors,
  getGroupDescendantGroupIds,
  isEffectivelyLocked,
  isEffectivelyVisible,
  type UnifiedDocument,
} from "../../model/index.ts";
import type {
  UnifiedEditorStoreApi,
  UnifiedObjectBatchUpdate,
  UnifiedStoreErrorCode,
} from "../../store/index.ts";
import { attachUnifiedClipboard } from "./clipboard-paste.ts";
import { computeStepScaleUpdates } from "./step-scale.ts";
import type { UnifiedUploadedImageAsset } from "./tabs/types.ts";

export interface UnifiedShortcutHelpItem {
  readonly keys: string;
  readonly labelKey: string;
}

export interface UnifiedShortcutHelpGroup {
  readonly id: string;
  readonly titleKey: string;
  readonly items: readonly UnifiedShortcutHelpItem[];
}

export const UNIFIED_SHORTCUT_GROUPS: readonly UnifiedShortcutHelpGroup[] = Object.freeze([
  {
    id: "file",
    titleKey: "uShortcuts.group.file",
    items: [
      { keys: "Ctrl + N", labelKey: "uShortcuts.new" },
      { keys: "Ctrl + O", labelKey: "uShortcuts.open" },
      { keys: "Ctrl + S", labelKey: "uShortcuts.save" },
      { keys: "Ctrl + Shift + S", labelKey: "uShortcuts.saveAs" },
      { keys: "Ctrl + P", labelKey: "uShortcuts.print" },
    ],
  },
  {
    id: "edit",
    titleKey: "uShortcuts.group.edit",
    items: [
      { keys: "Ctrl + Z", labelKey: "uShortcuts.undo" },
      { keys: "Ctrl + Y / Shift + Z", labelKey: "uShortcuts.redo" },
      { keys: "Ctrl + X / C / V", labelKey: "uShortcuts.clipboard" },
      { keys: "Ctrl + D", labelKey: "uShortcuts.duplicate" },
      { keys: "Ctrl + A", labelKey: "uShortcuts.selectAll" },
      { keys: "Delete / Backspace", labelKey: "uShortcuts.delete" },
      { keys: "Esc", labelKey: "uShortcuts.escape" },
    ],
  },
  {
    id: "text",
    titleKey: "uShortcuts.group.text",
    items: [
      { keys: "F2", labelKey: "uShortcuts.editText" },
      { keys: "Ctrl + B / I / U", labelKey: "uShortcuts.textStyle" },
    ],
  },
  {
    id: "arrange",
    titleKey: "uShortcuts.group.arrange",
    items: [
      { keys: "Ctrl + G / Shift + G", labelKey: "uShortcuts.groupToggle" },
      { keys: "Ctrl + ] / [", labelKey: "uShortcuts.layerStep" },
      { keys: "Ctrl + Shift + ] / [", labelKey: "uShortcuts.layerEdge" },
      { keys: "Ctrl + R / Shift + R", labelKey: "uShortcuts.rotate" },
      { keys: "Ctrl + Shift + > / <", labelKey: "uShortcuts.scaleStep" },
      { keys: "←↑↓→ / Shift", labelKey: "uShortcuts.nudge" },
    ],
  },
  {
    id: "view",
    titleKey: "uShortcuts.group.view",
    items: [
      { keys: "Ctrl + = / -", labelKey: "uShortcuts.zoomStep" },
      { keys: "Ctrl + 0", labelKey: "uShortcuts.zoomFit" },
      { keys: "Ctrl + 1", labelKey: "uShortcuts.zoom100" },
      { keys: "Ctrl + '", labelKey: "uShortcuts.toggleGrid" },
      { keys: "Ctrl + ;", labelKey: "uShortcuts.toggleGuides" },
      { keys: "Alt + Enter", labelKey: "uShortcuts.focusInspector" },
      { keys: "Tab / Shift + Tab", labelKey: "uShortcuts.tabCycle" },
      { keys: "?", labelKey: "uShortcuts.help" },
    ],
  },
]);

export type UnifiedShortcutAction =
  | "new"
  | "open-templates"
  | "save"
  | "save-as"
  | "print"
  | "undo"
  | "redo"
  | "duplicate"
  | "select-all"
  | "delete"
  | "group"
  | "ungroup"
  | "front"
  | "forward"
  | "backward"
  | "back"
  | "rotate-left"
  | "rotate-right"
  | "step-larger"
  | "step-smaller"
  | "zoom-in"
  | "zoom-out"
  | "zoom-fit"
  | "zoom-100"
  | "toggle-grid"
  | "toggle-guides"
  | "focus-properties"
  | "edit-selected"
  | "shortcuts-help";

export type UnifiedShortcutCommand =
  | { readonly type: "action"; readonly action: UnifiedShortcutAction }
  | { readonly type: "text-toggle"; readonly prop: "bold" | "italic" | "underline" }
  | { readonly type: "nudge"; readonly dx: number; readonly dy: number }
  | { readonly type: "tab-cycle"; readonly reverse: boolean }
  | { readonly type: "escape" };

export interface ShortcutKeyLike {
  readonly key: string;
  readonly code?: string;
  readonly ctrlKey?: boolean;
  readonly metaKey?: boolean;
  readonly altKey?: boolean;
  readonly shiftKey?: boolean;
  readonly isComposing?: boolean;
}

export interface MatchUnifiedShortcutContext {
  readonly inEditable?: boolean;
  readonly inInteractiveControl?: boolean;
  readonly unlockedCount?: number;
  readonly hasTextSelected?: boolean;
  readonly modalOpen?: boolean;
}

const NON_TEXT_INPUT_TYPES = new Set([
  "button",
  "checkbox",
  "color",
  "file",
  "hidden",
  "image",
  "radio",
  "range",
  "reset",
  "submit",
]);

function isTextInputElement(el: Element): boolean {
  const tag = el.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag === "INPUT") {
    const type = ((el as HTMLInputElement).type || "text").toLowerCase();
    return !NON_TEXT_INPUT_TYPES.has(type);
  }
  if ((el as HTMLElement).isContentEditable) return true;
  const ce = el.getAttribute("contenteditable");
  if (ce !== null && ce.toLowerCase() !== "false") return true;
  const role = el.getAttribute("role");
  return role === "textbox" || role === "searchbox" || role === "combobox" || role === "spinbutton";
}

export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  let curr: Element | null = target;
  while (curr) {
    if (isTextInputElement(curr)) return true;
    if (curr.getAttribute("contenteditable")?.toLowerCase() === "false") {
      return false;
    }
    curr = curr.parentElement;
  }
  return false;
}

export function isInteractiveTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (isEditableTarget(target)) return true;
  return Boolean(
    target.closest(
      'input[type="range"], [role="slider"], [data-testid="unified-layers-panel"], [role="tree"], [role="treeitem"], [role="listbox"], [role="tab"], [role="menuitem"]',
    ),
  );
}

function isLayersRegionTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return Boolean(
    target.closest('[data-testid="unified-layers-panel"], [role="tree"], [role="treeitem"]'),
  );
}

/**
 * Pure shortcut matcher covering both Word-style document commands and PS-style
 * canvas/group/layer actions without touching the DOM.
 */
export function matchUnifiedShortcut(
  event: ShortcutKeyLike,
  ctx: MatchUnifiedShortcutContext = {},
): UnifiedShortcutCommand | null {
  if (event.isComposing) return null;
  const mod = Boolean(event.ctrlKey || event.metaKey);
  const alt = Boolean(event.altKey);
  const shift = Boolean(event.shiftKey);
  const rawKey = event.key || "";
  const key = rawKey.toLowerCase();
  const code = event.code || "";

  if (rawKey === "Escape") {
    return { type: "escape" };
  }

  // Document Save & Print stay active inside non-modal editor inputs.
  if (!ctx.modalOpen && mod && !alt && key === "s") {
    return { type: "action", action: shift ? "save-as" : "save" };
  }
  if (!ctx.modalOpen && mod && !alt && !shift && key === "p") {
    return { type: "action", action: "print" };
  }

  if (ctx.modalOpen || ctx.inEditable) {
    return null;
  }

  const unlockedCount = ctx.unlockedCount ?? 0;

  if (mod && !alt) {
    if (!shift && key === "n") return { type: "action", action: "new" };
    if (!shift && key === "o") return { type: "action", action: "open-templates" };
    if (key === "z") return { type: "action", action: shift ? "redo" : "undo" };
    if (!shift && key === "y") return { type: "action", action: "redo" };
    // Let native copy/cut/paste events fire so external text/image clipboard works cleanly.
    if (!shift && (key === "x" || key === "c" || key === "v")) return null;
    if (!shift && key === "d") return { type: "action", action: "duplicate" };
    if (!shift && key === "a") return { type: "action", action: "select-all" };
    if (key === "g") return { type: "action", action: shift ? "ungroup" : "group" };
    if (!shift && key === "b" && ctx.hasTextSelected) {
      return { type: "text-toggle", prop: "bold" };
    }
    if (!shift && key === "i" && ctx.hasTextSelected) {
      return { type: "text-toggle", prop: "italic" };
    }
    if (!shift && key === "u" && ctx.hasTextSelected) {
      return { type: "text-toggle", prop: "underline" };
    }
    if (key === "]" || key === "}" || code === "BracketRight") {
      return { type: "action", action: shift ? "front" : "forward" };
    }
    if (key === "[" || key === "{" || code === "BracketLeft") {
      return { type: "action", action: shift ? "back" : "backward" };
    }
    if (key === "r" && unlockedCount > 0) {
      return { type: "action", action: shift ? "rotate-left" : "rotate-right" };
    }
    if (shift && (rawKey === ">" || code === "Period") && unlockedCount > 0) {
      return { type: "action", action: "step-larger" };
    }
    if (shift && (rawKey === "<" || code === "Comma") && unlockedCount > 0) {
      return { type: "action", action: "step-smaller" };
    }
    if (rawKey === "=" || rawKey === "+" || code === "Equal" || code === "NumpadAdd") {
      return { type: "action", action: "zoom-in" };
    }
    if (rawKey === "-" || rawKey === "_" || code === "Minus" || code === "NumpadSubtract") {
      return { type: "action", action: "zoom-out" };
    }
    if (!shift && (rawKey === "0" || code === "Digit0" || code === "Numpad0")) {
      return { type: "action", action: "zoom-fit" };
    }
    if (!shift && (rawKey === "1" || code === "Digit1" || code === "Numpad1")) {
      return { type: "action", action: "zoom-100" };
    }
    if (!shift && (rawKey === "'" || code === "Quote")) {
      return { type: "action", action: "toggle-grid" };
    }
    if (!shift && (rawKey === ";" || code === "Semicolon")) {
      return { type: "action", action: "toggle-guides" };
    }
    return null;
  }

  if (!mod && alt && !shift && rawKey === "Enter") {
    return { type: "action", action: "focus-properties" };
  }
  if (mod || alt) return null;

  if (!shift && rawKey === "F2") {
    return { type: "action", action: "edit-selected" };
  }
  if (rawKey === "Delete" || rawKey === "Backspace") {
    return { type: "action", action: "delete" };
  }
  if (!ctx.inInteractiveControl && rawKey === "Tab") {
    return { type: "tab-cycle", reverse: shift };
  }
  if (!ctx.inInteractiveControl && (rawKey === "?" || (shift && code === "Slash"))) {
    return { type: "action", action: "shortcuts-help" };
  }
  if (
    !ctx.inInteractiveControl &&
    (rawKey === "ArrowLeft" ||
      rawKey === "ArrowRight" ||
      rawKey === "ArrowUp" ||
      rawKey === "ArrowDown")
  ) {
    const step = shift ? 1 : 0.1;
    return {
      type: "nudge",
      dx: rawKey === "ArrowLeft" ? -step : rawKey === "ArrowRight" ? step : 0,
      dy: rawKey === "ArrowUp" ? -step : rawKey === "ArrowDown" ? step : 0,
    };
  }
  return null;
}

export interface SelectionCycleUnit {
  readonly kind: "group" | "object";
  readonly id: string;
  readonly objectIds: readonly string[];
}

/**
 * Cycles canvas selection across visible selectable units (top-level groups or objects
 * within the current `editingGroupId` scope) in document z-order.
 */
export function cycleUnifiedSelection(
  doc: UnifiedDocument,
  currentSelectedIds: readonly string[],
  editingGroupId: string | null,
  reverse = false,
): SelectionCycleUnit | null {
  const scopeGroups =
    editingGroupId !== null ? getGroupDescendantGroupIds(doc.groups, editingGroupId) : null;

  const units: SelectionCycleUnit[] = [];
  const groupUnitMap = new Map<string, number>();

  for (const obj of doc.objects) {
    if (!isEffectivelyVisible(doc, obj)) continue;
    if (scopeGroups !== null && (obj.parent_id === null || !scopeGroups.has(obj.parent_id))) {
      continue;
    }

    let topGroupId: string | null = null;
    if (obj.parent_id !== null && obj.parent_id !== editingGroupId) {
      const ancestors = getGroupAncestors(doc.groups, obj.parent_id);
      if (editingGroupId === null) {
        topGroupId = ancestors[ancestors.length - 1]?.id ?? null;
      } else {
        const idx = ancestors.findIndex((g) => g.id === editingGroupId);
        topGroupId =
          idx > 0
            ? (ancestors[idx - 1]?.id ?? null)
            : idx === -1
              ? (ancestors[ancestors.length - 1]?.id ?? null)
              : null;
      }
    }

    if (topGroupId !== null) {
      const existingIdx = groupUnitMap.get(topGroupId);
      if (existingIdx === undefined) {
        groupUnitMap.set(topGroupId, units.length);
        units.push({ kind: "group", id: topGroupId, objectIds: [obj.id] });
      } else {
        const existing = units[existingIdx];
        if (existing) {
          units[existingIdx] = {
            ...existing,
            objectIds: [...existing.objectIds, obj.id],
          };
        }
      }
    } else {
      units.push({ kind: "object", id: obj.id, objectIds: [obj.id] });
    }
  }

  if (units.length === 0) return null;
  const selSet = new Set(currentSelectedIds);
  const activeIdx = units.findIndex((u) => u.objectIds.some((id) => selSet.has(id)));
  const nextIdx =
    activeIdx < 0
      ? reverse
        ? units.length - 1
        : 0
      : (activeIdx + (reverse ? -1 : 1) + units.length) % units.length;
  return units[nextIdx] ?? null;
}

export interface UnifiedShortcutHandlers {
  readonly onNewDocument?: () => void | Promise<void>;
  readonly onOpenTemplates?: () => void | Promise<void>;
  readonly onSaveTemplate?: () => void | Promise<void>;
  readonly onSaveTemplateAs?: () => void | Promise<void>;
  readonly onOpenPrint?: () => void | Promise<void>;
  readonly onUploadImage?: (file: File) => Promise<UnifiedUploadedImageAsset>;
  readonly onFitCanvas?: () => void;
  readonly onZoom100?: () => void;
  readonly onFocusProperties?: () => void;
  readonly onOpenShortcutsHelp?: () => void;
  readonly onCloseModal?: () => void;
  readonly isModalOpen?: () => boolean;
  readonly onError?: (message: string) => void;
  readonly onNotify?: (message: string) => void;
}

export interface UseUnifiedShortcutsOptions {
  readonly store: UnifiedEditorStoreApi;
  readonly enabled?: boolean;
  readonly handlers?: UnifiedShortcutHandlers;
}

const ZOOM_STEP = 1.2;
const SCALE_STEP_FACTOR = 1.1;

function focusInspectorPane(): void {
  if (typeof document === "undefined") return;
  const inspector = document.querySelector<HTMLElement>('[data-testid="unified-shell-inspector"]');
  const firstControl = inspector?.querySelector<HTMLElement>(
    "input:not(:disabled), textarea:not(:disabled), select:not(:disabled), button:not(:disabled)",
  );
  firstControl?.focus();
}

function reportStoreFailure(
  code: UnifiedStoreErrorCode,
  onError?: (message: string) => void,
  ignoreCodes: readonly UnifiedStoreErrorCode[] = [],
): void {
  if (ignoreCodes.includes(code)) return;
  onError?.(translateUnifiedStoreError(code));
}

/**
 * Attaches global Word + PS keyboard shortcuts to the active `UnifiedEditorStore`.
 */
export function useUnifiedShortcuts({
  store,
  enabled = true,
  handlers,
}: UseUnifiedShortcutsOptions): void {
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;

  useEffect(() => {
    if (!enabled) return;

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const activeHandlers = handlersRef.current;
      const state = store.getState();
      const doc = state.document;
      const selectedSet = new Set(state.selectedIds);
      const unlockedSelected = doc.objects.filter(
        (obj) => selectedSet.has(obj.id) && !isEffectivelyLocked(doc, obj),
      );
      const hasTextSelected = unlockedSelected.some(
        (obj) => obj.type === "text" || obj.type === "datetime",
      );
      const modalOpen = activeHandlers?.isModalOpen?.() ?? false;

      const cmd = matchUnifiedShortcut(event, {
        inEditable: isEditableTarget(event.target),
        inInteractiveControl: isInteractiveTarget(event.target),
        unlockedCount: unlockedSelected.length,
        hasTextSelected,
        modalOpen,
      });
      if (!cmd) return;

      if (cmd.type === "escape") {
        if (modalOpen) {
          event.preventDefault();
          activeHandlers?.onCloseModal?.();
        } else if (state.editingTextId !== null) {
          event.preventDefault();
          state.setEditingTextId(null);
        } else if (state.editingGroupId !== null) {
          event.preventDefault();
          state.exitGroupEdit();
        } else if (state.selectedIds.length > 0 || state.selectedGroupIds.length > 0) {
          event.preventDefault();
          state.clearSelection();
        }
        return;
      }

      if (cmd.type === "nudge") {
        if (unlockedSelected.length === 0) return;
        event.preventDefault();
        const updates: UnifiedObjectBatchUpdate[] = unlockedSelected.map((obj) => ({
          id: obj.id,
          patch: {
            x_mm: Number((obj.x_mm + cmd.dx).toFixed(3)),
            y_mm: Number((obj.y_mm + cmd.dy).toFixed(3)),
          },
        }));
        const res = state.updateObjects(updates);
        if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
        return;
      }

      if (cmd.type === "tab-cycle") {
        const nextUnit = cycleUnifiedSelection(
          doc,
          state.selectedIds,
          state.editingGroupId,
          cmd.reverse,
        );
        if (!nextUnit) return;
        event.preventDefault();
        if (nextUnit.kind === "group") {
          state.selectGroup(nextUnit.id);
        } else {
          state.selectObject(nextUnit.id);
        }
        return;
      }

      if (cmd.type === "text-toggle") {
        const textTargets = unlockedSelected.filter(
          (obj) => obj.type === "text" || obj.type === "datetime",
        );
        if (textTargets.length === 0) return;
        event.preventDefault();
        const allEnabled = textTargets.every(
          (obj) => (obj.type === "text" || obj.type === "datetime") && Boolean(obj[cmd.prop]),
        );
        const updates: UnifiedObjectBatchUpdate[] = textTargets.map((obj) => ({
          id: obj.id,
          patch: { [cmd.prop]: !allEnabled },
        }));
        const res = state.updateObjects(updates);
        if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
        return;
      }

      if (cmd.action === "edit-selected") {
        if (isLayersRegionTarget(event.target)) return;
        if (
          typeof document !== "undefined" &&
          document.querySelector('[data-testid="unified-stage-root"]') !== null
        ) {
          return;
        }
        if (state.selectedIds.length === 1 && state.selectedIds[0]) {
          event.preventDefault();
          state.setEditingTextId(state.selectedIds[0]);
        }
        return;
      }

      event.preventDefault();
      const targetIds =
        state.selectedGroupIds.length > 0 ? state.selectedGroupIds : state.selectedIds;

      switch (cmd.action) {
        case "new":
          if (activeHandlers?.onNewDocument) void activeHandlers.onNewDocument();
          else state.newDocument();
          return;
        case "open-templates":
          void activeHandlers?.onOpenTemplates?.();
          return;
        case "save":
          void activeHandlers?.onSaveTemplate?.();
          return;
        case "save-as":
          void activeHandlers?.onSaveTemplateAs?.();
          return;
        case "print":
          void activeHandlers?.onOpenPrint?.();
          return;
        case "undo": {
          const res = state.undo();
          if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError, ["HISTORY_EMPTY"]);
          return;
        }
        case "redo": {
          const res = state.redo();
          if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError, ["HISTORY_EMPTY"]);
          return;
        }
        case "duplicate": {
          if (targetIds.length === 0) return;
          const res = state.duplicateObjects(targetIds);
          if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
          return;
        }
        case "select-all":
          state.selectAll();
          return;
        case "delete": {
          if (targetIds.length === 0) return;
          const res = state.removeObjects(targetIds);
          if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
          return;
        }
        case "group": {
          if (state.selectedIds.length < 2) return;
          const res = state.createGroup(state.selectedIds);
          if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
          return;
        }
        case "ungroup": {
          const res = state.ungroupSelection();
          if (!res.ok)
            reportStoreFailure(res.code, activeHandlers?.onError, ["GROUP_SELECTION_EMPTY"]);
          return;
        }
        case "front":
        case "forward":
        case "backward":
        case "back": {
          if (state.selectedGroupIds.length === 1 && state.selectedGroupIds[0]) {
            const res = state.moveGroupZOrder(state.selectedGroupIds[0], cmd.action);
            if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
          } else if (state.selectedIds.length > 0) {
            const res = state.reorderObjects(state.selectedIds, cmd.action);
            if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
          }
          return;
        }
        case "rotate-left":
        case "rotate-right": {
          if (state.selectedIds.length === 0) return;
          const res = state.rotateObjects(
            state.selectedIds,
            cmd.action === "rotate-left" ? -90 : 90,
          );
          if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
          return;
        }
        case "step-larger":
        case "step-smaller": {
          const updates = computeStepScaleUpdates(
            state,
            unlockedSelected,
            cmd.action === "step-larger" ? SCALE_STEP_FACTOR : 1 / SCALE_STEP_FACTOR,
          );
          if (updates.length === 0) return;
          const res = state.updateObjects(updates);
          if (!res.ok) reportStoreFailure(res.code, activeHandlers?.onError);
          return;
        }
        case "zoom-in":
          state.setZoom(state.zoom * ZOOM_STEP);
          return;
        case "zoom-out":
          state.setZoom(state.zoom / ZOOM_STEP);
          return;
        case "zoom-fit":
          if (activeHandlers?.onFitCanvas) activeHandlers.onFitCanvas();
          else state.resetViewport();
          return;
        case "zoom-100":
          if (activeHandlers?.onZoom100) activeHandlers.onZoom100();
          else state.setZoom(1);
          return;
        case "toggle-grid":
          state.setCanvasDisplayOptions({ showGrid: !state.showGrid });
          return;
        case "toggle-guides":
          state.setCanvasDisplayOptions({ showGuides: !state.showGuides });
          return;
        case "focus-properties":
          if (activeHandlers?.onFocusProperties) activeHandlers.onFocusProperties();
          else focusInspectorPane();
          return;
        case "shortcuts-help":
          activeHandlers?.onOpenShortcutsHelp?.();
          return;
      }
    };

    window.addEventListener("keydown", onKeyDown);
    const detachClipboard = attachUnifiedClipboard({
      store,
      isEditableTarget,
      getHandlers: () => handlersRef.current,
    });
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      detachClipboard();
    };
  }, [enabled, store]);
}
