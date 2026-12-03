/**
 * Contract between the original asset library (this directory) and its consumers
 * (canvas renderer, side panels, export). Assets are plain data: no React, no DOM.
 *
 * All artwork is described as vector paths so that it can be recoloured at run time
 * and rendered identically on screen and in the print export.
 */
import type { ColorDocument, ColorMode, PageFrameContourKind } from "../model/index.ts";

/** A colour taken from a named palette slot, or a fixed colour that never changes. */
export type PaintRef = { readonly slot: string } | { readonly color: string };

export interface VectorPath {
  /** SVG path data, in the coordinate box of the asset that owns it. */
  readonly d: string;
  readonly fill: PaintRef | null;
  readonly stroke: PaintRef | null;
  /**
   * Stroke width in box units. Required when `stroke` is set.
   * Renderers always draw asset strokes with butt caps and miter joins; artwork is designed for that.
   */
  readonly strokeWidth?: number;
  readonly fillRule?: "nonzero" | "evenodd";
  /** 0..1, defaults to 1. */
  readonly opacity?: number;
}

export interface AssetBox {
  readonly width: number;
  readonly height: number;
}

export const STICKER_CATEGORIES = ["nature", "food", "celebration", "office", "symbols"] as const;
export type StickerCategory = (typeof STICKER_CATEGORIES)[number];

export interface StickerDef {
  readonly id: string;
  readonly category: StickerCategory;
  /** Key into the interface dictionary; the asset itself carries no display text. */
  readonly labelKey: string;
  readonly box: AssetBox;
  readonly paths: readonly VectorPath[];
  /** Default colour per slot in full-colour documents. Keys are the slot names used by `paths`. */
  readonly palette: Readonly<Record<string, string>>;
  /** Default colour per slot in black/red documents; only black, red and white are allowed. */
  readonly bicolorPalette: Readonly<Record<string, string>>;
}

/** Slot names shared by patterns and frames; they map to the document's primary and secondary colours. */
export const TWO_TONE_SLOTS = ["primary", "secondary"] as const;
export type TwoToneSlot = (typeof TWO_TONE_SLOTS)[number];

export interface TwoToneDefaults {
  readonly primary: string;
  readonly secondary: string;
}

export interface PatternDef {
  readonly id: string;
  readonly labelKey: string;
  /** One seamless tile. `paths` use only the slots in `TWO_TONE_SLOTS`. */
  readonly tile: AssetBox;
  /** Physical width of one tile at scale 1, in millimetres. */
  readonly tileWidthMm: number;
  readonly paths: readonly VectorPath[];
  readonly defaults: TwoToneDefaults;
  readonly bicolorDefaults: TwoToneDefaults;
}

export interface FrameRenderInput {
  /** Size of the area the frame surrounds, in millimetres, after the inset is applied. */
  readonly widthMm: number;
  readonly heightMm: number;
  /** Multiplier for line weights; 1 is the designed weight. */
  readonly strokeScale: number;
  /** Target contour geometry (`"rect"` by default; `"round"` or `"oval"` on curved die-cut media). */
  readonly contour?: PageFrameContourKind;
}

export interface FrameDef {
  readonly id: string;
  readonly labelKey: string;
  /**
   * Builds the frame for a given size. Returned paths are in millimetres with the origin at the
   * top-left corner of the framed area and use only the slots in `TWO_TONE_SLOTS`. Must be pure,
   * and corners and repeats must adapt to the size without stretching.
   */
  readonly render: (input: FrameRenderInput) => readonly VectorPath[];
  readonly defaults: TwoToneDefaults;
  readonly bicolorDefaults: TwoToneDefaults;
}

export interface TemplateDef {
  readonly id: string;
  readonly labelKey: string;
  readonly colorMode: ColorMode;
  /** Roll width this template is designed for, in millimetres. */
  readonly rollWidthMm: number;
  /** Returns a fresh document that passes model validation; object ids are assigned by the caller's factory. */
  readonly build: (newId: () => string) => ColorDocument;
}
