import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  UNIFIED_MAX_OBJECT_COUNT,
  UNIFIED_MAX_TEXT_CONTENT_LENGTH,
  type UnifiedObject,
} from "../../model/index.ts";
import type { UnifiedEditorStoreApi, UnifiedStoreErrorCode } from "../../store/index.ts";
import type { UnifiedUploadedImageAsset } from "./tabs/types.ts";

export const EDITOR_CLIPBOARD_MIME = "application/x-lp-editor-objects";
export const MAX_PASTE_TEXT_CHARS = UNIFIED_MAX_TEXT_CONTENT_LENGTH;

export interface ClipboardItemLike {
  readonly kind?: string;
  readonly type?: string;
  readonly getAsFile?: () => File | null;
  readonly file?: File | null;
}

export interface ClipboardDataLike {
  readonly getData?: (type: string) => string;
  readonly setData?: (type: string, data: string) => void;
  readonly items?: ArrayLike<ClipboardItemLike> | null;
  readonly files?: ArrayLike<File> | null;
}

export type UnifiedPastePayload =
  | { readonly kind: "internal" }
  | { readonly kind: "image"; readonly file: File }
  | { readonly kind: "text"; readonly text: string }
  | { readonly kind: "error"; readonly code: UnifiedStoreErrorCode }
  | { readonly kind: "empty" };

export interface ClassifyPasteOptions {
  readonly hasInternal?: boolean;
  readonly internalToken?: string;
  readonly internalPlainText?: string | null;
  readonly preferInternal?: boolean;
  readonly copiedViaNativeEvent?: boolean;
}

/**
 * Normalizes CRLF/CR line endings to LF; returns empty string when blank,
 * or throws a tagged object when exceeding `MAX_PASTE_TEXT_CHARS`.
 */
export function normalizePastedText(
  raw: string | null | undefined,
):
  | { readonly ok: true; readonly text: string }
  | { readonly ok: false; readonly code: UnifiedStoreErrorCode } {
  const normalized = String(raw ?? "").replace(/\r\n?/g, "\n");
  if (!normalized.trim()) {
    return { ok: true, text: "" };
  }
  if (normalized.length > MAX_PASTE_TEXT_CHARS) {
    return { ok: false, code: "TEXT_CONTENT_TOO_LONG" };
  }
  return { ok: true, text: normalized };
}

export function findClipboardImageFile(
  clipboardData: ClipboardDataLike | null | undefined,
): File | null {
  if (!clipboardData) return null;
  const items = clipboardData.items ? Array.from(clipboardData.items) : [];
  for (const item of items) {
    if (item?.kind === "file" && /^image\//i.test(String(item.type ?? ""))) {
      const file = typeof item.getAsFile === "function" ? item.getAsFile() : (item.file ?? null);
      if (file) return file;
    }
  }
  const files = clipboardData.files ? Array.from(clipboardData.files) : [];
  for (const file of files) {
    if (file && /^image\//i.test(String(file.type ?? ""))) {
      return file;
    }
  }
  return null;
}

/**
 * Classifies a native `paste` event's `clipboardData` into internal canvas paste,
 * external image upload, external plain-text creation, length error, or no-op.
 */
export function classifyUnifiedPastePayload(
  clipboardData: ClipboardDataLike | null | undefined,
  opts: ClassifyPasteOptions = {},
): UnifiedPastePayload {
  const hasInternal = Boolean(opts.hasInternal);
  const internalToken = opts.internalToken ?? "";
  const preferInternal = Boolean(opts.preferInternal);
  const copiedViaNativeEvent = Boolean(opts.copiedViaNativeEvent);

  const customToken =
    typeof clipboardData?.getData === "function"
      ? String(clipboardData.getData(EDITOR_CLIPBOARD_MIME) ?? "")
      : "";
  if (hasInternal && internalToken && customToken === internalToken) {
    return { kind: "internal" };
  }

  const imageFile = findClipboardImageFile(clipboardData);
  const rawText =
    typeof clipboardData?.getData === "function"
      ? String(clipboardData.getData("text/plain") ?? "")
      : "";

  if (preferInternal && hasInternal) {
    if (imageFile) {
      return { kind: "image", file: imageFile };
    }
    if (copiedViaNativeEvent && rawText && rawText !== (opts.internalPlainText ?? "")) {
      const normalized = normalizePastedText(rawText);
      if (!normalized.ok) return { kind: "error", code: normalized.code };
      if (normalized.text) return { kind: "text", text: normalized.text };
    }
    return { kind: "internal" };
  }

  if (imageFile) {
    return { kind: "image", file: imageFile };
  }

  const normalized = normalizePastedText(rawText);
  if (!normalized.ok) {
    return { kind: "error", code: normalized.code };
  }
  if (normalized.text) {
    return { kind: "text", text: normalized.text };
  }

  if (hasInternal) {
    return { kind: "internal" };
  }
  return { kind: "empty" };
}

