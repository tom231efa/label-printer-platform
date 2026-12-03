import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultDocument, createDefaultUnifiedDocument } from "../model/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import type { HostHttpError } from "./bridge.ts";
import { hasInlineImages } from "./inline-asset-migrator.ts";
import { createUnifiedHostApiClient } from "./unified-api-client.ts";
import {
  createUnifiedDraftManager,
  UNIFIED_LOCAL_RECOVERY_STORAGE_KEY,
} from "./unified-draft-manager.ts";
import {
  createUnifiedHostEventBus,
  type StorageLike,
  type UnifiedActiveTemplateRef,
  type UnifiedEditorHostBridge,
} from "./unified-host-types.ts";

const PNG_1X1_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const PNG_DATA_URL = `data:image/png;base64,${PNG_1X1_B64}`;
const ASSET_ID = `sha256_${"b".repeat(64)}`;
const DRAFT_ID_1 = "11111111-2222-4333-8444-555555555551";
const DRAFT_ID_2 = "11111111-2222-4333-8444-555555555552";
const LEGACY_MONO_DRAFT_ID = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeee1";
const LEGACY_COLOR_DRAFT_ID = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeee2";

function makeHttpError(message: string, http: number): HostHttpError {
  const err = new Error(message) as HostHttpError;
  err.http = http;
  err.status = http;
  return err;
}

function createMemoryStorage(): StorageLike & { readonly map: Map<string, string> } {
  const map = new Map<string, string>();
  return {
    map,
    getItem: (k) => map.get(k) ?? null,
    setItem: (k, v) => {
      map.set(k, v);
    },
    removeItem: (k) => {
      map.delete(k);
    },
  };
}

type MockApiFn = (path: string, options?: RequestInit) => Promise<unknown>;

