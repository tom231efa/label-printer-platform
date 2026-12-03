import { describe, expect, it, vi } from "vitest";
import {
  createUnifiedHostEventBus,
  type JobRecoveryOptionsResponse,
  type PrinterSummary,
  type StorageLike,
  type UnifiedEditorHostBridge,
  type UnifiedJobRecord,
} from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument, type UnifiedDocument } from "../model/index.ts";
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

function makeHttpError(status: number, message: string): Error & { http: number } {
  const err = new Error(message) as Error & { http: number };
  err.http = status;
  return err;
}

const SAMPLE_PRINTERS: readonly PrinterSummary[] = [
  {
    id: "p-color",
    name: "VC-500W",
    adapter: "brother_vc500w",
    enabled: true,
    status: "ready",
    color_capability: "full_color_rgb24",
    media_width_mm: 50,
  },
  {
    id: "p-bicolor",
    name: "QL-820NWB",
    adapter: "brother_ql",
    enabled: true,
    status: "ready",
    color_capability: "bicolor_black_red",
    roll_media_kind: "dk_2251_bicolor",
    roll_media_confirmable: true,
    media_width_mm: 62,
  },
  {
    id: "p-mono",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
  },
];

function makeDocWithText(colorMode: UnifiedDocument["color_mode"], text: string): UnifiedDocument {
  const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode }));
  store.getState().createAndAddObject("text", {
    content: text,
    color: colorMode === "full_color" ? "#1E88E5" : "#000000",
  });
  return store.getState().document;
}

function makeJob(overrides: Partial<UnifiedJobRecord> = {}): UnifiedJobRecord {
  return {
    id: "j-1",
    name: "批量标签",
    status: "failed",
    printer_id: "p-color",
    document_format: "image/png",
    copies: 1,
    created_at: 1000,
    updated_at: 1000,
    payload_sha256: "abc",
    payload_bytes: 128,
    native: {
      source_pages: 5,
      output_pages: 5,
      settings: {},
      codec_version: 1,
      media_signature: null,
    },
    ...overrides,
  };
}

function makeRecoveryOptions(
  overrides: Partial<JobRecoveryOptionsResponse> = {},
): JobRecoveryOptionsResponse {
  return {
    job: makeJob(),
    can_recover: true,
    already_handled: false,
    is_native: true,
    total_pages: 5,
    confirmed_pages: 1,
    confirmed_known: true,
    default_resume_page: 2,
    page_start_global: 1,
    page_end_global: 5,
    strategy: "model_and_media",
    batch: null,
    source_ref: {
      source_kind: "unified_editor",
      editor_kind: "unified",
      draft_id: "d-job",
      template_id: "t-job",
    },
    original_printer: {
      printer_id: "p-color",
      name: "VC-500W",
      status: "ready",
      can_retry: true,
      reasons: [],
      target_fingerprint: "fp-1",
      media_signature: null,
    },
    candidates: [],
    ...overrides,
  };
}

function setupController(apiImpl: (path: string, init?: RequestInit) => Promise<unknown>) {
  const toasts: { message: string; kind?: string }[] = [];
  const eventBus = createUnifiedHostEventBus();
  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>(path: string, init?: RequestInit): Promise<T> => {
      if (path.startsWith("/api/barcodes")) {
        return { items: [], unsupported_official: [] } as T;
      }
      if (path.startsWith("/api/label-types")) {
        return { items: [] } as T;
      }
      if (path.includes("/print-capabilities")) {
        return {
          adapter: "brother_raster",
          model: "PT-P950NW",
          native: true,
          color_capability: "monochrome_1bit",
          default_settings: { mode: "standard" },
          modes: [],
          fields: {},
        } as T;
      }
      if (path.includes("/media")) {
        return { source: "probe", recognized: true, width_mm: 24 } as T;
      }
      if (
        path.startsWith("/api/drafts/") &&
        String(init?.method ?? "GET").toUpperCase() === "PUT"
      ) {
        const body =
          typeof init?.body === "string" ? (JSON.parse(init.body) as Record<string, unknown>) : {};
        const id = decodeURIComponent(path.replace("/api/drafts/", "").split("?")[0] ?? "");
        return {
          id,
          name: typeof body.name === "string" ? body.name : "未命名标签",
          snapshot: body.snapshot,
          editor_kind: "unified",
          schema_version: 3,
          revision: (typeof body.revision === "number" ? body.revision : 0) + 1,
          updated_at: 1000,
        } as T;
      }
      return (await apiImpl(path, init)) as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => [...SAMPLE_PRINTERS],
    getDefaultStrategy: () => "model_and_media",
    toast: (message, kind) => {
      toasts.push({ message, kind });
    },
    onSubmitted: vi.fn(),
    syncPrinters: async () => {},
    navigateTo: vi.fn(),
    eventBus,
    staticAssetBasePath: "",
    fetchStaticText: async () => JSON.stringify({ items: [] }),
  };

  const store = createUnifiedEditorStore();
  const controller = createUnifiedHostController(bridge, store, {
    storage: createMemoryStorage(),
  });
  return { store, controller, toasts, eventBus };
}