export interface UnifiedClipboardHandlers {
  readonly onUploadImage?: (file: File) => Promise<UnifiedUploadedImageAsset>;
  readonly isModalOpen?: () => boolean;
  readonly onError?: (message: string) => void;
  readonly onNotify?: (message: string) => void;
}

export interface AttachUnifiedClipboardOptions {
  readonly store: UnifiedEditorStoreApi;
  readonly isEditableTarget: (target: EventTarget | null) => boolean;
  readonly getHandlers?: () => UnifiedClipboardHandlers | undefined;
}

function hasDomTextSelection(): boolean {
  try {
    return Boolean(globalThis.getSelection?.()?.toString?.());
  } catch {
    return false;
  }
}

function isBlockedByModal(isModalOpen?: () => boolean): boolean {
  if (isModalOpen?.()) return true;
  if (typeof document === "undefined") return false;
  return Boolean(document.querySelector('[role="dialog"][aria-modal="true"], dialog[open]'));
}

function isInlineTextEditing(store: UnifiedEditorStoreApi): boolean {
  if (store.getState().editingTextId !== null) return true;
  if (typeof document === "undefined") return false;
  return Boolean(document.querySelector('[data-testid="unified-inline-text-editor"]'));
}

function extractSingleObjectPlainText(objects: readonly UnifiedObject[]): string | null {
  if (objects.length !== 1) return null;
  const first = objects[0];
  if (!first) return null;
  if (first.type === "text" || first.type === "barcode") {
    return String(first.content ?? "");
  }
  return null;
}

/**
 * Attaches native `copy`, `cut`, `paste`, and `blur` listeners on `window` so
 * canvas objects copy/cut/paste cleanly while external text and screenshots paste
 * directly as new text/image objects on the label canvas.
 */
