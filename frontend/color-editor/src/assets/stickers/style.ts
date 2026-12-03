/**
 * Shared drawing style for every sticker: a 100 x 100 box, flat fills, a 6-unit outline on the
 * silhouette and 4-unit inner details. Corners are rounded with tangent curves so the outline
 * looks the same whatever line join the renderer uses.
 */
import { BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE } from "../../model/index.ts";
import type { StickerCategory, StickerDef, VectorPath } from "../types.ts";

export const BOX = { width: 100, height: 100 } as const;
/** Outline weight of the main silhouette, in box units. */
export const LINE = 6;
/** Weight of inner detail lines, in box units. */
export const DETAIL = 4;
/** Corner radius used for polygon silhouettes. */
export const ROUND = 5;

/** Full-colour palette shared by the set; one restrained hue family. */
export const INK = "#2B2F36";
export const PAPER = "#FFFFFF";
export const CREAM = "#FFF4DC";
export const RED = "#E05A4F";
export const ORANGE = "#F2A541";
export const YELLOW = "#F7D154";
export const GREEN = "#5BAA6A";
export const LEAF = "#8CC87A";
export const TEAL = "#3FA7A0";
export const BLUE = "#4A8FD9";
export const SKY = "#BFE0F5";
export const PINK = "#EC8BA8";
export const BROWN = "#B9875A";
export const TAN = "#E6C08F";

export const B = BICOLOR_BLACK;
export const R = BICOLOR_RED;
export const W = BICOLOR_WHITE;

/** Filled shape without outline. */
export function solid(d: string, slot: string, evenodd = false): VectorPath {
  return evenodd
    ? { d, fill: { slot }, stroke: null, fillRule: "evenodd" }
    : { d, fill: { slot }, stroke: null };
}

/** Filled shape with the outline slot drawn on top. */
export function outlined(d: string, slot: string, width: number = LINE): VectorPath {
  return { d, fill: { slot }, stroke: { slot: "outline" }, strokeWidth: width };
}

/** Open or closed line without fill. */
export function line(d: string, slot: string, width: number = DETAIL): VectorPath {
  return { d, fill: null, stroke: { slot }, strokeWidth: width };
}

export function sticker(
  category: StickerCategory,
  name: string,
  paths: readonly VectorPath[],
  palette: Readonly<Record<string, string>>,
  bicolorPalette: Readonly<Record<string, string>>,
): StickerDef {
  const id = `${category}-${name}`;
  return {
    id,
    category,
    labelKey: `assets.sticker.${id}`,
    box: BOX,
    paths,
    palette,
    bicolorPalette,
  };
}
