import type { LabelStylePalette } from "../types/supply.ts";

export declare const LABEL_STYLE_PALETTE: Readonly<LabelStylePalette>;
export declare const C: Readonly<LabelStylePalette>;
export declare const LABEL_STROKE: number;

export declare function n(v: number): number;
export declare function rect(
  x: number,
  y: number,
  w: number,
  h: number,
  options?: { r?: number; fill?: string; stroke?: string; width?: number; extra?: string },
): string;
export declare function line(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  stroke: string,
  width?: number,
  extra?: string,
): string;
export declare function dot(cx: number, cy: number, r: number, fill: string): string;
export declare function path(
  d: string,
  fill: string,
  stroke?: string,
  width?: number,
  extra?: string,
): string;
export declare function label(x: number, y: number, w: number, h: number, r?: number): string;
export declare function textBar(x1: number, y: number, x2: number, width?: number): string;
export declare function chars(
  x: number,
  y: number,
  text: string,
  size?: number,
  extra?: string,
): string;
export declare function column(
  x: number,
  top: number,
  step: number,
  letters: Iterable<string>,
  size?: number,
): string;
