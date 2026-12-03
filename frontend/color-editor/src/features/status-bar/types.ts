import type { UnifiedColorMode } from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";

export type StatusIssueSeverity = "error" | "warning" | "info";

export type StatusIssueSource = "document" | "device" | "color" | "print" | "import";

export interface StatusIssueAction {
  readonly id?: string;
  readonly label: string;
  readonly icon?: "sync";
  readonly onClick: () => void;
}

export interface StatusIssueConfirm {
  readonly label: string;
  readonly checked: boolean;
  readonly onChange: (checked: boolean) => void;
}

/**
 * Structurally compatible with `ColorCompatibilityIssue` from `features/color-mode/types.ts`
 * so `UnifiedEditorApp` can pass `controller.compatibility.issue` directly without adapters.
 */
export interface ColorCompatibilityIssueInput {
  readonly code: "color_exceeds_supply";
  readonly severity: "warning";
  readonly messageKey: string;
  readonly documentMode: UnifiedColorMode;
  readonly targetMode: UnifiedColorMode;
  readonly targetName?: string;
}

/** Normalized alert rendered inside the `!` issue drawer. */
export interface StatusIssueItem {
  readonly id: string;
  readonly code?: string;
  readonly category?: string;
  readonly action?: string;
  readonly severity: StatusIssueSeverity;
  readonly source: StatusIssueSource;
  /** Concise short label (<= 20 chars, target <= 15 chars). Detailed rationale stays out of UI. */
  readonly message: string;
  /** Optional canvas object ID allowing click-to-focus in the editor. */
  readonly targetObjectId?: string;
  readonly actions?: readonly StatusIssueAction[];
  /** Optional required confirmation toggle (rendered with left-label / right-slider ToggleSwitch). */
  readonly confirm?: StatusIssueConfirm | null;
}

/** Caller-provided alert entry accepted by the status bar issue aggregator. */
export interface ExternalStatusIssueInput {
  readonly id?: string;
  readonly code?: string;
  readonly category?: string;
  readonly action?: string;
  readonly severity?: StatusIssueSeverity;
  readonly source?: StatusIssueSource;
  readonly message?: string;
  readonly messageKey?: string;
  readonly targetObjectId?: string;
  readonly actions?: readonly StatusIssueAction[];
  readonly confirm?: StatusIssueConfirm | null;
}

export type StatusIssueInput = ExternalStatusIssueInput | string;

export interface StatusIssuesSummary {
  readonly items: readonly StatusIssueItem[];
  readonly count: number;
  readonly errorCount: number;
  readonly warningCount: number;
  readonly infoCount: number;
  readonly tone: "error" | "warning" | "info" | "none";
  readonly hasUnconfirmedConfirm: boolean;
  readonly unconfirmedKey: string;
}

export type StatusDraftStatusKind =
  | "idle"
  | "saving"
  | "saved"
  | "conflict"
  | "error"
  | "session_expired"
  | "paused";

/** Structurally compatible with `DraftSyncState` from `host/bridge.ts`. */
export interface StatusDraftState {
  readonly status: StatusDraftStatusKind;
  readonly updatedAt?: number | null;
  readonly message?: string | null;
  readonly hasUnsaved?: boolean;
  readonly draftCount?: number;
  readonly hasSavedTemplate?: boolean;
  readonly isBlank?: boolean;
}

export interface StatusDraftAction {
  readonly label: string;
  readonly onClick: () => void;
  readonly testId?: string;
}

export interface StatusDraftPresentation {
  readonly text: string;
  readonly tone: "neutral" | "warn" | "error";
  readonly action: StatusDraftAction | null;
}

export type StatusSelectionKind = "none" | "single" | "multi" | "group" | "table" | "table_cell";

export interface StatusSelectionSummary {
  readonly kind: StatusSelectionKind;
  readonly count: number;
  readonly label: string;
}

export type StatusDisplayUnit = LengthUnit;