function createHarness(apiImpl: MockApiFn, storage = createMemoryStorage()) {
  const api = vi.fn<MockApiFn>(apiImpl);
  const bridge: UnifiedEditorHostBridge = {
    api: ((path: string, options?: RequestInit) =>
      api(path, options)) as UnifiedEditorHostBridge["api"],
    apiBinary: vi.fn(),
    getPrinters: () => [],
    getDefaultStrategy: () => "balanced",
    toast: vi.fn(),
    onSubmitted: vi.fn(),
    syncPrinters: vi.fn().mockResolvedValue(undefined),
    navigateTo: vi.fn(),
  };
  const eventBus = createUnifiedHostEventBus();
  const apiClient = createUnifiedHostApiClient(bridge);
  const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
  let activeTemplate: UnifiedActiveTemplateRef | null = null;
  let idSeq = 0;
  const ids = [DRAFT_ID_1, DRAFT_ID_2];
  const onStateChange = vi.fn();

  const manager = createUnifiedDraftManager({
    apiClient,
    store,
    eventBus,
    getActiveTemplate: () => activeTemplate,
    setActiveTemplate: (tpl) => {
      activeTemplate = tpl;
    },
    storage,
    autoSaveDelayMs: 50,
    idFactory: () => ids[idSeq++] ?? `00000000-0000-4000-8000-00000000000${String(idSeq)}`,
    now: () => 1_700_000_000_000,
    onStateChange,
  });
  return {
    api,
    apiClient,
    store,
    eventBus,
    storage,
    manager,
    getActiveTemplate: () => activeTemplate,
    onStateChange,
  };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("UnifiedDraftManager — v3 save, debounce, restore, and legacy v1/v2 migration", () => {
  it("debounces autosave, persists v3 unified draft with dataset metadata, and emits draft:status", async () => {
    vi.useFakeTimers();
    const statuses: string[] = [];
    const { api, store, eventBus, manager } = createHarness(async (_path, init) => {
      const body = JSON.parse(String(init?.body)) as {
        name: string;
        snapshot: unknown;
        revision: number;
      };
      return {
        id: DRAFT_ID_1,
        name: body.name,
        snapshot: body.snapshot,
        editor_kind: "unified",
        schema_version: 3,
        revision: body.revision + 1,
        updated_at: 100,
      };
    });

    eventBus.on("draft:status", (evt) => statuses.push(evt.state.status));
    eventBus.selectPrinter("printer-1", "shell");
    eventBus.setActiveDataset(
      {
        id: "ds-1",
        revision: 2,
        name: "资产表",
        data: { columns: ["名称"], rows: [["A"], ["B"]] },
      },
      { view: { query: "A" }, source: "data-view" },
    );
    eventBus.setPreviewRow(1, "data-view");

    manager.setActive(true);
    store.getState().setDocumentName("机柜标签");
    store.getState().createAndAddObject("text", { content: "RACK-01" });

    manager.schedule();
    await vi.advanceTimersByTimeAsync(60);

    expect(api).toHaveBeenCalledTimes(1);
    expect(api).toHaveBeenCalledWith(`/api/drafts/${DRAFT_ID_1}?editor_kind=unified`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: expect.any(String),
    });
    const sent = JSON.parse(String(api.mock.calls[0]?.[1]?.body));
    expect(sent.editor_kind).toBe("unified");
    expect(sent.snapshot.document.schema_version).toBe(3);
    expect(sent.snapshot.printer_id).toBe("printer-1");
    expect(sent.snapshot.dataset.name).toBe("资产表");
    expect(sent.snapshot.preview_row).toBe(1);

    expect(manager.getState().status).toBe("saved");
    expect(manager.getState().revision).toBe(1);
    expect(manager.isCurrentSaved()).toBe(true);
    expect(statuses).toContain("saving");
    expect(statuses.at(-1)).toBe("saved");
  });

  it("restores legacy v1 mono draft with inline_source (zero writes), detaches legacy ID, and lazily uploads on first save", async () => {
    const requests: string[] = [];
    const { store, manager } = createHarness(async (path, init) => {
      const method = init?.method ?? "GET";
      requests.push(`${method} ${path}`);
      if (path === `/api/drafts/${LEGACY_MONO_DRAFT_ID}?editor_kind=all` && method === "GET") {
        return {
          id: LEGACY_MONO_DRAFT_ID,
          name: "旧单色草稿",
          editor_kind: "mono",
          schema_version: 1,
          revision: 3,
          updated_at: 500,
          snapshot: {
            name: "旧单色草稿",
            document: {
              schema_version: 1,
              type_id: "tape-24",
              width_mm: 60,
              height_mm: 24,
              orientation: "landscape",
              objects: [
                {
                  id: "img_1",
                  type: "image",
                  x_mm: 2,
                  y_mm: 2,
                  width_mm: 16,
                  height_mm: 16,
                  source: PNG_DATA_URL,
                  source_original: PNG_DATA_URL,
                },
              ],
            },
            dataset: {
              id: "ds-mono",
              revision: 1,
              name: "旧数据",
              data: { columns: ["名称"], rows: [["一"]] },
            },
            preview_row: 0,
          },
        };
      }
      if (path === "/api/editor/assets" && method === "POST") {
        return {
          asset_id: ASSET_ID,
          mime_type: "image/png",
          width: 24,
          height: 24,
          byte_len: 68,
          deduplicated: false,
        };
      }
      if (path === `/api/drafts/${DRAFT_ID_1}?editor_kind=unified` && method === "PUT") {
        const body = JSON.parse(String(init?.body));
        return {
          id: DRAFT_ID_1,
          name: body.name,
          snapshot: body.snapshot,
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 600,
        };
      }
      throw new Error(`Unexpected: ${method} ${path}`);
    });

    const restored = await manager.restoreDraft(LEGACY_MONO_DRAFT_ID);
    expect(restored.migratedFrom).toBe(1);
    expect(restored.sourceEditorKind).toBe("mono");
    expect(restored.detachedFromLegacyDraft).toBe(true);
    expect(restored.hasInlineImages).toBe(true);
    expect(requests).toEqual([`GET /api/drafts/${LEGACY_MONO_DRAFT_ID}?editor_kind=all`]);
    // Detached so future saves create a fresh unified draft instead of hitting 409 on the mono row.
    expect(manager.getState().draftId).toBeNull();
    expect(manager.isCurrentSaved()).toBe(true);
    expect(hasInlineImages(store.getState().document)).toBe(true);

    // First edit + save lazily uploads inline_source -> asset_id and writes a new unified draft UUID.
    store.getState().createAndAddObject("text", { content: "新标题" });
    const saved = await manager.saveNow({ manual: true });
    expect("unchanged" in saved).toBe(false);
    expect(requests).toEqual([
      `GET /api/drafts/${LEGACY_MONO_DRAFT_ID}?editor_kind=all`,
      "POST /api/editor/assets",
      `PUT /api/drafts/${DRAFT_ID_1}?editor_kind=unified`,
    ]);
    expect(hasInlineImages(store.getState().document)).toBe(false);
    expect(manager.getState().draftId).toBe(DRAFT_ID_1);
    expect(manager.getState().revision).toBe(1);
  });

  it("restores legacy v2 color draft via ?editor_kind=all and auto-migrates to v3", async () => {
    const v2Doc = createDefaultDocument({ colorMode: "bicolor_black_red" });
    const { store, manager } = createHarness(async (path) => {
      if (path === `/api/drafts/${LEGACY_COLOR_DRAFT_ID}?editor_kind=all`) {
        return {
          id: LEGACY_COLOR_DRAFT_ID,
          name: "旧双色草稿",
          editor_kind: "color",
          schema_version: 2,
          revision: 2,
          updated_at: 700,
          snapshot: { name: "旧双色草稿", document: v2Doc, printer_id: "ql-820" },
        };
      }
      throw new Error(`Unexpected: ${path}`);
    });

    const res = await manager.restoreDraft(LEGACY_COLOR_DRAFT_ID);
    expect(res.migratedFrom).toBe(2);
    expect(res.sourceEditorKind).toBe("color");
    expect(res.detachedFromLegacyDraft).toBe(true);
    expect(store.getState().document.schema_version).toBe(3);
    expect(store.getState().document.color_mode).toBe("bicolor_black_red");
  });
});

