import type { LabelStylePalette } from "../types/supply.ts";

export declare const LABEL_STYLE_ART_IDS: readonly string[];
export declare const LABEL_STYLE_PALETTE: Readonly<LabelStylePalette>;

export declare function labelStyleArt(id: string, options?: { title?: string }): string;
