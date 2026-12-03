import type {
  EquipmentTemplateSpec,
  HeatShrinkPreset,
  LabeledItem,
  PunchdownBlockTypeSpec,
  RibbonDefaults,
  SelfLamPreset,
  WireGaugePreset,
} from "../types/layout.ts";

export declare const RIBBON_DEFAULTS: Readonly<RibbonDefaults>;
export declare const EQUIPMENT_TEMPLATES: readonly EquipmentTemplateSpec[];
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

export declare function layoutParamsMarkup(): string;
export declare function syncLayoutPresetControl(dialog: Element, target: Element): void;
export declare function readLayoutDialogParams(
  dialog: Element,
  selectedId: string,
): Record<string, unknown>;