describe("UnifiedDraftManager — 401 local recovery, 409 conflict fork, and delete", () => {
  it("backs up to local storage on 401 and restores automatically in a fresh tab after login", async () => {
    const storage = createMemoryStorage();
    let expired = true;
    const h1 = createHarness(async (_path, init) => {
      if (expired) throw makeHttpError("登录已过期", 401);
      const body = JSON.parse(String(init?.body));
      return {
        id: DRAFT_ID_1,
        name: body.name,
        snapshot: body.snapshot,
        editor_kind: "unified",
        schema_version: 3,
        revision: 1,
        updated_at: 900,
      };
    }, storage);

    const sessionEvents: string[] = [];
    h1.eventBus.on("session:expired", () => sessionEvents.push("expired"));
    h1.eventBus.on("session:restored", () => sessionEvents.push("restored"));

    h1.store.getState().setDocumentName("断线草稿");
    h1.store.getState().createAndAddObject("text", { content: "重要内容" });
    h1.eventBus.setActiveDataset(
      { id: "ds-2", revision: 1, name: "离线数据", data: { columns: ["K"], rows: [["V"]] } },
      { source: "editor" },
    );

    await expect(h1.manager.saveNow({ manual: true })).rejects.toThrow("登录已过期");
    expect(h1.manager.getState().status).toBe("session_expired");
    expect(h1.manager.getState().hasLocalBackup).toBe(true);
    expect(storage.getItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY)).not.toBeNull();
    expect(sessionEvents).toEqual(["expired"]);

    // Simulate reload into a fresh pristine editor tab after re-login.
    expired = false;
    const h2 = createHarness(async (_path, init) => {
      const body = JSON.parse(String(init?.body));
      return {
        id: DRAFT_ID_1,
        name: body.name,
        snapshot: body.snapshot,
        editor_kind: "unified",
        schema_version: 3,
        revision: 1,
        updated_at: 950,
      };
    }, storage);

    expect(h2.manager.getState().hasLocalBackup).toBe(true);
    h2.manager.recoverAfterLogin();
    expect(h2.store.getState().documentName).toBe("断线草稿");
    expect(h2.store.getState().document.objects).toHaveLength(1);
    expect(h2.eventBus.getActiveDataset()?.name).toBe("离线数据");

    await h2.manager.saveNow({ manual: true });
    expect(h2.manager.getState().status).toBe("saved");
    expect(h2.manager.getState().hasLocalBackup).toBe(false);
    expect(storage.getItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY)).toBeNull();
  });

  it("handles 409 conflict by pausing autosave until forkAndSave, and forwards editorKind on deleteDraft", async () => {
    let failConflict = true;
    const { api, store, manager } = createHarness(async (path, init) => {
      if (init?.method === "DELETE") return null;
      if (failConflict) throw makeHttpError("草稿冲突", 409);
      const body = JSON.parse(String(init?.body));
      const id = path.split("/").pop()?.split("?")[0] ?? DRAFT_ID_2;
      return {
        id,
        name: body.name,
        snapshot: body.snapshot,
        editor_kind: "unified",
        schema_version: 3,
        revision: 1,
        updated_at: 1000,
      };
    });

    store.getState().setDocumentName("冲突标签");
    store.getState().createAndAddObject("text", { content: "A" });
    await expect(manager.saveNow({ manual: true })).rejects.toThrow("草稿冲突");
    expect(manager.getState().status).toBe("conflict");
    expect(manager.getState().hasConflict).toBe(true);
    await expect(manager.preserve()).rejects.toThrow();

    failConflict = false;
    await manager.forkAndSave();
    expect(manager.getState().status).toBe("saved");
    expect(manager.getState().draftId).toBe(DRAFT_ID_2);
    expect(manager.getState().hasConflict).toBe(false);

    // Deleting a legacy mono draft forwards exact editor_kind=mono without pausing active unified draft.
    await manager.deleteDraft(LEGACY_MONO_DRAFT_ID, 4, "mono");
    expect(api).toHaveBeenLastCalledWith(
      `/api/drafts/${LEGACY_MONO_DRAFT_ID}?revision=4&editor_kind=mono`,
      { method: "DELETE" },
    );
    expect(manager.getState().status).toBe("saved");

    // Deleting active draft resets draft slot and pauses autosave.
    await manager.deleteDraft(DRAFT_ID_2, 1, "unified");
    expect(manager.getState().status).toBe("paused");
    expect(manager.getState().draftId).toBeNull();

    // Disconnect clears state & storage.
    manager.disconnect();
    expect(manager.getState().status).toBe("idle");
  });

  it("backs up inline-image documents on 401 during lazy asset upload and discards corrupted local backups", async () => {
    const storage = createMemoryStorage();
    storage.setItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY, "{not-valid-json");

    let failAuth = true;
    const { store, manager } = createHarness(async (path, init) => {
      if (path === "/api/editor/assets" && init?.method === "POST") {
        if (failAuth) throw makeHttpError("登录已过期", 401);
        return {
          asset_id: ASSET_ID,
          mime_type: "image/png",
          width: 16,
          height: 16,
          byte_len: 68,
          deduplicated: false,
        };
      }
      if (init?.method === "PUT") {
        const body = JSON.parse(String(init.body));
        return {
          id: DRAFT_ID_1,
          name: body.name,
          snapshot: body.snapshot,
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1200,
        };
      }
      throw new Error(`Unexpected: ${path}`);
    }, storage);

    // Corrupted backup was purged during initialization.
    expect(manager.getState().hasLocalBackup).toBe(false);
    expect(storage.getItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY)).toBeNull();

    // Load a v1 document with inline image into store.
    store.getState().loadDocument({
      schema_version: 1,
      type_id: "tape-24",
      width_mm: 50,
      height_mm: 24,
      orientation: "landscape",
      objects: [
        {
          id: "img_x",
          type: "image",
          x_mm: 2,
          y_mm: 2,
          width_mm: 12,
          height_mm: 12,
          source: PNG_DATA_URL,
        },
      ],
    });
    expect(hasInlineImages(store.getState().document)).toBe(true);

    // Trigger 401 during lazy asset upload -> must persist backup locally with inline_source intact.
    await expect(manager.saveNow({ manual: true })).rejects.toThrow("登录已过期");
    expect(manager.getState().status).toBe("session_expired");
    expect(manager.getState().hasLocalBackup).toBe(true);
    expect(storage.getItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY)).toContain(PNG_1X1_B64);

    // After re-login in the same tab, saving succeeds, uploads asset, and clears backup.
    failAuth = false;
    manager.recoverAfterLogin();
    await manager.saveNow({ manual: true });
    expect(manager.getState().status).toBe("saved");
    expect(manager.getState().hasLocalBackup).toBe(false);
    expect(hasInlineImages(store.getState().document)).toBe(false);
  });

  it("skips debounced draft write when user undoes back to clean blank before timer fires", async () => {
    vi.useFakeTimers();
    try {
      const puts: string[] = [];
      const { store, manager } = createHarness(async (path, init) => {
        if (init?.method === "PUT") puts.push(path);
        return {
          id: DRAFT_ID_1,
          name: "未命名标签",
          snapshot: {},
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1500,
        };
      });

      manager.setActive(true);
      store.getState().createAndAddObject("text", { content: "撤销前" });
      manager.schedule();
      // Undo back to clean blank before 1500ms fires
      store.getState().undo();
      await vi.advanceTimersByTimeAsync(2000);
      expect(puts).toHaveLength(0);
      expect(manager.getState().draftId).toBeNull();
      expect(manager.hasUnsavedWork()).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("B3: preserves auto_fit text placement and restores dataset before document across 3 save/restore cycles", async () => {
    const savedDrafts = new Map<string, { name: string; snapshot: unknown; revision: number }>();
    const makeHarnessWithStorage = () =>
      createHarness(async (path, init) => {
        if (init?.method === "PUT") {
          const body = JSON.parse(String(init.body)) as {
            name: string;
            snapshot: unknown;
            revision: number;
          };
          const rec = { name: body.name, snapshot: body.snapshot, revision: body.revision + 1 };
          savedDrafts.set(DRAFT_ID_1, rec);
          return {
            id: DRAFT_ID_1,
            ...rec,
            editor_kind: "unified",
            schema_version: 3,
            updated_at: 2000,
          };
        }
        if (path.startsWith(`/api/drafts/${DRAFT_ID_1}`)) {
          const rec = savedDrafts.get(DRAFT_ID_1);
          if (!rec) throw makeHttpError("not found", 404);
          return {
            id: DRAFT_ID_1,
            ...rec,
            editor_kind: "unified",
            schema_version: 3,
            updated_at: 2000,
          };
        }
        throw makeHttpError(`unexpected ${path}`, 404);
      });

    const h1 = makeHarnessWithStorage();
    const dataset = {
      id: "ds-autofit",
      revision: 1,
      name: "序列数据",
      data: { columns: ["col"], rows: [["X"], ["W".repeat(16)]] },
    };
    h1.eventBus.setActiveDataset(dataset, { source: "data-view" });
    h1.eventBus.setPreviewRow(0, "data-view");
    h1.store.getState().setTextMeasureContext({ row: { col: "X" }, index: 0 });
    h1.store.getState().updateCanvas({ width_mm: 60, height_mm: 20, margin_preset: "small" });
    const created = h1.store.getState().createAndAddObject("text", {
      content: "{{col}}",
      font_size_mm: 4,
      x_mm: 40,
      y_mm: 6,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const tid = created.value.id;
    h1.store.getState().setObjectsAutoFit([tid], true);
    h1.store.getState().updateObject(tid, { x_mm: 38.045 });

    const originalDocJson = JSON.stringify(h1.store.getState().document);
    const originalObj = h1.store.getState().document.objects.find((o) => o.id === tid);
    await h1.manager.saveNow({ manual: true });

    // Restore -> save -> restore -> save -> restore (3 cycles) in fresh stores
    for (let cycle = 0; cycle < 3; cycle += 1) {
      const fresh = makeHarnessWithStorage();
      const restored = await fresh.manager.restoreDraft(DRAFT_ID_1);
      // Dataset context must already be populated in store when loadDocument runs
      expect(fresh.store.getState().textMeasureContext?.row).toEqual({ col: "X" });
      expect(JSON.stringify(fresh.store.getState().document)).toBe(originalDocJson);
      expect(fresh.store.getState().document.objects.find((o) => o.id === tid)).toEqual(
        originalObj,
      );
      expect(restored.document).toEqual(JSON.parse(originalDocJson));
      expect(fresh.manager.hasUnsavedWork()).toBe(false);
      await fresh.manager.saveNow({ manual: true, force: true });
    }
  });
});