export function attachUnifiedClipboard({
  store,
  isEditableTarget,
  getHandlers,
}: AttachUnifiedClipboardOptions): () => void {
  let internalToken = "";
  let internalPlainText: string | null = null;
  let copiedViaNativeEvent = false;
  let localPriority = false;
  let tokenSeq = 0;
  let lastClipboardRef = store.getState().clipboard;
  let syncingFromNativeEvent = false;
  let disposed = false;

  const currentHandlers = () => getHandlers?.();

  const isTargetEditable = (target: EventTarget | null): boolean => {
    if (isEditableTarget(target)) return true;
    if (
      typeof document !== "undefined" &&
      (target === null ||
        target === window ||
        target === document ||
        target === document.body ||
        target === document.documentElement)
    ) {
      return isEditableTarget(document.activeElement);
    }
    return false;
  };

  // Detect internal copy/cut triggered outside native keyboard events (e.g. Ribbon or context menu).
  const unsubscribeStore = store.subscribe((nextState) => {
    if (nextState.clipboard === lastClipboardRef) return;
    lastClipboardRef = nextState.clipboard;
    if (syncingFromNativeEvent) return;
    if (nextState.clipboard.objects.length > 0) {
      internalToken = "";
      internalPlainText = null;
      copiedViaNativeEvent = false;
      localPriority = true;
    } else {
      localPriority = false;
    }
  });

  const writeInternalClipboardData = (
    clipboardData: ClipboardDataLike | null | undefined,
    copiedObjects: readonly UnifiedObject[],
  ) => {
    tokenSeq += 1;
    const token = `lp-u-${Date.now().toString(36)}-${String(tokenSeq)}`;
    const plainText = extractSingleObjectPlainText(copiedObjects);
    internalToken = token;
    internalPlainText = plainText;
    localPriority = true;
    if (clipboardData && typeof clipboardData.setData === "function") {
      copiedViaNativeEvent = true;
      clipboardData.setData(EDITOR_CLIPBOARD_MIME, token);
      if (plainText !== null) {
        clipboardData.setData("text/plain", plainText);
      }
    } else {
      copiedViaNativeEvent = false;
    }
  };

  const handleCopyOrCut = (event: ClipboardEvent, mode: "copy" | "cut") => {
    if (event.defaultPrevented) return;
    const handlers = currentHandlers();
    if (isBlockedByModal(handlers?.isModalOpen) || isInlineTextEditing(store)) return;
    if (isTargetEditable(event.target) || hasDomTextSelection()) {
      localPriority = false;
      return;
    }

    const state = store.getState();
    const targetIds =
      state.selectedGroupIds.length > 0 ? state.selectedGroupIds : state.selectedIds;
    if (targetIds.length === 0) return;

    event.preventDefault();
    syncingFromNativeEvent = true;
    try {
      const res = mode === "cut" ? state.cutObjects(targetIds) : state.copyObjects(targetIds);
      if (!res.ok) {
        handlers?.onError?.(translateUnifiedStoreError(res.code));
        return;
      }
      const copiedObjects = store.getState().clipboard.objects;
      writeInternalClipboardData(event.clipboardData, copiedObjects);
    } finally {
      syncingFromNativeEvent = false;
      lastClipboardRef = store.getState().clipboard;
    }
  };

  const onCopy = (event: ClipboardEvent) => {
    handleCopyOrCut(event, "copy");
  };

  const onCut = (event: ClipboardEvent) => {
    handleCopyOrCut(event, "cut");
  };

  const pasteExternalImage = async (file: File) => {
    const handlers = currentHandlers();
    if (store.getState().document.objects.length >= UNIFIED_MAX_OBJECT_COUNT) {
      handlers?.onError?.(translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED"));
      return;
    }
    if (!handlers?.onUploadImage) {
      handlers?.onError?.(t("ribbon.uploadFailed"));
      return;
    }
    try {
      const uploaded = await handlers.onUploadImage(file);
      if (disposed) return;
      const res = store.getState().createAndAddObject(
        "image",
        {
          asset_id: uploaded.assetId,
          natural_width: uploaded.naturalWidth,
          natural_height: uploaded.naturalHeight,
        },
        { select: true },
      );
      if (!res.ok) {
        currentHandlers()?.onError?.(translateUnifiedStoreError(res.code));
        return;
      }
      currentHandlers()?.onNotify?.(t("uRibbon.clipboard.imagePasted"));
    } catch (err: unknown) {
      if (disposed) return;
      const msg = err instanceof Error && err.message ? err.message : t("ribbon.uploadFailed");
      currentHandlers()?.onError?.(msg);
    }
  };

  const pasteExternalText = (text: string) => {
    const handlers = currentHandlers();
    const state = store.getState();
    const res = state.createAndAddObject("text", { content: text }, { select: true });
    if (!res.ok) {
      handlers?.onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    handlers?.onNotify?.(t("uRibbon.clipboard.textPasted"));
  };

  const onPaste = (event: ClipboardEvent) => {
    if (event.defaultPrevented) return;
    const handlers = currentHandlers();
    if (isBlockedByModal(handlers?.isModalOpen) || isInlineTextEditing(store)) return;
    if (isTargetEditable(event.target)) return;

    const state = store.getState();
    const payload = classifyUnifiedPastePayload(event.clipboardData, {
      hasInternal: state.clipboard.objects.length > 0,
      internalToken,
      internalPlainText,
      preferInternal: localPriority,
      copiedViaNativeEvent,
    });

    if (payload.kind === "empty") return;

    event.preventDefault();

    if (payload.kind === "error") {
      handlers?.onError?.(translateUnifiedStoreError(payload.code));
      return;
    }
    if (payload.kind === "internal") {
      const res = state.pasteObjects();
      if (!res.ok && res.code !== "CLIPBOARD_EMPTY") {
        handlers?.onError?.(translateUnifiedStoreError(res.code));
      }
      return;
    }
    if (payload.kind === "image") {
      localPriority = false;
      void pasteExternalImage(payload.file);
      return;
    }
    localPriority = false;
    pasteExternalText(payload.text);
  };

  const onWindowBlur = () => {
    localPriority = false;
  };

  window.addEventListener("copy", onCopy);
  window.addEventListener("cut", onCut);
  window.addEventListener("paste", onPaste);
  window.addEventListener("blur", onWindowBlur);

  return () => {
    disposed = true;
    unsubscribeStore();
    window.removeEventListener("copy", onCopy);
    window.removeEventListener("cut", onCut);
    window.removeEventListener("paste", onPaste);
    window.removeEventListener("blur", onWindowBlur);
  };
}
