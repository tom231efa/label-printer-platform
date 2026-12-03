import type {
  MonoObject,
  MonoTextAlign,
  MonoTextBaseline,
  MonoTextBgFill,
  MonoTextBoxMode,
  MonoTextEffect,
  MonoTextValign,
} from "../types/document.ts";
import type {
  FramePaddingPx,
  LabeledItem,
  MeasureCharFn,
  TextBoxPresetFlags,
  TextLayoutResult,
} from "../types/layout.ts";

export declare const TEXT_BOX_MODE_IDS: readonly MonoTextBoxMode[];
export declare const TEXT_EFFECT_IDS: readonly MonoTextEffect[];
export declare const TEXT_ALIGN_IDS: readonly MonoTextAlign[];
export declare const TEXT_VALIGN_IDS: readonly MonoTextValign[];
export declare const TEXT_BASELINE_IDS: readonly MonoTextBaseline[];
export declare const TEXT_BG_FILL_IDS: readonly MonoTextBgFill[];
export declare const MIN_SHRINK_FONT_MM: number;
export declare const MAX_FONT_MM: number;

export declare function textBoxModesForAdapter(
  adapter?: string,
): Array<LabeledItem<MonoTextBoxMode> & { wrap: boolean; fixFrame: boolean; tip: string }>;
export declare function textEffectsForAdapter(adapter?: string): LabeledItem<MonoTextEffect>[];
export declare function textAlignLabelsForAdapter(adapter?: string): Record<MonoTextAlign, string>;

export declare function textBoxPresetFlags(mode: MonoTextBoxMode): TextBoxPresetFlags;
export declare function effectiveTextBoxMode(
  object: Partial<MonoObject> | null | undefined,
): MonoTextBoxMode;
export declare function effectiveTextEffect(
  object: Partial<MonoObject> | null | undefined,
): MonoTextEffect;

export declare function formatThousandSeparator(text: string): string;
export declare function applyTextDisplayTransforms(
  text: string | null | undefined,
  object: Partial<MonoObject> | null | undefined,
): string;

export declare function measureLineWidth(
  measureChar: MeasureCharFn,
  line: string,
  fontPx: number,
  spacingPx: number,
  sx: number,
): number;

export declare function wrapParagraph(
  measureChar: MeasureCharFn,
  paragraph: string,
  fontPx: number,
  maxWidthPx: number,
  spacingPx: number,
  sx: number,
): string[];

export declare function wrapTextLines(
  measureChar: MeasureCharFn,
  text: string,
  fontPx: number,
  maxWidthPx: number,
  spacingPx: number,
  sx: number,
): string[];

export declare function framePaddingPx(object: Partial<MonoObject>, scale: number): FramePaddingPx;

export declare function layoutText(
  measureChar: MeasureCharFn,
  object: Partial<MonoObject>,
  rawText: string,
  boxW: number,
  boxH: number,
  scale: number,
): TextLayoutResult;

export declare function fitTextFontSizeForBox(
  measureChar: MeasureCharFn,
  object: Partial<MonoObject>,
  rawText: string,
  boxWidthMm: number,
  boxHeightMm: number,
  scale: number,
): number;

/** Validates text box mode, effect, alignment, and related properties; throws an Error when invalid. */
export declare function validateTextFields(o: Partial<MonoObject>): void;
