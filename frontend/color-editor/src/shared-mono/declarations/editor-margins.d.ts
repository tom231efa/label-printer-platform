import type { LengthUnit, MonoDocument, MonoMargins } from "../types/document.ts";
import type {
  MarginAxisLimits,
  MarginEditResult,
  MarginGroupInspection,
  MarginLockToggleResult,
  MarginSplit,
} from "../types/layout.ts";
import type { PrintCapabilities, PrintModeProfile } from "../types/print.ts";

export declare const MIN_CONTENT_MM: number;

export declare function areAllMarginsEqual(margins: MonoMargins | null | undefined): boolean;
export declare function inspectMarginGroups(doc: MonoDocument): MarginGroupInspection;

export declare function marginAxisLimits(
  doc: MonoDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
): MarginAxisLimits;

export declare function evaluateMarginEdit(
  doc: MonoDocument,
  options: {
    axis: "vertical" | "horizontal";
    valueMm: number;
    locked: boolean;
    capabilities?: PrintCapabilities | null;
    profile?: PrintModeProfile | null;
    unit?: LengthUnit;
    runAutoLength?: ((doc: MonoDocument) => void) | null;
  },
): MarginEditResult;

export declare function evaluateMarginLockToggle(
  doc: MonoDocument,
  nextLocked: boolean,
  options?: {
    capabilities?: PrintCapabilities | null;
    profile?: PrintModeProfile | null;
    unit?: LengthUnit;
    runAutoLength?: ((doc: MonoDocument) => void) | null;
  },
): MarginLockToggleResult;

export declare function formatActualMarginSummary(
  split: MarginSplit | null | undefined,
  unit?: LengthUnit,
  groupState?: MarginGroupInspection | null,
): string;
