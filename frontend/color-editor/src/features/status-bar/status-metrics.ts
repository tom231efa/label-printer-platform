import { t } from "../../i18n/index.ts";
import {
  formatDisplayLength,
  formatUnitizedMmText,
  type UnifiedCanvasSpec,
} from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import type { UnifiedEditorStore } from "../../store/index.ts";
import type {
  StatusDraftAction,
  StatusDraftPresentation,
  StatusDraftState,
  StatusSelectionSummary,
} from "./types.ts";

/** Converts `W × H mm` and `N mm` length tokens inside status text to `unit` (mm <= 2, in <= 3). */
export function formatStatusUnitizedMmText(text: string, unit: LengthUnit): string {
  return formatUnitizedMmText(text, unit);
}

/** Formats physical label dimensions concisely in mm (<= 2 decimals) or inches (<= 3 decimals). */
export function formatPhysicalSize(canvas: UnifiedCanvasSpec, unit: LengthUnit = "mm"): string {
  const width = formatDisplayLength(canvas.width_mm, unit);
  const height = formatDisplayLength(canvas.height_mm, unit);
  return unit === "in"
    ? t("statusBar.sizeIn", { width, height })
    : t("statusBar.sizeMm", { width, height });
}

/** Formats current selection state; returns empty label when nothing is selected. */
export function formatSelectionSummary(
  selection: Pick<
    UnifiedEditorStore,
    "selectedIds" | "selectedGroupIds" | "selectedTableId" | "selectedTableCell"
  >,
): StatusSelectionSummary {
  if (selection.selectedTableId !== null && selection.selectedTableCell !== null) {
    return {
      kind: "table_cell",
      count: 1,
      label: t("statusBar.selection.tableCell", {
        row: selection.selectedTableCell.row + 1,
        col: selection.selectedTableCell.col + 1,
      }),
    };
  }
  if (selection.selectedTableId !== null) {
    return {
      kind: "table",
      count: 1,
      label: t("statusBar.selection.table"),
    };
  }
  if (selection.selectedGroupIds.length === 1) {
    const count = selection.selectedIds.length;
    return {
      kind: "group",
      count,
      label: t("statusBar.selection.group", { count }),
    };
  }
  if (selection.selectedIds.length > 0) {
    const count = selection.selectedIds.length;
    return {
      kind: count === 1 ? "single" : "multi",
      count,
      label: t("statusBar.selection.count", { count }),
    };
  }
  return { kind: "none", count: 0, label: "" };
}

function formatSavedTime(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  if (Number.isNaN(date.getTime())) return "";
  const hours = String(date.getHours()).padStart(2, "0");
  const minutes = String(date.getMinutes()).padStart(2, "0");
  return `${hours}:${minutes}`;
}

export interface ResolveDraftPresentationParams {
  readonly draftState?: StatusDraftState | null;
  readonly isDirty: boolean;
  readonly isBlank?: boolean;
  readonly draftAction?: StatusDraftAction | null;
  readonly onForkDraft?: () => void;
  readonly onOpenDrafts?: () => void;
}

/** Resolves concise draft sync text, visual tone, and optional action button. */
export function resolveDraftPresentation({
  draftState,
  isDirty,
  isBlank,
  draftAction,
  onForkDraft,
  onOpenDrafts,
}: ResolveDraftPresentationParams): StatusDraftPresentation {
  if (!draftState) {
    if (isDirty || isBlank === false) {
      return {
        text: t("statusBar.draft.unsaved"),
        tone: "warn",
        action: draftAction ?? null,
      };
    }
    return {
      text: t("uFix.state.notTemplate"),
      tone: "neutral",
      action: draftAction ?? null,
    };
  }

  const dirty = draftState.hasUnsaved ?? isDirty;
  const hasSavedTemplate = Boolean(draftState.hasSavedTemplate);
  const blank = draftState.isBlank ?? isBlank ?? true;

  switch (draftState.status) {
    case "conflict":
      return {
        text: t("statusBar.draft.conflict"),
        tone: "warn",
        action:
          draftAction ??
          (onForkDraft
            ? {
                label: t("statusBar.draft.fork"),
                onClick: onForkDraft,
                testId: "status-bar-fork-draft",
              }
            : null),
      };
    case "session_expired":
      return {
        text: t("statusBar.draft.expired"),
        tone: "error",
        action: draftAction ?? null,
      };
    case "saving":
      return {
        text: t("statusBar.draft.saving"),
        tone: "neutral",
        action: draftAction ?? null,
      };
    case "saved": {
      if (dirty) {
        return {
          text: t("statusBar.draft.unsaved"),
          tone: "warn",
          action: draftAction ?? null,
        };
      }
      if (typeof draftState.updatedAt === "number" && draftState.updatedAt > 0) {
        const time = formatSavedTime(draftState.updatedAt);
        if (time) {
          return {
            text: t("uFix.state.draftSavedAt", { time }),
            tone: "neutral",
            action: draftAction ?? null,
          };
        }
      }
      return {
        text: t("uFix.state.draftSaved"),
        tone: "neutral",
        action: draftAction ?? null,
      };
    }
    case "error": {
      const msg = draftState.message?.trim();
      return {
        text: msg ? msg : t("statusBar.draft.saveFailed"),
        tone: "error",
        action: draftAction ?? null,
      };
    }
    case "paused":
      return {
        text: t("statusBar.draft.paused"),
        tone: "warn",
        action: draftAction ?? null,
      };
    default: {
      if (dirty) {
        return {
          text: t("statusBar.draft.unsaved"),
          tone: "warn",
          action: draftAction ?? null,
        };
      }
      if (hasSavedTemplate) {
        return {
          text: t("statusBar.draft.saved"),
          tone: "neutral",
          action: draftAction ?? null,
        };
      }
      if (blank) {
        const availableCount = draftState.draftCount ?? 0;
        if (availableCount > 0) {
          return {
            text: t("statusBar.draft.available", { count: availableCount }),
            tone: "neutral",
            action:
              draftAction ??
              (onOpenDrafts
                ? {
                    label: t("statusBar.draft.restore"),
                    onClick: onOpenDrafts,
                    testId: "status-bar-open-drafts",
                  }
                : null),
          };
        }
        return {
          text: t("uFix.state.notTemplate"),
          tone: "neutral",
          action: draftAction ?? null,
        };
      }
      return {
        text: t("statusBar.draft.unsaved"),
        tone: "warn",
        action: draftAction ?? null,
      };
    }
  }
}
