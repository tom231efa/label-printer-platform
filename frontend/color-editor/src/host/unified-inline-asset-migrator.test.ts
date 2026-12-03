import { describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  migrateV1ToV3,
  type UnifiedDocument,
  validateUnifiedDocument,
} from "../model/index.ts";
import { createUnifiedEditorStore, selectUnifiedIsDirty } from "../store/index.ts";
import {
  applyInlineMigrationToStore,
  countInlineImages,
  createInlineAssetMigrator,
  decodeInlineImageDataUrl,
  hasInlineImages,
  openUnifiedTemplate,
  saveUnifiedTemplate,
} from "./inline-asset-migrator.ts";
import { createUnifiedHostApiClient } from "./unified-api-client.ts";
import type { UnifiedEditorHostBridge } from "./unified-host-types.ts";

// Valid minimal 1x1 transparent PNG payload (base64).
const PNG_1X1_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const PNG_DATA_URL_A = `data:image/png;base64,${PNG_1X1_B64}`;
const PNG_DATA_URL_B = `data:image/webp;base64,${PNG_1X1_B64}`;

const ASSET_ID_A = `sha256_${"1".repeat(64)}`;
const ASSET_ID_B = `sha256_${"2".repeat(64)}`;

function makeLegacyV1DocWithInlineImages(): Record<string, unknown> {
  return {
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
        source: PNG_DATA_URL_A,
        source_original: PNG_DATA_URL_A,
      },
      {
        id: "img_2",
        type: "image",
        x_mm: 22,
        y_mm: 2,
        width_mm: 16,
        height_mm: 16,
        source: PNG_DATA_URL_A,
      },
    ],
  };
}

function makeDocWithTableInlineImage(): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
  return {
    ...doc,
    objects: [
      {
        id: "img_top",
        type: "image",
        name: "主图",
        x_mm: 2,
        y_mm: 2,
        width_mm: 12,
        height_mm: 12,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        parent_id: null,
        asset_id: null,
        inline_source: PNG_DATA_URL_A,
        inline_original: PNG_DATA_URL_B,
        natural_width: 0,
        natural_height: 0,
        fit: "contain",
        crop_rect: { x: 0, y: 0, w: 1, h: 1 },
        trim_shape: "rectangle",
        transparent_bg: false,
        filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
        bicolor_mode: "threshold",
        image_settings: null,
      },
    ],
    table_groups: [
      {
        id: "tbl_1",
        name: "表格",
        x_mm: 16,
        y_mm: 2,
        width_mm: 20,
        height_mm: 16,
        rows: 1,
        columns: 1,
        font_size_mm: 3,
        line_width_mm: 0.3,
        line_style: "solid",
        padding_mm: 0.5,
        borders: {
          outer: { style: "solid", width_mm: 0.3, color: "#000000" },
          inner_h: { style: "solid", width_mm: 0.2, color: "#000000" },
          inner_v: { style: "solid", width_mm: 0.2, color: "#000000" },
        },
        cells: [
          {
            row: 0,
            col: 0,
            rowspan: 1,
            colspan: 1,
            text: "",
            kind: "image",
            image: {
              asset_id: null,
              inline_source: PNG_DATA_URL_A,
              inline_original: PNG_DATA_URL_A,
              fit: "contain",
              flip_x: false,
              flip_y: false,
              transparent_bg: false,
              crop_rect: { x: 0, y: 0, w: 1, h: 1 },
            },
          },
        ],
      },
    ],
  };
}

