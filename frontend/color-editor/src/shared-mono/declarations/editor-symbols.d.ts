import type { MonoObject } from "../types/document.ts";
import type { SymbolLayer, SymbolLibrary, SymbolPackJson, SymbolRecord } from "../types/layout.ts";

export declare const SYMBOL_GRID: number;
export declare const SYMBOL_PACKS: readonly string[];
export declare const SYMBOL_ID_PATTERN: RegExp;

export declare function circlePath(cx: number, cy: number, r: number, reverse?: boolean): string;
export declare function rectPath(
  x: number,
  y: number,
  w: number,
  h: number,
  r?: number,
  reverse?: boolean,
): string;
export declare function polygonPath(points: Array<[number, number]>): string;
export declare function insetPolygon(
  points: Array<[number, number]>,
  t: number,
): { outer: Array<[number, number]>; inner: Array<[number, number]> };
/** Compiles a symbol's shape program `d` into layers; throws an Error on invalid syntax or no visible shapes. */
export declare function compileSymbol(d: string): SymbolLayer[];
/** Builds a searchable symbol library from parsed packs; throws an Error on invalid or duplicate symbol IDs. */
export declare function buildSymbolLibrary(packs: readonly SymbolPackJson[]): SymbolLibrary;
export declare function loadSymbolLibrary(
  fetchText?: (url: URL | string) => Promise<string>,
): Promise<SymbolLibrary>;
export declare function loadedSymbolLibrary(): SymbolLibrary | null;
export declare function searchSymbols(library: SymbolLibrary, query: string): SymbolRecord[];
export declare function symbolSvg(
  symbol: {
    readonly layers: ReadonlyArray<{ readonly cut: boolean; readonly paths: readonly string[] }>;
  },
  options?: { className?: string },
): string;
export declare function drawSymbolLayers(
  ctx: CanvasRenderingContext2D,
  layers: ReadonlyArray<{ readonly cut: boolean; readonly paths: readonly string[] }>,
  w: number,
  h: number,
): void;
/** Validates `o.symbol_id`; throws an Error when invalid. */
export declare function validateSymbolObject(o: Partial<MonoObject>): void;
