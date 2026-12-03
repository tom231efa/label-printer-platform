import type { MonoDocument, MonoRectBox } from "../types/document.ts";
import type {
  HeatShrinkPreset,
  LabeledItem,
  PunchdownBlockTypeSpec,
  SelfLamPreset,
  WireGaugePreset,
} from "../types/layout.ts";
import type { MarginContextLike } from "./editor-model.d.ts";

export declare const BROTHER_AWG_PRESETS: readonly WireGaugePreset[];
export declare const BROTHER_CABLE_PRESETS: readonly WireGaugePreset[];
export declare const EPSON_WIRE_PRESETS: readonly WireGaugePreset[];
export declare const WIRE_GAUGE_PRESETS: readonly WireGaugePreset[];
export declare const SELF_LAMINATING_PRESETS: readonly SelfLamPreset[];
export declare const HEAT_SHRINK_PRESETS: readonly HeatShrinkPreset[];
export declare const PANEL_SEPARATORS: readonly LabeledItem[];
export declare const FLAG_LAYOUTS: readonly LabeledItem[];
export declare const PUNCHDOWN_BLOCK_TYPES: readonly PunchdownBlockTypeSpec[];
export declare const PUNCHDOWN_SEQUENCES: readonly LabeledItem[];
export declare const TEXT_DIRECTIONS: readonly LabeledItem[];

export declare function findWirePreset(id: string | null | undefined): WireGaugePreset | null;
export declare function findSelfLamPreset(id: string | null | undefined): SelfLamPreset | null;
export declare function findTubePreset(id: string | null | undefined): HeatShrinkPreset | null;

export declare function parseBlockRatios(raw: unknown, count: number): number[];
/** Rotates a landscape-generated document and its `objects` and `guide_regions` array to portrait in place. */
export declare function orientGeneratedLayoutToPortrait(doc: MonoDocument): void;
/** Mutates `doc.margins_mm` in place so margins remain valid for `doc` dimensions. */
export declare function sanitizeLayoutMargins(doc: MonoDocument): void;
export declare function layoutContentBox(
  doc: MonoDocument,
  context?: MarginContextLike | null,
): MonoRectBox;

export declare function cableLayout(
  document: MonoDocument,
  type: { id: string; layout?: string; width_mm?: number; height_mm?: number },
  rawOptions?: Record<string, unknown>,
): MonoDocument | null;
