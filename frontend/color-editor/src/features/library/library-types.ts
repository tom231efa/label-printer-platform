import { UnifiedSnippetError } from "../../assets/unified-catalog.ts";
import type {
  BarcodeGenerateRequest,
  BarcodeGenerateResponse,
  EditorKind,
  EditorKindFilter,
  LabelIdentifyRequest,
  LabelIdentifyResponse,
  RawUnifiedDraftSnapshot,
  UnifiedDraftListItem,
  UnifiedDraftRecord,
  UnifiedTemplateListItem,
  UnifiedTemplateRecord,
} from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import { COLOR_MODE_RANK, type UnifiedColorMode } from "../../model/index.ts";

export { COLOR_MODE_RANK };

export function exceedsColorMode(
  mode: UnifiedColorMode,
  maxMode: UnifiedColorMode | null | undefined,
): boolean {
  if (!maxMode) return false;
  return COLOR_MODE_RANK[mode] > COLOR_MODE_RANK[maxMode];
}

export function isHigherColorMode(
  targetMode: UnifiedColorMode,
  currentMode: UnifiedColorMode,
): boolean {
  return COLOR_MODE_RANK[targetMode] > COLOR_MODE_RANK[currentMode];
}

/**
 * Payload emitted when selecting a template/draft/imported file or clicking an upgrade CTA
 * requires outer `features/color-mode/` coordination (higher color mode or exceeding device/supply).
 */
export interface LibraryColorModeTransitionRequest {
  readonly source: "template" | "draft" | "import" | "drawer";
  readonly previousMode: UnifiedColorMode;
  readonly targetMode: UnifiedColorMode;
  readonly deviceMaxColorMode?: UnifiedColorMode | null;
  readonly exceedsDevice: boolean;
  readonly itemName?: string;
}

export interface LibraryUploadedImage {
  readonly assetId: string;
  readonly naturalWidth: number;
  readonly naturalHeight: number;
}

/** Structural subset of `UnifiedHostApiClient` needed by `TemplateLibraryModal`. */
export interface UnifiedLibraryTemplateHost {
  listTemplates(editorKind?: EditorKindFilter): Promise<readonly UnifiedTemplateListItem[]>;
  getTemplate?<TDoc = unknown>(
    id: string,
    editorKind?: EditorKindFilter,
  ): Promise<UnifiedTemplateRecord<TDoc>>;
  deleteTemplate?(id: string, revision: number, editorKind?: EditorKind): Promise<void>;
  generateBarcode?(
    input: BarcodeGenerateRequest,
    options?: { readonly signal?: AbortSignal },
  ): Promise<BarcodeGenerateResponse>;
  prepareReplaceDocument?(
    reason: "new" | "template" | "draft" | "import" | "route",
    targetDraftId?: string | null,
  ): Promise<boolean>;
}

/** Structural subset of `UnifiedHostApiClient` / `UnifiedDraftManager` needed by `DraftsModal`. */
export interface UnifiedLibraryDraftHost {
  listDrafts(editorKind?: EditorKindFilter): Promise<readonly UnifiedDraftListItem[]>;
  getDraft?<TSnapshot = RawUnifiedDraftSnapshot>(
    id: string,
    editorKind?: EditorKindFilter,
  ): Promise<UnifiedDraftRecord<TSnapshot>>;
  deleteDraft?(id: string, revision: number, editorKind?: EditorKind): Promise<void>;
  saveNow?(options?: { readonly manual?: boolean }): Promise<unknown>;
  prepareReplaceDocument?(
    reason: "new" | "template" | "draft" | "import" | "route",
    targetDraftId?: string | null,
  ): Promise<boolean>;
}

/** Structural subset of `UnifiedHostApiClient` needed by `UnifiedLabelImportModal`. */
export interface UnifiedLabelImportHost {
  identifyLabelFile(payload: LabelIdentifyRequest): Promise<LabelIdentifyResponse>;
  generateBarcode?(
    input: BarcodeGenerateRequest,
    options?: { readonly signal?: AbortSignal },
  ): Promise<BarcodeGenerateResponse>;
  prepareReplaceDocument?(
    reason: "new" | "template" | "draft" | "import" | "route",
    targetDraftId?: string | null,
  ): Promise<boolean>;
}

/**
 * Resolves the concrete `editor_kind` (`"mono" | "color" | "unified"`) for a stored template
 * or draft item. Never returns `"all"`, ensuring delete endpoints always receive the item's own kind.
 */
