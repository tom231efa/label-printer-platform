import type { MonoObject } from "../types/document.ts";
import type { TextLayoutResult } from "../types/layout.ts";

export declare function textPatternTile(
  kind: "stripe" | "checker" | string,
  cell?: number,
): { width: number; height: number; pixels: Int8Array };

export declare function drawText(
  ctx: CanvasRenderingContext2D,
  object: MonoObject,
  text: string,
  width: number,
  height: number,
  scale: number,
): { fits: boolean; reason?: string; layout?: TextLayoutResult };
