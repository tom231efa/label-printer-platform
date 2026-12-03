import type { MonoDocument, MonoImageSettings } from "../types/document.ts";
import type {
  BuiltinTemplateCategory,
  BuiltinTemplateEntry,
  BuiltinTemplatePackJson,
} from "../types/layout.ts";

export declare const DIE_CUT: "die";
export declare const TEMPLATE_CATEGORIES: readonly BuiltinTemplateCategory[];
export declare const TEMPLATE_TAPES: readonly number[];

export declare function readTemplatePack(pack: BuiltinTemplatePackJson): BuiltinTemplateEntry[];

export declare function loadBuiltinTemplates(
  fetchText?: (url: URL | string) => Promise<string>,
): Promise<BuiltinTemplateEntry[]>;

export declare function tapeGroup(entry: BuiltinTemplateEntry): number | "die";
export declare function categoryName(id: string): string;
export declare function matchesQuery(entry: BuiltinTemplateEntry, query: string): boolean;

export declare function filterTemplates(
  list: BuiltinTemplateEntry[],
  options?: {
    category?: string;
    tape?: string | number;
    query?: string;
    loadedTape?: number | null;
  },
): BuiltinTemplateEntry[];

export declare function prepareBuiltinDocument(
  entry: BuiltinTemplateEntry,
  options?: {
    printableCrossMm?: number | null;
    loadedTape?: number | null;
    imageSettings?: MonoImageSettings | null;
  },
): MonoDocument;

/** Scales a continuous-tape document and all its objects/margins/guides in place by factor `k`. */
export declare function scaleTapeDocument(doc: MonoDocument, k: number, crossMm: number): void;