const DRAFT_JOB = "11111111-1111-4111-8111-111111111101";
const DRAFT_URL = "11111111-1111-4111-8111-111111111102";
const DRAFT_DONE = "11111111-1111-4111-8111-111111111103";
const DRAFT_COLOR = "11111111-1111-4111-8111-111111111104";
const DRAFT_DELETED = "11111111-1111-4111-8111-111111111105";
const DRAFT_ON_VC = "11111111-1111-4111-8111-111111111106";

describe("unified host entry parameters (Defects 1-5)", () => {
  it("Defect 1: prioritizes recovery= over draft=/template=, falling back to URL source only when source_ref lacks one", async () => {
    const jobDoc = makeDocWithText("monochrome", "From Job Source");
    const urlDoc = makeDocWithText("monochrome", "From URL Fallback");

    const { store, controller } = setupController(async (path) => {
      if (path === "/api/jobs/j-with-source/recovery") {
        return makeRecoveryOptions({
          job: makeJob({ id: "j-with-source", name: "任务A", printer_id: "p-mono" }),
          source_ref: { draft_id: DRAFT_JOB, editor_kind: "unified" },
        });
      }
      if (path === "/api/jobs/j-no-source/recovery") {
        return makeRecoveryOptions({
          job: makeJob({ id: "j-no-source", name: "任务B", printer_id: "p-mono" }),
          source_ref: null,
        });
      }
      if (path === `/api/drafts/${DRAFT_JOB}?editor_kind=all`) {
        return {
          id: DRAFT_JOB,
          name: "任务草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: { name: "任务草稿", document: jobDoc, printer_id: "p-mono" },
        };
      }
      if (path === `/api/drafts/${DRAFT_URL}?editor_kind=all`) {
        return {
          id: DRAFT_URL,
          name: "链接草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: { name: "链接草稿", document: urlDoc, printer_id: "p-mono" },
        };
      }
      throw makeHttpError(404, "not found");
    });

    // When recovery= coexists with draft=/template=, recovery wins and uses job's source_ref.
    await controller.activate({
      recoveryJobId: "j-with-source",
      draftId: DRAFT_URL,
      templateId: "t-url",
    });
    expect(controller.getState().pendingRecovery?.jobId).toBe("j-with-source");
    expect(store.getState().documentName).toBe("任务草稿");
    expect(store.getState().document.objects[0]).toMatchObject({ content: "From Job Source" });

    // When job record has no source_ref, URL draft= serves as fallback while recovery still opens.
    await controller.activate({
      recoveryJobId: "j-no-source",
      draftId: DRAFT_URL,
    });
    expect(controller.getState().pendingRecovery?.jobId).toBe("j-no-source");
    expect(store.getState().documentName).toBe("链接草稿");
    expect(store.getState().document.objects[0]).toMatchObject({ content: "From URL Fallback" });

    controller.dispose();
  });

  it("Defect 2: does not open recovery modal when job is not recoverable, opens source doc with concise <=15-char toast", async () => {
    const jobDoc = makeDocWithText("monochrome", "Already Completed");
    const { store, controller, toasts } = setupController(async (path) => {
      if (path === "/api/jobs/j-done/recovery") {
        return makeRecoveryOptions({
          job: makeJob({
            id: "j-done",
            name: "已完成任务",
            status: "completed",
            printer_id: "p-mono",
          }),
          can_recover: false,
          already_handled: false,
          source_ref: { draft_id: DRAFT_DONE, editor_kind: "unified" },
        });
      }
      if (path === `/api/drafts/${DRAFT_DONE}?editor_kind=all`) {
        return {
          id: DRAFT_DONE,
          name: "完成草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: { name: "完成草稿", document: jobDoc, printer_id: "p-mono" },
        };
      }
      throw makeHttpError(404, "not found");
    });

    await controller.activate({ recoveryJobId: "j-done" });
    expect(controller.getState().pendingRecovery).toBeNull();
    expect(store.getState().documentName).toBe("完成草稿");
    expect(store.getState().document.objects[0]).toMatchObject({ content: "Already Completed" });
    const lastToast = toasts.at(-1)?.message ?? "";
    expect(lastToast.length).toBeGreaterThan(0);
    expect(lastToast.length).toBeLessThanOrEqual(15);

    controller.dispose();
  });

  it("Defect 3: prompts color downgrade confirmation via route mode= on colored doc, applies directly on blank doc", async () => {
    const colorDoc = makeDocWithText("full_color", "Colorful Label");
    const { store, controller } = setupController(async (path) => {
      if (path === `/api/drafts/${DRAFT_COLOR}?editor_kind=all`) {
        return {
          id: DRAFT_COLOR,
          name: "彩色草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: { name: "彩色草稿", document: colorDoc, printer_id: "p-color" },
        };
      }
      throw makeHttpError(404, "not found");
    });

    // Blank full_color doc -> route mode=monochrome applies directly with no pending confirmation
    await controller.activate({ printerId: "p-color", colorMode: "full_color", startNew: true });
    expect(store.getState().document.color_mode).toBe("full_color");
    await controller.activate({ colorMode: "monochrome" });
    expect(store.getState().document.color_mode).toBe("monochrome");
    expect(store.getState().pendingColorDowngrade).toBeNull();

    // Non-blank full_color doc in editor -> route mode=monochrome sets pendingColorDowngrade without silent convert
    await controller.activate({ printerId: "p-color", colorMode: "full_color", startNew: true });
    store.getState().createAndAddObject("sticker", undefined);
    await controller.activate({ printerId: "p-mono", colorMode: "monochrome" });
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().pendingColorDowngrade?.targetMode).toBe("monochrome");

    // Cancel keeps document & color_mode untouched
    store.getState().cancelColorModeDowngrade();
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().document.objects).toHaveLength(1);

    // Loading a colored draft with lower route mode= also asks confirmation instead of silent convert
    await controller.activate({ draftId: DRAFT_COLOR, colorMode: "monochrome" });
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().pendingColorDowngrade?.targetMode).toBe("monochrome");

    controller.dispose();
  });

  it("Defect 4: forwards recoveryStartPage and falls back from missing draft to template or blank document", async () => {
    const tplDoc = makeDocWithText("bicolor_black_red", "Template Fallback");
    const { store, controller, toasts } = setupController(async (path) => {
      if (path === "/api/jobs/j-tpl-fallback/recovery") {
        return makeRecoveryOptions({
          job: makeJob({ id: "j-tpl-fallback", name: "缺草稿任务", printer_id: "p-bicolor" }),
          total_pages: 6,
          default_resume_page: 2,
          source_ref: { draft_id: DRAFT_DELETED, template_id: "t-alive", editor_kind: "unified" },
        });
      }
      if (path === "/api/jobs/j-both-missing/recovery") {
        return makeRecoveryOptions({
          job: makeJob({ id: "j-both-missing", name: "全缺任务", printer_id: "p-mono" }),
          total_pages: 4,
          default_resume_page: 2,
          source_ref: { draft_id: DRAFT_DELETED, template_id: "t-deleted", editor_kind: "unified" },
        });
      }
      if (path === "/api/templates/t-alive?editor_kind=all") {
        return {
          id: "t-alive",
          name: "存活模板",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          document: tplDoc,
        };
      }
      throw makeHttpError(404, "资源不存在");
    });

    // Draft missing (404) -> falls back to template; startPage=4 passed through to recovery options
    await controller.activate({ recoveryJobId: "j-tpl-fallback", recoveryStartPage: 4 });
    expect(store.getState().documentName).toBe("存活模板");
    expect(store.getState().document.objects[0]).toMatchObject({ content: "Template Fallback" });
    expect(controller.getState().pendingRecovery?.startPage).toBe(4);
    expect(controller.getState().pendingRecovery?.options.default_resume_page).toBe(4);

    // Out-of-range startPage=99 ignored (keeps backend default_resume_page=2)
    await controller.activate({ recoveryJobId: "j-tpl-fallback", recoveryStartPage: 99 });
    expect(controller.getState().pendingRecovery?.startPage).toBeNull();
    expect(controller.getState().pendingRecovery?.options.default_resume_page).toBe(2);

    // Both draft & template missing -> opens blank document + notifies user
    toasts.length = 0;
    await controller.activate({ recoveryJobId: "j-both-missing", recoveryStartPage: 3 });
    expect(store.getState().document.objects).toHaveLength(0);
    expect(controller.getState().pendingRecovery?.options.default_resume_page).toBe(3);
    expect(toasts.length).toBeGreaterThan(0);

    // Non-recovery route with missing draft & valid template falls back to template
    await controller.activate({ draftId: DRAFT_DELETED, templateId: "t-alive" });
    expect(store.getState().documentName).toBe("存活模板");

    controller.dispose();
  });

  it("Defect 5: prioritizes URL printer= over draft snapshot printer_id and job printer_id", async () => {
    const draftDoc = makeDocWithText("monochrome", "Recorded Printer");
    const { controller } = setupController(async (path) => {
      if (path === `/api/drafts/${DRAFT_ON_VC}?editor_kind=all`) {
        return {
          id: DRAFT_ON_VC,
          name: "带设备草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: { name: "带设备草稿", document: draftDoc, printer_id: "p-color" },
        };
      }
      if (path === "/api/jobs/j-on-vc/recovery") {
        return makeRecoveryOptions({
          job: makeJob({ id: "j-on-vc", name: "跨机续打", printer_id: "p-bicolor" }),
          source_ref: { draft_id: DRAFT_ON_VC, editor_kind: "unified" },
        });
      }
      throw makeHttpError(404, "not found");
    });

    // Explicit URL printer=p-mono MUST override draft snapshot printer_id=p-color
    await controller.activate({ printerId: "p-mono", draftId: DRAFT_ON_VC });
    expect(controller.getState().selectedPrinterId).toBe("p-mono");

    // Explicit URL printer=p-mono MUST override both job printer_id=p-bicolor and draft printer_id=p-color
    await controller.activate({ printerId: "p-mono", recoveryJobId: "j-on-vc" });
    expect(controller.getState().selectedPrinterId).toBe("p-mono");

    // Without URL printer=, draft snapshot printer_id=p-color takes effect
    await controller.activate({ draftId: DRAFT_ON_VC });
    expect(controller.getState().selectedPrinterId).toBe("p-color");

    controller.dispose();
  });

  it("handles already_handled jobs without popping recovery modal and ignores stale activation after deactivate", async () => {
    const handledDoc = makeDocWithText("monochrome", "Handled Job");
    let resolveSlowRecovery!: (value: unknown) => void;
    const slowRecoveryPromise = new Promise((resolve) => {
      resolveSlowRecovery = resolve;
    });

    const { store, controller, toasts } = setupController(async (path) => {
      if (path === "/api/jobs/j-handled/recovery") {
        return makeRecoveryOptions({
          job: makeJob({ id: "j-handled", name: "已处理任务", printer_id: "p-mono" }),
          can_recover: true,
          already_handled: true,
          source_ref: { draft_id: DRAFT_DONE, editor_kind: "unified" },
        });
      }
      if (path === `/api/drafts/${DRAFT_DONE}?editor_kind=all`) {
        return {
          id: DRAFT_DONE,
          name: "已处理草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: { name: "已处理草稿", document: handledDoc, printer_id: "p-mono" },
        };
      }
      if (path === "/api/jobs/j-slow/recovery") {
        return slowRecoveryPromise;
      }
      throw makeHttpError(404, "not found");
    });

    // already_handled=true must NOT set pendingRecovery even if can_recover=true
    await controller.activate({ recoveryJobId: "j-handled" });
    expect(controller.getState().pendingRecovery).toBeNull();
    expect(store.getState().documentName).toBe("已处理草稿");
    const lastToast = toasts.at(-1)?.message ?? "";
    expect(lastToast.length).toBeGreaterThan(0);
    expect(lastToast.length).toBeLessThanOrEqual(15);

    // Deactivating while an activate() is awaiting backend must cancel stale recovery popup
    const inflight = controller.activate({ recoveryJobId: "j-slow", recoveryStartPage: 3 });
    controller.deactivate();
    resolveSlowRecovery(
      makeRecoveryOptions({
        job: makeJob({ id: "j-slow", name: "慢任务", printer_id: "p-mono" }),
        source_ref: { draft_id: DRAFT_DONE, editor_kind: "unified" },
      }),
    );
    await inflight;
    expect(controller.getState().active).toBe(false);
    expect(controller.getState().pendingRecovery).toBeNull();

    controller.dispose();
  });

  it("UF-16: honors color intent from #color-editor redirect when a monochrome doc is already open", async () => {
    const eventBus = createUnifiedHostEventBus();
    const bridge: UnifiedEditorHostBridge = {
      api: async <T = unknown>(path: string): Promise<T> => {
        if (path.startsWith("/api/barcodes")) return { items: [], unsupported_official: [] } as T;
        if (path.startsWith("/api/label-types")) return { items: [] } as T;
        if (path.startsWith("/api/drafts")) return [] as T;
        if (path.includes("p-color/print-capabilities")) {
          return {
            adapter: "brother_vc500w",
            model: "VC-500W",
            native: true,
            color_capability: "full_color_rgb24",
            default_settings: { mode: "vivid" },
            modes: [],
            fields: {},
          } as T;
        }
        if (path.includes("p-bicolor/print-capabilities")) {
          return {
            adapter: "brother_ql",
            model: "QL-820NWB",
            native: true,
            color_capability: "bicolor_black_red",
            roll_media_kind: "dk_2251_bicolor",
            roll_media_confirmable: true,
            default_settings: { mode: "standard" },
            modes: [],
            fields: {},
          } as T;
        }
        if (path.includes("/print-capabilities")) {
          return {
            adapter: "brother_raster",
            model: "PT-P950NW",
            native: true,
            color_capability: "monochrome_1bit",
            default_settings: { mode: "standard" },
            modes: [],
            fields: {},
          } as T;
        }
        if (path.includes("/media")) {
          if (path.includes("p-color")) {
            return { source: "probe", recognized: true, width_mm: 50 } as T;
          }
          if (path.includes("p-bicolor")) {
            return {
              source: "probe",
              recognized: true,
              width_mm: 62,
              roll_media_kind: "dk_2251_bicolor",
              two_color_detected: true,
            } as T;
          }
          return { source: "probe", recognized: true, width_mm: 24 } as T;
        }
        return {} as T;
      },
      apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
      getPrinters: () => [...SAMPLE_PRINTERS],
      getDefaultStrategy: () => "model_and_media",
      toast: () => {},
      onSubmitted: vi.fn(),
      syncPrinters: async () => {},
      navigateTo: vi.fn(),
      eventBus,
      staticAssetBasePath: "",
      fetchStaticText: async () => JSON.stringify({ items: [] }),
    };

    const s = createUnifiedEditorStore();
    const ctrl = createUnifiedHostController(bridge, s, { storage: createMemoryStorage() });

    // Open monochrome doc with user content in memory
    await ctrl.activate({ printerId: "p-mono", colorMode: "monochrome", startNew: true });
    s.getState().createAndAddObject("text", { content: "保留的黑白文本" });
    expect(s.getState().document.color_mode).toBe("monochrome");

    // 1) #color-editor?printer=p-color upgrades open mono doc losslessly to full_color
    await ctrl.activate({ printerId: "p-color", preferColorMode: true });
    expect(ctrl.getState().selectedPrinterId).toBe("p-color");
    expect(s.getState().document.color_mode).toBe("full_color");
    expect(s.getState().document.objects).toHaveLength(1);

    // 2) #color-editor?printer=p-bicolor upgrades open mono doc to bicolor_black_red
    s.getState().requestColorModeChange("monochrome");
    await ctrl.activate({ printerId: "p-bicolor", preferColorMode: true });
    expect(ctrl.getState().selectedPrinterId).toBe("p-bicolor");
    expect(s.getState().document.color_mode).toBe("bicolor_black_red");
    expect(s.getState().document.objects).toHaveLength(1);

    // 3) #color-editor?printer=p-mono keeps monochrome (does not force color on mono device)
    s.getState().requestColorModeChange("monochrome");
    await ctrl.activate({ printerId: "p-mono", preferColorMode: true });
    expect(ctrl.getState().selectedPrinterId).toBe("p-mono");
    expect(s.getState().document.color_mode).toBe("monochrome");

    // 4) Bare #color-editor (no printer=) honors color intent even when current printer is mono
    await ctrl.activate({ preferColorMode: true });
    expect(s.getState().document.color_mode).toBe("full_color");
    expect(s.getState().document.objects).toHaveLength(1);

    // 5) Full-color doc with sticker -> #color-editor?printer=p-bicolor asks downgrade confirmation
    s.getState().createAndAddObject("sticker", undefined);
    await ctrl.activate({ printerId: "p-bicolor", preferColorMode: true });
    expect(s.getState().document.color_mode).toBe("full_color");
    expect(s.getState().pendingColorDowngrade?.targetMode).toBe("bicolor_black_red");

    ctrl.dispose();
  });
});
