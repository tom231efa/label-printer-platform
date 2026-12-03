import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createUnifiedHostEventBus,
  type PrinterSummary,
  type StorageLike,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import { createUnifiedHostController } from "./unified-host-controller.ts";

function createMemoryStorage(): StorageLike {
  const map = new Map<string, string>();
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
    removeItem: (key) => {
      map.delete(key);
    },
  };
}

const TEST_PRINTERS: readonly PrinterSummary[] = [
  {
    id: "p-mono",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
  },
  {
    id: "p-color",
    name: "VC-500W",
    adapter: "brother_vc500w",
    enabled: true,
    status: "ready",
    color_capability: "full_color_rgb24",
    media_width_mm: 50,
  },
];

interface DraftPutRecord {
  readonly id: string;
  readonly path: string;
  readonly body: Record<string, unknown>;
}

function createAutosaveHarness(opts?: {
  readonly failDraftPut?: boolean;
  readonly confirmResult?: boolean;
  readonly templates?: Readonly<Record<string, Record<string, unknown>>>;
  readonly initialDrafts?: Readonly<Record<string, Record<string, unknown>>>;
}) {
  let failDraftPut = opts?.failDraftPut ?? false;
  let confirmResult = opts?.confirmResult ?? false;
  const draftPuts: DraftPutRecord[] = [];
  const drafts = new Map<string, Record<string, unknown>>(
    Object.entries(opts?.initialDrafts ?? {}),
  );
  const templates = new Map<string, Record<string, unknown>>(Object.entries(opts?.templates ?? {}));
  const toasts: { message: string; kind?: string }[] = [];
  const confirmCalls: Array<{
    title: string;
    message?: string;
    confirm?: string;
    cancel?: string;
    danger?: boolean;
  }> = [];
  const eventBus = createUnifiedHostEventBus();

  const bridge: UnifiedEditorHostBridge & {
    confirm?: (options: {
      readonly title: string;
      readonly message?: string;
      readonly confirm?: string;
      readonly cancel?: string;
      readonly danger?: boolean;
    }) => Promise<boolean>;
  } = {
    api: async <T = unknown>(path: string, init?: RequestInit): Promise<T> => {
      const method = String(init?.method ?? "GET").toUpperCase();
      const body =
        typeof init?.body === "string"
          ? (JSON.parse(init.body) as Record<string, unknown>)
          : ((init?.body ?? {}) as Record<string, unknown>);

      if (path.startsWith("/api/barcodes")) {
        return { items: [], unsupported_official: [] } as T;
      }
      if (path.startsWith("/api/label-types")) {
        return { items: [] } as T;
      }
      if (path.includes("/print-capabilities")) {
        const isColor = path.includes("p-color");
        return {
          adapter: isColor ? "brother_vc500w" : "brother_raster",
          model: isColor ? "VC-500W" : "PT-P950NW",
          native: true,
          color_capability: isColor ? "full_color_rgb24" : "monochrome_1bit",
          default_settings: { mode: isColor ? "vivid" : "standard" },
          modes: [],
          fields: {},
        } as T;
      }
      if (path.includes("/media")) {
        const isColor = path.includes("p-color");
        return { source: "probe", recognized: true, width_mm: isColor ? 50 : 24 } as T;
      }
      if (path.startsWith("/api/drafts") && method === "GET") {
        const match = /^\/api\/drafts\/([^?]+)/.exec(path);
        if (match) {
          const id = decodeURIComponent(match[1] ?? "");
          const existing = drafts.get(id);
          if (!existing) {
            const err = new Error("草稿不存在") as Error & { http: number };
            err.http = 404;
            throw err;
          }
          return existing as T;
        }
        return [...drafts.values()] as T;
      }
      if (path.startsWith("/api/drafts/") && method === "DELETE") {
        const id = decodeURIComponent(path.replace("/api/drafts/", "").split("?")[0] ?? "");
        drafts.delete(id);
        return null as T;
      }
      if (path.startsWith("/api/drafts/") && method === "PUT") {
        if (failDraftPut) {
          const err = new Error("保存草稿失败") as Error & { http: number };
          err.http = 500;
          throw err;
        }
        const id = decodeURIComponent(path.replace("/api/drafts/", "").split("?")[0] ?? "");
        const prevRev = typeof body.revision === "number" ? body.revision : 0;
        const record: Record<string, unknown> = {
          id,
          name: typeof body.name === "string" ? body.name : "未命名标签",
          snapshot: body.snapshot,
          editor_kind: "unified",
          schema_version: 3,
          revision: prevRev + 1,
          updated_at: 1_760_000_000,
        };
        drafts.set(id, record);
        draftPuts.push({ id, path, body });
        return record as T;
      }
      if (path.startsWith("/api/templates") && method === "GET") {
        const match = /^\/api\/templates\/([^?]+)/.exec(path);
        if (match) {
          const id = decodeURIComponent(match[1] ?? "");
          const existing = templates.get(id);
          if (!existing) {
            const err = new Error("模板不存在") as Error & { http: number };
            err.http = 404;
            throw err;
          }
          return existing as T;
        }
        return { items: [...templates.values()] } as T;
      }
      if (path.startsWith("/api/templates") && method === "POST") {
        const record: Record<string, unknown> = {
          id: "tpl-saved-1",
          name: typeof body.name === "string" ? body.name : "已存模板",
          document: body.document,
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1_760_000_100,
        };
        templates.set("tpl-saved-1", record);
        return record as T;
      }
      return {} as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => [...TEST_PRINTERS],
    getDefaultStrategy: () => "model_and_media",
    toast: (message, kind) => {
      toasts.push({ message, kind });
    },
    onSubmitted: vi.fn(),
    syncPrinters: async () => {},
    navigateTo: vi.fn(),
    confirm: async (confirmOpts) => {
      confirmCalls.push({ ...confirmOpts });
      return confirmResult;
    },
    eventBus,
    staticAssetBasePath: "",
    fetchStaticText: async () => JSON.stringify({ items: [] }),
  };

  const store = createUnifiedEditorStore();
  const controller = createUnifiedHostController(bridge, store, {
    storage: createMemoryStorage(),
  });

  return {
    store,
    controller,
    bridge,
    eventBus,
    draftPuts,
    drafts,
    toasts,
    confirmCalls,
    setFailDraftPut(v: boolean) {
      failDraftPut = v;
    },
    setConfirmResult(v: boolean) {
      confirmResult = v;
    },
  };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("UF-01: unified editor autosave, replace guard, and print draft binding", () => {
  it("keeps blank untouched canvas at 0 draft writes and auto-saves after 1500ms debounce on real edits", async () => {
    vi.useFakeTimers();
    const h = createAutosaveHarness();

    await h.controller.activate({ printerId: "p-mono" });
    await vi.advanceTimersByTimeAsync(4000);
    expect(h.draftPuts).toHaveLength(0);

    // Pristine printer switch must not write a draft
    await h.controller.selectPrinter("p-color");
    await vi.advanceTimersByTimeAsync(4000);
    expect(h.draftPuts).toHaveLength(0);
    expect(h.store.getState().document.color_mode).toBe("full_color");

    // Adding an object schedules debounced autosave (1500ms)
    h.store.getState().createAndAddObject("text", { content: "自动保存测试" });
    await vi.advanceTimersByTimeAsync(1000);
    expect(h.draftPuts).toHaveLength(0);

    // Rapid second edit resets the 1500ms timer
    h.store.getState().updateCanvas({ width_mm: 72 });
    await vi.advanceTimersByTimeAsync(1000);
    expect(h.draftPuts).toHaveLength(0);

    await vi.advanceTimersByTimeAsync(600);
    expect(h.draftPuts).toHaveLength(1);
    expect(h.controller.getState().draft.status).toBe("saved");
    expect(h.controller.hasUnsaved()).toBe(false);

    // Color mode change (full_color -> monochrome on plain black text, or -> bicolor_black_red) triggers autosave
    const cmRes = h.store
      .getState()
      .requestColorModeChange("bicolor_black_red", { trigger: "manual" });
    expect(cmRes.ok && cmRes.value.status === "applied").toBe(true);
    await vi.advanceTimersByTimeAsync(1600);
    expect(h.draftPuts).toHaveLength(2);

    // Dataset change on non-blank document triggers autosave
    h.eventBus.setActiveDataset(
      {
        id: "ds-1",
        revision: 1,
        name: "清单",
        data: { columns: ["名称"], rows: [["A1"]] },
      },
      { source: "editor" },
    );
    await vi.advanceTimersByTimeAsync(1600);
    expect(h.draftPuts).toHaveLength(3);

    h.controller.dispose();
  });

  it("writes 0 drafts when undoing back to blank before debounce, on template open, or when #data loads on blank canvas", async () => {
    vi.useFakeTimers();
    const tplDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const h = createAutosaveHarness({
      templates: {
        "tpl-1": {
          id: "tpl-1",
          name: "已有模板",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          document: tplDoc,
        },
      },
    });

    await h.controller.activate({ printerId: "p-mono" });

    // Dataset imported on #data while canvas is blank must not produce a draft
    h.eventBus.setActiveDataset(
      {
        id: "ds-blank",
        revision: 1,
        name: "空画布数据",
        data: { columns: ["编号"], rows: [["001"]] },
      },
      { source: "data-view" },
    );
    await vi.advanceTimersByTimeAsync(3000);
    expect(h.draftPuts).toHaveLength(0);

    // Add then undo back to pristine blank before 1500ms -> 0 writes
    h.store.getState().createAndAddObject("text", { content: "临时" });
    h.store.getState().undo();
    await vi.advanceTimersByTimeAsync(3000);
    expect(h.draftPuts).toHaveLength(0);

    // Opening a template produces 0 draft writes
    await h.controller.openTemplate("tpl-1");
    await vi.advanceTimersByTimeAsync(3000);
    expect(h.draftPuts).toHaveLength(0);

    // Renaming the opened template title DOES trigger autosave
    h.controller.setDocumentName("已重命名模板");
    await vi.advanceTimersByTimeAsync(1600);
    expect(h.draftPuts).toHaveLength(1);

    h.controller.dispose();
  });

  it("flushes unsaved edits in background when leaving editor via deactivate()", async () => {
    vi.useFakeTimers();
    const h = createAutosaveHarness();
    await h.controller.activate({ printerId: "p-mono" });

    h.store.getState().createAndAddObject("text", { content: "切页前编辑" });
    expect(h.draftPuts).toHaveLength(0);

    h.controller.deactivate();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.draftPuts).toHaveLength(1);
    expect(h.controller.hasUnsaved()).toBe(false);

    h.controller.dispose();
  });

  it("preserves dirty work to draft silently before newDocument/openTemplate/route replacement, and prompts confirm only on save failure", async () => {
    const tplDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const h = createAutosaveHarness({
      templates: {
        "tpl-open": {
          id: "tpl-open",
          name: "目标模板",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          document: tplDoc,
        },
      },
    });

    await h.controller.activate({ printerId: "p-mono" });
    h.store.getState().createAndAddObject("text", { content: "即将新建前的编辑" });

    // Save succeeds -> auto-preserved as draft without confirm dialog, toast shown, canvas reset
    await h.controller.newDocument();
    expect(h.draftPuts).toHaveLength(1);
    expect(h.confirmCalls).toHaveLength(0);
    expect(h.toasts.some((item) => item.message === "原内容已存为草稿")).toBe(true);
    expect(h.store.getState().document.objects).toHaveLength(0);

    // Save fails + user cancels confirm -> canvas preserved
    h.setFailDraftPut(true);
    h.setConfirmResult(false);
    h.store.getState().createAndAddObject("text", { content: "不可丢弃内容" });
    await h.controller.newDocument();
    expect(h.confirmCalls).toHaveLength(1);
    expect(h.store.getState().document.objects).toHaveLength(1);

    // Route replacement when save fails + user cancels -> stays on current dirty doc
    await h.controller.activate({ templateId: "tpl-open" });
    expect(h.confirmCalls).toHaveLength(2);
    expect(h.store.getState().document.objects).toHaveLength(1);
    expect(h.store.getState().documentName).not.toBe("目标模板");

    // Save fails + user confirms -> proceeds to reset
    h.setConfirmResult(true);
    await h.controller.newDocument();
    expect(h.confirmCalls).toHaveLength(3);
    expect(h.store.getState().document.objects).toHaveLength(0);

    h.controller.dispose();
  });

  it("prompts confirm instead of overwriting when restoring the same dirty draft ID", async () => {
    const draftId = "11111111-1111-4111-8111-111111111199";
    const baseStore = createUnifiedEditorStore();
    baseStore.getState().createAndAddObject("text", { content: "草稿原版" });
    const h = createAutosaveHarness({
      initialDrafts: {
        [draftId]: {
          id: draftId,
          name: "原草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: {
            name: "原草稿",
            document: baseStore.getState().document,
          },
        },
      },
    });

    await h.controller.activate({ draftId });
    expect(h.controller.getState().draft.draftId).toBe(draftId);

    // Edit the restored draft locally
    h.store.getState().createAndAddObject("text", { content: "本地未保存修改" });
    expect(h.store.getState().document.objects).toHaveLength(2);

    // Restoring the SAME draft while dirty must NOT overwrite draftId via PUT, and must confirm
    h.setConfirmResult(false);
    const guardClient = h.controller.apiClient as unknown as {
      prepareReplaceDocument?: (reason: string, targetDraftId?: string | null) => Promise<boolean>;
    };
    expect(typeof guardClient.prepareReplaceDocument).toBe("function");
    const allowedCancel = await guardClient.prepareReplaceDocument?.("draft", draftId);
    expect(allowedCancel).toBe(false);
    expect(h.draftPuts).toHaveLength(0);
    expect(h.confirmCalls).toHaveLength(1);
    expect(h.store.getState().document.objects).toHaveLength(2);

    // Confirming restores the original 1-object draft without prompting a second time
    h.setConfirmResult(true);
    const allowedProceed = await guardClient.prepareReplaceDocument?.("draft", draftId);
    expect(allowedProceed).toBe(true);
    await h.controller.restoreDraft(draftId);
    expect(h.draftPuts).toHaveLength(0);
    expect(h.confirmCalls).toHaveLength(2);
    expect(h.store.getState().document.objects).toHaveLength(1);

    h.controller.dispose();
  });

  it("detaches stale draft slot on saveTemplate so subsequent template prints do not reference stale drafts", async () => {
    vi.useFakeTimers();
    const h = createAutosaveHarness();
    await h.controller.activate({ printerId: "p-mono" });

    h.store.getState().createAndAddObject("text", { content: "版本 1" });
    await vi.advanceTimersByTimeAsync(1600);
    expect(h.controller.getState().draft.draftId).toBeTruthy();

    // Edit again and save as template before next autosave
    h.store.getState().createAndAddObject("text", { content: "版本 2" });
    await h.controller.saveTemplate({ name: "正式模板" });
    expect(h.controller.getState().activeTemplate?.id).toBe("tpl-saved-1");
    expect(h.controller.getState().draft.draftId).toBeNull();
    expect(h.controller.hasUnsaved()).toBe(false);

    // Printing the cleanly saved template returns null draftId (uses template_id without stale draft_id)
    const cleanPrintDraftId = await h.controller.ensureDraftForPrint();
    expect(cleanPrintDraftId).toBeNull();

    h.controller.dispose();
  });

  it("ensures a persisted draft_id + editor_kind='unified' before printing unsaved or edited docs", async () => {
    const { attachUnifiedDraftToNativeJobRequest, ensureDraftForPrintForStore } = await import(
      "./unified-host-draft-bridge.ts"
    );
    const h = createAutosaveHarness();
    await h.controller.activate({ printerId: "p-mono" });

    // Edit and print immediately (without waiting 1500ms for autosave)
    h.store.getState().createAndAddObject("text", { content: "即打未存草稿" });
    expect(h.draftPuts).toHaveLength(0);

    const resolvedDraftId = await ensureDraftForPrintForStore(h.store);
    expect(resolvedDraftId).toBeTruthy();
    expect(h.draftPuts).toHaveLength(1);
    expect(h.controller.getState().draft.draftId).toBe(resolvedDraftId);

    const enriched = attachUnifiedDraftToNativeJobRequest(
      {
        printer_id: "p-mono",
        name: "即打未存草稿",
        pages_base64: ["AA=="],
        copies: 1,
        settings: { mode: "standard" },
        media_signature: null,
        target_fingerprint: null,
        idempotency_key: "idem-1",
        dispatch_mode: "fixed",
        candidate_targets: [],
        priority: 50,
        source_ref: { source_kind: "editor", editor_kind: "unified" },
      },
      resolvedDraftId,
    );
    expect(enriched.source_ref).toEqual({
      source_kind: "editor",
      editor_kind: "unified",
      draft_id: resolvedDraftId,
    });

    // Retry while document unchanged returns the exact same draft_id with 0 extra PUTs
    const retryDraftId = await ensureDraftForPrintForStore(h.store, resolvedDraftId);
    expect(retryDraftId).toBe(resolvedDraftId);
    expect(h.draftPuts).toHaveLength(1);

    // Also works for an unedited imported/built-in doc (no activeTemplate, storeDirty=false)
    h.store.getState().loadDocument(h.store.getState().document);
    h.controller.onExternalDocumentLoaded({ name: "导入标签", keepTemplate: false });
    expect(h.controller.getState().draft.draftId).toBeNull();
    const importedPrintDraftId = await ensureDraftForPrintForStore(h.store);
    expect(importedPrintDraftId).toBeTruthy();
    expect(h.draftPuts).toHaveLength(2);

    h.controller.dispose();
  });

  it("UF-03: projects available draftCount, isBlank, hasUnsaved, and hasSavedTemplate onto hostState.draft", async () => {
    vi.useFakeTimers();
    const existingId = "11111111-1111-4111-8111-111111111155";
    const h = createAutosaveHarness({
      initialDrafts: {
        [existingId]: {
          id: existingId,
          name: "旧草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1_760_000_000,
          snapshot: { name: "旧草稿", document: createDefaultUnifiedDocument() },
        },
      },
    });

    await h.controller.activate({ printerId: "p-mono" });
    await vi.advanceTimersByTimeAsync(0);
    const blankDraft = h.controller.getState().draft as unknown as {
      status: string;
      hasUnsaved?: boolean;
      hasSavedTemplate?: boolean;
      isBlank?: boolean;
      draftCount?: number;
    };
    expect(blankDraft.status).toBe("idle");
    expect(blankDraft.isBlank).toBe(true);
    expect(blankDraft.hasUnsaved).toBe(false);
    expect(blankDraft.hasSavedTemplate).toBe(false);
    expect(blankDraft.draftCount).toBe(1);

    // Edit -> hasUnsaved=true, isBlank=false
    h.store.getState().createAndAddObject("text", { content: "状态同步" });
    const editingDraft = h.controller.getState().draft as unknown as {
      hasUnsaved?: boolean;
      isBlank?: boolean;
    };
    expect(editingDraft.hasUnsaved).toBe(true);
    expect(editingDraft.isBlank).toBe(false);

    // Autosave -> status=saved, hasUnsaved=false, draftCount incremented to 2
    await vi.advanceTimersByTimeAsync(1600);
    const savedDraft = h.controller.getState().draft as unknown as {
      status: string;
      hasUnsaved?: boolean;
      draftCount?: number;
    };
    expect(savedDraft.status).toBe("saved");
    expect(savedDraft.hasUnsaved).toBe(false);
    expect(savedDraft.draftCount).toBe(2);

    // Save template -> hasSavedTemplate=true, hasUnsaved=false, status=idle
    await h.controller.saveTemplate({ name: "新模板" });
    const tplDraft = h.controller.getState().draft as unknown as {
      status: string;
      hasUnsaved?: boolean;
      hasSavedTemplate?: boolean;
      isBlank?: boolean;
    };
    expect(tplDraft.status).toBe("idle");
    expect(tplDraft.hasSavedTemplate).toBe(true);
    expect(tplDraft.hasUnsaved).toBe(false);
    expect(tplDraft.isBlank).toBe(false);

    // Deleting a draft via draftManager refreshes draftCount down to 1
    await h.controller.draftManager.deleteDraft(existingId, 1, "unified");
    await vi.advanceTimersByTimeAsync(0);
    expect(h.controller.getState().draft.draftCount).toBe(1);

    h.controller.dispose();
  });
});
