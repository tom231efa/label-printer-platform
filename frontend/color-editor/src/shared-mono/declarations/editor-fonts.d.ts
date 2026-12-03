import type { MonoDocument, MonoObject, MonoStorageLike } from "../types/document.ts";
import type {
  FontAvailabilityProbe,
  FontCategoryId,
  FontPlatform,
  FontPreset,
  FontSelectGroup,
  LabeledItem,
  LocalFontFaceLike,
  LocalFontQueryResult,
} from "../types/layout.ts";

export declare const RECENT_FONTS_STORAGE_KEY: "lp.editor.recent_fonts";
export declare const MAX_RECENT_FONTS: number;
export declare const MAX_FONT_NAME_LENGTH: number;
export declare const FONT_CATEGORIES: readonly LabeledItem<FontCategoryId>[];
export declare const PRESET_FONTS_BY_PLATFORM: Readonly<
  Record<FontPlatform, readonly FontPreset[]>
>;

export declare function normalizeFontName(name: unknown): string;
export declare function detectPlatform(
  nav?: {
    userAgent?: string;
    platform?: string;
    userAgentData?: { platform?: string };
  } | null,
): FontPlatform;
export declare function fontDisplayName(family: string): string;
export declare function fontCategory(family: string): FontCategoryId;

export declare function createFontAvailabilityProbe(options?: {
  platform?: FontPlatform;
  localFamilies?: Iterable<string> | null;
  measureTextWidth?: ((fontSpec: string, text: string) => number) | null;
}): FontAvailabilityProbe;

export declare function registerLocalFontFamilies(families: Iterable<string>): void;
export declare function unregisterLocalFontFamilies(families: Iterable<string>): void;
export declare function isFontAvailable(
  family: string,
  options?: { isAvailable?: ((family: string) => boolean) | null },
): boolean;

export declare function getAvailablePresetFonts(options?: {
  platform?: FontPlatform;
  isAvailable?: ((family: string) => boolean) | null;
}): FontPreset[];

export declare function defaultFontFamily(options?: {
  platform?: FontPlatform;
  isAvailable?: ((family: string) => boolean) | null;
}): string;

export declare function buildFontFamilyStack(
  family: string,
  options?: { platform?: FontPlatform },
): string;

export declare function buildCanvasFont(
  object: Partial<MonoObject>,
  fontPx: number,
  options?: { platform?: FontPlatform },
): string;

export declare function findMissingDocumentFonts(
  doc: Pick<MonoDocument, "objects"> | null | undefined,
  options?: { isAvailable?: ((family: string) => boolean) | null },
): string[];

export declare function missingFontsWarning(missing: string[]): string;
export declare function getRecentFonts(storage?: MonoStorageLike | null): string[];
export declare function recordRecentFont(
  family: string,
  storage?: MonoStorageLike | null,
): string[];
export declare function isLocalFontAccessSupported(
  win?: { queryLocalFonts?: unknown; isSecureContext?: boolean } | null,
): boolean;
/** Queries system fonts via Local Font Access API; throws an Error if unsupported or permission denied. */
export declare function querySystemFonts(
  win?: {
    queryLocalFonts?: () => Promise<Iterable<{ family?: string }>>;
    isSecureContext?: boolean;
  } | null,
): Promise<string[]>;
export declare function querySystemFontsDetailed(
  win?: {
    queryLocalFonts?: () => Promise<Iterable<LocalFontFaceLike>>;
    isSecureContext?: boolean;
  } | null,
): Promise<LocalFontQueryResult>;
export declare function filterFontFamilies(families: readonly string[], query: string): string[];

export declare function buildFontSelectGroups(options?: {
  selectedFamily?: string;
  platform?: FontPlatform;
  isAvailable?: ((family: string) => boolean) | null;
  recentFamilies?: readonly string[];
  localFamilies?: readonly string[];
}): FontSelectGroup[];