describe("InlineAssetMigrator", () => {
  it("decodes valid raster image data URLs and rejects invalid or oversized payloads", () => {
    const decoded = decodeInlineImageDataUrl(PNG_DATA_URL_A);
    expect(decoded.mimeType).toBe("image/png");
    expect(decoded.byteLength).toBeGreaterThan(0);
    expect(decoded.blob.type).toBe("image/png");

    expect(() => decodeInlineImageDataUrl("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=")).toThrow();
    expect(() => decodeInlineImageDataUrl("http://192.0.2.1/img.png")).toThrow();
    expect(() => decodeInlineImageDataUrl("data:image/png;base64,")).toThrow();
    expect(() => decodeInlineImageDataUrl(PNG_DATA_URL_A, 8)).toThrow();
  });

  it("deduplicates uploads across objects and table cells, fills natural dims, and clears inline fields", async () => {
    const uploadAsset = vi.fn().mockResolvedValue({
      asset_id: ASSET_ID_A,
      mime_type: "image/png",
      width: 120,
      height: 80,
      byte_len: 68,
      deduplicated: false,
    });
    const migrator = createInlineAssetMigrator({ uploadAsset });
    const doc = makeDocWithTableInlineImage();

    expect(hasInlineImages(doc)).toBe(true);
    expect(countInlineImages(doc)).toBe(2);

    const res = await migrator.migrateDocument(doc);
    expect(uploadAsset).toHaveBeenCalledTimes(1);
    expect(res.uploadedCount).toBe(1);
    expect(res.migratedCount).toBe(2);
    expect(hasInlineImages(res.document)).toBe(false);
    expect(countInlineImages(res.document)).toBe(0);

    const img = res.document.objects[0];
    expect(img?.type).toBe("image");
    if (img?.type === "image") {
      expect(img.asset_id).toBe(ASSET_ID_A);
      expect(img.inline_source).toBeNull();
      expect(img.inline_original).toBeNull();
      expect(img.natural_width).toBe(120);
      expect(img.natural_height).toBe(80);
    }
    const cellImg = res.document.table_groups[0]?.cells[0]?.image;
    expect(cellImg?.asset_id).toBe(ASSET_ID_A);
    expect(cellImg?.inline_source).toBeNull();
    expect(cellImg?.inline_original).toBeNull();

    expect(validateUnifiedDocument(res.document).valid).toBe(true);

    // Second run with another copy hits in-memory cache (0 new uploads).
    const res2 = await migrator.migrateDocument(doc);
    expect(uploadAsset).toHaveBeenCalledTimes(1);
    expect(res2.uploadedCount).toBe(0);
    expect(res2.migratedCount).toBe(2);

    migrator.clearCache();
    await migrator.migrateDocument(doc);
    expect(uploadAsset).toHaveBeenCalledTimes(2);
  });

  it("supports single-object lazy migration and strips inline fields when valid asset_id exists", async () => {
    const uploadAsset = vi.fn().mockResolvedValue({
      asset_id: ASSET_ID_B,
      mime_type: "image/webp",
      width: 64,
      height: 64,
      byte_len: 68,
      deduplicated: false,
    });
    const migrator = createInlineAssetMigrator({ uploadAsset });
    const doc = migrateV1ToV3(makeLegacyV1DocWithInlineImages());

    const partial = await migrator.migrateObject(doc, "img_1");
    expect(uploadAsset).toHaveBeenCalledTimes(1);
    expect(partial.migratedCount).toBe(1);
    const first = partial.document.objects.find((o) => o.id === "img_1");
    const second = partial.document.objects.find((o) => o.id === "img_2");
    expect(first?.type === "image" ? first.asset_id : null).toBe(ASSET_ID_B);
    expect(first?.type === "image" ? first.inline_source : "x").toBeNull();
    expect(second?.type === "image" ? second.inline_source : null).toBe(PNG_DATA_URL_A);

    // Object already having valid asset_id + stale inline_source clears without re-uploading.
    const alreadyMigratedDoc: UnifiedDocument = {
      ...partial.document,
      objects: partial.document.objects.map((o) =>
        o.id === "img_1" && o.type === "image" ? { ...o, inline_source: PNG_DATA_URL_A } : o,
      ),
    };
    const cleaned = await migrator.migrateObject(alreadyMigratedDoc, "img_1");
    expect(uploadAsset).toHaveBeenCalledTimes(1);
    expect(cleaned.uploadedCount).toBe(0);
    expect(cleaned.migratedCount).toBe(1);
  });

  it("applies migration patches to store without adding undo history and skips stale concurrent edits", async () => {
    const doc = migrateV1ToV3(makeLegacyV1DocWithInlineImages());
    const store = createUnifiedEditorStore(doc);
    const uploadAsset = vi.fn().mockResolvedValue({
      asset_id: ASSET_ID_A,
      mime_type: "image/png",
      width: 40,
      height: 40,
      byte_len: 68,
      deduplicated: false,
    });
    const migrator = createInlineAssetMigrator({ uploadAsset });
    const result = await migrator.migrateDocument(store.getState().document);

    // Simulate concurrent user edit replacing img_2's inline_source while upload was in flight.
    store.setState({
      document: {
        ...store.getState().document,
        objects: store
          .getState()
          .document.objects.map((o) =>
            o.id === "img_2" && o.type === "image" ? { ...o, inline_source: PNG_DATA_URL_B } : o,
          ),
      },
    });

    const applied = applyInlineMigrationToStore(store, result);
    expect(applied).toBe(true);
    expect(store.getState().past).toHaveLength(0);

    const live1 = store.getState().document.objects.find((o) => o.id === "img_1");
    const live2 = store.getState().document.objects.find((o) => o.id === "img_2");
    expect(live1?.type === "image" ? live1.asset_id : null).toBe(ASSET_ID_A);
    expect(live1?.type === "image" ? live1.inline_source : "x").toBeNull();
    // Stale img_2 kept its newer inline_source instead of being clobbered.
    expect(live2?.type === "image" ? live2.inline_source : null).toBe(PNG_DATA_URL_B);
  });
});