export function resolveItemEditorKind(
  item: Pick<
    UnifiedTemplateListItem | UnifiedDraftListItem,
    "editor_kind" | "schema_version" | "summary"
  >,
): EditorKind {
  if (
    item.editor_kind === "mono" ||
    item.editor_kind === "color" ||
    item.editor_kind === "unified"
  ) {
    return item.editor_kind;
  }
  const version = item.schema_version ?? item.summary?.schema_version;
  if (version === 1) return "mono";
  if (version === 2) return "color";
  return "unified";
}

export function resolveItemSchemaVersion(
  item: Pick<
    UnifiedTemplateListItem | UnifiedDraftListItem,
    "editor_kind" | "schema_version" | "summary"
  >,
): 1 | 2 | 3 {
  const version = item.schema_version ?? item.summary?.schema_version;
  if (version === 1 || version === 2 || version === 3) return version;
  const kind = resolveItemEditorKind(item);
  if (kind === "mono") return 1;
  if (kind === "color") return 2;
  return 3;
}

export function inferItemColorMode(
  item: Pick<
    UnifiedTemplateListItem | UnifiedDraftListItem,
    "editor_kind" | "schema_version" | "summary"
  >,
): UnifiedColorMode {
  const summaryMode = item.summary?.color_mode;
  if (
    summaryMode === "monochrome" ||
    summaryMode === "bicolor_black_red" ||
    summaryMode === "full_color"
  ) {
    return summaryMode;
  }
  const kind = resolveItemEditorKind(item);
  if (kind === "mono") return "monochrome";
  if (kind === "color") return "full_color";
  return "monochrome";
}

export function formatItemDimensions(
  summary: UnifiedTemplateListItem["summary"] | undefined,
): string | null {
  if (!summary) return null;
  const w = summary.width_mm;
  if (typeof w !== "number" || !Number.isFinite(w) || w <= 0) return null;
  if (
    typeof summary.height_mm === "number" &&
    Number.isFinite(summary.height_mm) &&
    summary.height_mm > 0
  ) {
    return t("uLib.sizeMm", {
      width: Number(w.toFixed(2)),
      height: Number(summary.height_mm.toFixed(2)),
    });
  }
  if (
    typeof summary.length_mm === "number" &&
    Number.isFinite(summary.length_mm) &&
    summary.length_mm > 0
  ) {
    // Legacy v2 color documents store roll width in `width_mm` and feed length in `length_mm`.
    // In horizontal orientation (default), canvas X is `length_mm` and Y is `width_mm`.
    const isVertical = summary.orientation === "vertical" || summary.orientation === "portrait";
    const displayW = isVertical ? w : summary.length_mm;
    const displayH = isVertical ? summary.length_mm : w;
    return t("uLib.sizeMm", {
      width: Number(displayW.toFixed(2)),
      height: Number(displayH.toFixed(2)),
    });
  }
  return t("uLib.tapeMm", { width: Number(w.toFixed(2)) });
}

export function formatShortTimestamp(ts: number): string {
  if (!Number.isFinite(ts) || ts <= 0) return "";
  const ms = ts < 1e12 ? ts * 1000 : ts;
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** Encodes a `File` into raw base64 (without `data:...;base64,` prefix) for `/api/labels/identify`. */
export async function fileToBase64(file: File): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const chunkSize = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, Math.min(bytes.length, i + chunkSize));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

export function resolveSnippetErrorMessage(err: unknown): string {
  if (err instanceof UnifiedSnippetError) {
    const map: Record<UnifiedSnippetError["code"], string> = {
      SNIPPET_SELECTION_EMPTY: "assets.snippet.error.selectionEmpty",
      SNIPPET_TOO_LARGE: "assets.snippet.error.tooLarge",
      SNIPPET_LIMIT_REACHED: "assets.snippet.error.limitReached",
      SNIPPET_STORAGE_FULL: "assets.snippet.error.storageFull",
      SNIPPET_OBJECT_LIMIT_EXCEEDED: "assets.snippet.error.objectLimitExceeded",
      SNIPPET_INVALID: "assets.snippet.error.invalid",
    };
    return t(map[err.code]);
  }
  return err instanceof Error && err.message ? err.message : t("ribbon.actionFailed");
}

export function formatErrorText(err: unknown, fallbackKey: string): string {
  if (err instanceof Error && err.message.trim()) return err.message.trim();
  return t(fallbackKey);
}
