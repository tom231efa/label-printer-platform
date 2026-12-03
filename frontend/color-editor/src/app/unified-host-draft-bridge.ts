/**
 * Replace-document unsaved work guard and store-to-draft print bridge helpers
 * extracted from `unified-host-controller.ts`.
 */
import { type HostToastOptions, isAuthError, noticeSource } from "../host/bridge.ts";
import type { UnifiedDraftManager } from "../host/unified-draft-manager.ts";
import type {
  UnifiedConfirmOptions,
  UnifiedJobSourceRef,
  UnifiedNativePrintJobRequest,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import type { UnifiedEditorStoreApi } from "../store/index.ts";

export type ReplaceDocumentReason = "new" | "template" | "draft" | "import" | "route";

export class DocumentReplaceCancelledError extends Error {
  readonly code = "REPLACE_CANCELLED";

  constructor() {
    super("REPLACE_CANCELLED");
    this.name = "DocumentReplaceCancelledError";
  }
}

const GUARD_TITLE_KEYS: Readonly<Record<ReplaceDocumentReason, string>> = {
  new: "uFix.guard.newTitle",
  template: "uFix.guard.templateTitle",
  draft: "uFix.guard.draftTitle",
  import: "uFix.guard.importTitle",
  route: "uFix.guard.routeTitle",
};

const DISCARD_AUTH_TTL_MS = 10_000;

export interface ReplaceDocumentGuardDeps {
  readonly hasUnsavedWork: () => boolean;
  readonly getCurrentDraftId: () => string | null;
  readonly getWorkSignature: () => string;
  readonly preserve: () => Promise<void>;
  readonly confirm?: (options: UnifiedConfirmOptions) => Promise<boolean>;
  readonly toast: (
    message: string,
    kind?: "info" | "ok" | "error",
    options?: HostToastOptions,
  ) => void;
  readonly now?: () => number;
}

export interface ReplaceDocumentGuard {
  prepareReplaceDocument(
    reason: ReplaceDocumentReason,
    targetDraftId?: string | null,
  ): Promise<boolean>;
  clearAuthorization(): void;
}

/**
 * Protects unsaved work before replacing the canvas:
 * - Auto-saves to a draft silently when possible (toast `"原内容已存为草稿"`, no confirm popup).
 * - Prompts a short confirm dialog ONLY when saving fails or when restoring the same dirty draft ID
 *   (to avoid overwriting the draft being restored).
 * - Uses a one-shot discard authorization token so modal-level + controller-level guards never prompt twice.
 */
export function createReplaceDocumentGuard(deps: ReplaceDocumentGuardDeps): ReplaceDocumentGuard {
  const now = deps.now ?? (() => Date.now());
  let authorizedDiscard: { readonly signature: string; readonly expiresAt: number } | null = null;

  const consumeAuthorization = (signature: string): boolean => {
    if (!authorizedDiscard) return false;
    const valid = authorizedDiscard.signature === signature && authorizedDiscard.expiresAt >= now();
    authorizedDiscard = null;
    return valid;
  };

  const askConfirm = async (options: UnifiedConfirmOptions): Promise<boolean> => {
    if (typeof deps.confirm !== "function") return false;
    try {
      return Boolean(await deps.confirm(options));
    } catch {
      return false;
    }
  };

  return {
    async prepareReplaceDocument(reason, targetDraftId = null) {
      if (!deps.hasUnsavedWork()) {
        authorizedDiscard = null;
        return true;
      }

      const workSig = deps.getWorkSignature();
      if (consumeAuthorization(workSig)) {
        return true;
      }

      const currentDraftId = deps.getCurrentDraftId();
      if (
        reason === "draft" &&
        targetDraftId &&
        currentDraftId &&
        targetDraftId === currentDraftId
      ) {
        const confirmed = await askConfirm({
          title: t("uFix.guard.draftTitle"),
          message: t("uFix.guard.overwriteDraftMsg"),
          confirm: t("uFix.guard.restore"),
          danger: true,
        });
        if (confirmed) {
          authorizedDiscard = { signature: workSig, expiresAt: now() + DISCARD_AUTH_TTL_MS };
        }
        return confirmed;
      }

      try {
        await deps.preserve();
        deps.toast(t("uFix.toast.preservedToDraft"), "ok", {
          source: noticeSource("draft-save", currentDraftId ?? "current"),
        });
        return true;
      } catch {
        const confirmed = await askConfirm({
          title: t(GUARD_TITLE_KEYS[reason]),
          message: t("uFix.guard.saveFailedMsg"),
          confirm: reason === "draft" ? t("uFix.guard.restore") : t("uFix.guard.continue"),
          danger: true,
        });
        if (confirmed) {
          authorizedDiscard = { signature: workSig, expiresAt: now() + DISCARD_AUTH_TTL_MS };
        }
        return confirmed;
      }
    },
    clearAuthorization() {
      authorizedDiscard = null;
    },
  };
}

export type EnsureDraftForPrintFn = (existingDraftId?: string | null) => Promise<string | null>;

/**
 * Guarantees a persisted draft ID before submitting a native print job whenever the document
 * has unsaved edits or has no saved template yet, so `#jobs` always offers `编辑` and `在编辑页续打`.
 */
export function createEnsureDraftForPrint(deps: {
  readonly draftManager: UnifiedDraftManager;
  readonly hasActiveTemplate: () => boolean;
}): EnsureDraftForPrintFn {
  return async (existingDraftId = null) => {
    const state = deps.draftManager.getState();
    const needsSave =
      deps.draftManager.hasUnsavedWork() || (!deps.hasActiveTemplate() && state.draftId === null);
    if (!needsSave) {
      return state.draftId ?? existingDraftId?.trim() ?? null;
    }
    try {
      const saved = await deps.draftManager.saveNow({ manual: true, force: true });
      if ("id" in saved && typeof saved.id === "string" && saved.id) {
        return saved.id;
      }
      return deps.draftManager.getState().draftId ?? existingDraftId?.trim() ?? null;
    } catch (error) {
      if (isAuthError(error)) throw error;
      return deps.draftManager.getState().draftId ?? existingDraftId?.trim() ?? null;
    }
  };
}

const storeDraftHooks = new WeakMap<UnifiedEditorStoreApi, EnsureDraftForPrintFn>();

export function registerStoreDraftHook(
  store: UnifiedEditorStoreApi,
  hook: EnsureDraftForPrintFn,
): () => void {
  storeDraftHooks.set(store, hook);
  return () => {
    if (storeDraftHooks.get(store) === hook) {
      storeDraftHooks.delete(store);
    }
  };
}

export async function ensureDraftForPrintForStore(
  store: UnifiedEditorStoreApi,
  existingDraftId?: string | null,
): Promise<string | null> {
  const hook = storeDraftHooks.get(store);
  if (!hook) return existingDraftId?.trim() || null;
  return hook(existingDraftId);
}

/**
 * Attaches the guaranteed `draft_id` and `editor_kind: "unified"` to a native print request's
 * `source_ref` while preserving existing `template_id` / `source_kind` fields.
 */
export function attachUnifiedDraftToNativeJobRequest(
  input: UnifiedNativePrintJobRequest,
  draftId: string | null,
): UnifiedNativePrintJobRequest {
  const cleanDraftId = draftId?.trim() || input.source_ref?.draft_id?.trim() || undefined;
  const baseRef = input.source_ref;
  const sourceRef: UnifiedJobSourceRef = {
    ...(baseRef ?? {}),
    source_kind: baseRef?.source_kind || "editor",
    editor_kind: "unified",
    ...(cleanDraftId ? { draft_id: cleanDraftId } : {}),
  };
  return {
    ...input,
    source_ref: sourceRef,
  };
}