describe("openUnifiedTemplate & saveUnifiedTemplate — zero-write open + lazy asset upgrade", () => {
  it("opens legacy mono template with inline_source without any writes, then lazily uploads and upgrades on first save", async () => {
    const requests: Array<{ path: string; method: string; body?: unknown }> = [];
    const v1Doc = makeLegacyV1DocWithInlineImages();

    const api = vi.fn<(path: string, init?: RequestInit) => Promise<unknown>>(
      async (path, init) => {
        const method = init?.method ?? "GET";
        requests.push({ path, method, body: init?.body });
        if (path === "/api/templates/tpl-mono-1?editor_kind=all" && method === "GET") {
          return {
            id: "tpl-mono-1",
            name: "旧单色含图模板",
            editor_kind: "mono",
            schema_version: 1,
            document: v1Doc,
            revision: 4,
            updated_at: 1000,
          };
        }
        if (path === "/api/editor/assets" && method === "POST") {
          return {
            asset_id: ASSET_ID_A,
            mime_type: "image/png",
            width: 32,
            height: 32,
            byte_len: 68,
            deduplicated: false,
          };
        }
        if (path === "/api/templates/tpl-mono-1?editor_kind=unified" && method === "PUT") {
          const parsed = JSON.parse(String(init?.body)) as {
            name: string;
            document: UnifiedDocument;
          };
          return {
            id: "tpl-mono-1",
            name: parsed.name,
            editor_kind: "unified",
            schema_version: 3,
            document: parsed.document,
            revision: 5,
            updated_at: 2000,
          };
        }
        if (path === "/api/templates?editor_kind=unified" && method === "POST") {
          const parsed = JSON.parse(String(init?.body)) as {
            name: string;
            document: UnifiedDocument;
          };
          return {
            id: "tpl-copy-1",
            name: parsed.name,
            editor_kind: "unified",
            schema_version: 3,
            document: parsed.document,
            revision: 1,
            updated_at: 3000,
          };
        }
        throw new Error(`Unexpected request: ${method} ${path}`);
      },
    );

    const bridge: UnifiedEditorHostBridge = {
      api: ((path: string, init?: RequestInit) =>
        api(path, init)) as UnifiedEditorHostBridge["api"],
      apiBinary: vi.fn(),
      getPrinters: () => [],
      getDefaultStrategy: () => "balanced",
      toast: vi.fn(),
      onSubmitted: vi.fn(),
      syncPrinters: vi.fn().mockResolvedValue(undefined),
      navigateTo: vi.fn(),
    };
    const apiClient = createUnifiedHostApiClient(bridge);
    const store = createUnifiedEditorStore();
    const migrator = createInlineAssetMigrator({
      uploadAsset: (blob, opts) => apiClient.uploadAsset(blob, opts),
    });

    // 1. Open legacy v1 template: ZERO write requests!
    const opened = await openUnifiedTemplate({
      apiClient,
      store,
      id: "tpl-mono-1",
    });
    expect(opened.migratedFrom).toBe(1);
    expect(opened.hasInlineImages).toBe(true);
    expect(opened.activeTemplate).toEqual({
      id: "tpl-mono-1",
      name: "旧单色含图模板",
      revision: 4,
      editorKind: "mono",
      schemaVersion: 1,
    });
    expect(requests.map((r) => `${r.method} ${r.path}`)).toEqual([
      "GET /api/templates/tpl-mono-1?editor_kind=all",
    ]);
    expect(hasInlineImages(store.getState().document)).toBe(true);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);

    // 2. First save: uploads inline image -> asset_id, clears inline_source, upgrades in place via PUT unified.
    const saved = await saveUnifiedTemplate({
      apiClient,
      store,
      inlineMigrator: migrator,
      activeTemplate: opened.activeTemplate,
    });
    expect(saved.upgradedFromLegacy).toBe(true);
    expect(saved.migration.uploadedCount).toBe(1);
    expect(saved.migration.migratedCount).toBe(2);
    expect(hasInlineImages(saved.document)).toBe(false);
    expect(hasInlineImages(store.getState().document)).toBe(false);
    expect(validateUnifiedDocument(saved.document).valid).toBe(true);
    expect(saved.activeTemplate).toEqual({
      id: "tpl-mono-1",
      name: "旧单色含图模板",
      revision: 5,
      editorKind: "unified",
      schemaVersion: 3,
    });
    expect(store.getState().past).toHaveLength(0);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(requests.map((r) => `${r.method} ${r.path}`)).toEqual([
      "GET /api/templates/tpl-mono-1?editor_kind=all",
      "POST /api/editor/assets",
      "PUT /api/templates/tpl-mono-1?editor_kind=unified",
    ]);

    // 3. Second save (as copy): ZERO asset uploads.
    const copy = await saveUnifiedTemplate({
      apiClient,
      store,
      inlineMigrator: migrator,
      activeTemplate: saved.activeTemplate,
      saveAsCopy: true,
      name: "旧单色含图模板 副本",
    });
    expect(copy.upgradedFromLegacy).toBe(false);
    expect(copy.migration.uploadedCount).toBe(0);
    expect(requests.filter((r) => r.path === "/api/editor/assets")).toHaveLength(1);
    expect(requests.at(-1)?.method).toBe("POST");
    expect(requests.at(-1)?.path).toBe("/api/templates?editor_kind=unified");
  });
});
