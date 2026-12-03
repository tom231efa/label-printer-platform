import type { MonoObject } from "../types/document.ts";
import type { FramePathsResult, FrameStyleSpec } from "../types/layout.ts";

export declare const FRAME_STROKE_RANGE: readonly [number, number];
export declare const FRAME_CORNER_RANGE: readonly [number, number];
export declare const FRAME_STYLES: readonly FrameStyleSpec[];
export declare const FRAME_IDS: ReadonlySet<string>;
export declare const DEFAULT_FRAME_STROKE_MM: number;

export declare function repeatCount(length: number, pitch: number, min?: number): number;
export declare function frameStyle(id: string): FrameStyleSpec | null;
/** Builds SVG path data for a frame style; throws an Error when `id` is unknown. */
export declare function framePaths(
  id: string,
  W: number,
  H: number,
  s: number,
  c: number,
): FramePathsResult;
export declare function frameSvg(
  id: string,
  options?: { width?: number; height?: number; stroke?: number; className?: string },
): string;
export declare function drawFrameObject(
  ctx: CanvasRenderingContext2D,
  object: MonoObject,
  w: number,
  h: number,
  scale: number,
): void;
/** Validates a frame object's `frame_id`, `stroke_mm`, and `corner_mm`; throws an Error when invalid. */
export declare function validateFrameObject(o: Partial<MonoObject>): void;
