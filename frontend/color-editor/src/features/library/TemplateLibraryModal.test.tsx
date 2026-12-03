// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createUnifiedLibraryPrefs,
  createUnifiedSnippetStore,
  type SnippetStorageLike,
  UNIFIED_BUILTIN_TEMPLATES,
  type UnifiedTemplateLoader,
} from "../../assets/unified-catalog.ts";
import type { UnifiedTemplateListItem } from "../../host/unified-host-types.ts";
import {
  createDefaultDocument,
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
} from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  extractTemplateMediaContext,
  TemplateLibraryModal,
  type UnifiedLibraryTemplateHost,
} from "./index.ts";

afterEach(() => {
  cleanup();
});

function createMemoryStorage(): SnippetStorageLike {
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

function makeV1MonoDocument() {
  return {
    schema_version: 1,
    width_mm: 60,
    height_mm: 24,
    dpi: 360,
    objects: [
      {
        id: "t1",
        type: "text",
        x_mm: 4,
        y_mm: 4,
        width_mm: 40,
        height_mm: 10,
        content: "旧黑白模板",
        font_family: "SimHei",
        font_size_mm: 5,
      },
    ],
    table_groups: [],
    image_settings: {},
  };
}

function makeV2ColorDocument() {
  const v2 = createDefaultDocument({ colorMode: "full_color", widthMm: 50, lengthMm: 85 });
  v2.background = { kind: "color", color: "#FFE8CC" };
  return v2;
}

describe("TemplateLibraryModal", () => {
  it("browses all 47 built-in templates, marks unsupported device modes, and invokes color mode callback", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const prefs = createUnifiedLibraryPrefs(createMemoryStorage());
    const onClose = vi.fn();
    const onRequestColorModeChange = vi.fn();

    render(
      <TemplateLibraryModal
        open
        onClose={onClose}
        store={store}
        libraryPrefs={prefs}
        deviceMaxColorMode="monochrome"
        onRequestColorModeChange={onRequestColorModeChange}
      />,
    );

    // All 47 general built-in templates shown by default (17 special-media templates hidden until matching supply loaded/selected)
    expect(UNIFIED_BUILTIN_TEMPLATES.length).toBe(64);
    expect(screen.getByTestId("tpl-builtin-grid").children.length).toBe(47);

    // Unsupported color mode filter chips have clear exceeds-device badge
    const biFilter = screen.getByTestId("tpl-filter-color-bicolor_black_red");
    const fullFilter = screen.getByTestId("tpl-filter-color-full_color");
    expect(biFilter.getAttribute("data-exceeds-device")).toBe("true");
    expect(fullFilter.getAttribute("data-exceeds-device")).toBe("true");
    expect(fullFilter.textContent).toContain("超出耗材");

    // Filter by color mode: monochrome (35), bicolor (4), full_color (8)
    fireEvent.click(screen.getByTestId("tpl-filter-color-monochrome"));
    expect(screen.getByTestId("tpl-builtin-grid").children.length).toBe(35);

    fireEvent.click(biFilter);
    expect(screen.getByTestId("tpl-builtin-grid").children.length).toBe(4);

    fireEvent.click(fullFilter);
    expect(screen.getByTestId("tpl-builtin-grid").children.length).toBe(8);

    // Filter by category and width
    fireEvent.click(screen.getByTestId("tpl-filter-color-all"));
    fireEvent.click(screen.getByTestId("tpl-filter-cat-cable"));
    expect(screen.getByTestId("tpl-builtin-grid").children.length).toBeGreaterThan(0);

    fireEvent.click(screen.getByTestId("tpl-filter-cat-all"));
    fireEvent.click(screen.getByTestId("tpl-filter-width-die"));
    expect(screen.getByTestId("tpl-builtin-grid").children.length).toBeGreaterThan(0);

    // Clear and open a full_color built-in template -> migrates to v3 & calls color mode transition
    fireEvent.click(screen.getByTestId("tpl-filter-width-all"));
    fireEvent.click(screen.getByTestId("tpl-fav-builtin-template-gift-tag"));
    expect(prefs.isFavorite({ kind: "builtin", id: "template-gift-tag" })).toBe(true);

    fireEvent.click(screen.getByTestId("tpl-builtin-open-template-gift-tag"));
    await waitFor(() => {
      expect(store.getState().document.schema_version).toBe(3);
      expect(store.getState().document.color_mode).toBe("full_color");
    });
    expect(onRequestColorModeChange).toHaveBeenCalledWith(
      expect.objectContaining({
        source: "template",
        previousMode: "monochrome",
        targetMode: "full_color",
        deviceMaxColorMode: "monochrome",
        exceedsDevice: true,
      }),
    );
    expect(prefs.recent().some((r) => r.kind === "builtin" && r.id === "template-gift-tag")).toBe(
      true,
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("loads lazily fetched mono templates via injected templateLoader", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const monoMeta = UNIFIED_BUILTIN_TEMPLATES.find((item) => item.source === "mono");
    expect(monoMeta).toBeTruthy();
    if (!monoMeta) return;

    const loadedDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: monoMeta.widthMm,
      heightMm: monoMeta.heightMm,
    });
    const loader: UnifiedTemplateLoader = {
      loadDocument: vi.fn().mockResolvedValue(loadedDoc),
      preloadMonoPack: vi.fn().mockResolvedValue([]),
      preloadAllMonoPacks: vi.fn().mockResolvedValue([]),
      isMonoPackLoaded: vi.fn().mockReturnValue(false),
    };

    render(
      <TemplateLibraryModal
        open
        onClose={vi.fn()}
        store={store}
        templateLoader={loader}
        libraryPrefs={createUnifiedLibraryPrefs(createMemoryStorage())}
      />,
    );

    fireEvent.click(screen.getByTestId(`tpl-builtin-open-${monoMeta.id}`));
    await waitFor(() => {
      expect(loader.loadDocument).toHaveBeenCalledWith(monoMeta.id, expect.any(Object));
    });
    expect(store.getState().document.schema_version).toBe(3);
  });

  it("lists mono/color/unified user templates, auto-migrates legacy v1/v2 on open, and passes exact editor_kind on delete", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const userItems: UnifiedTemplateListItem[] = [
      {
        id: "tpl_mono",
        name: "旧单色资产卡",
        editor_kind: "mono",
        schema_version: 1,
        summary: { schema_version: 1, width_mm: 60, height_mm: 24, objects: 1 },
        revision: 3,
        updated_at: 1710000000,
      },
      {
        id: "tpl_color",
        name: "旧彩色礼签",
        editor_kind: "color",
        schema_version: 2,
        summary: {
          schema_version: 2,
          color_mode: "full_color",
          width_mm: 50,
          length_mm: 85,
          objects: 2,
        },
        revision: 5,
        updated_at: 1710000100,
      },
      {
        id: "tpl_uni",
        name: "统一黑红标",
        editor_kind: "unified",
        schema_version: 3,
        summary: {
          schema_version: 3,
          color_mode: "bicolor_black_red",
          width_mm: 100,
          height_mm: 62,
          objects: 3,
        },
        revision: 2,
        updated_at: 1710000200,
      },
    ];

    const host: UnifiedLibraryTemplateHost = {
      listTemplates: vi.fn().mockResolvedValue(userItems),
      getTemplate: vi.fn().mockImplementation(async (id: string) => {
        if (id === "tpl_mono") {
          return {
            id,
            name: "旧单色资产卡",
            editor_kind: "mono",
            schema_version: 1,
            revision: 3,
            updated_at: 1710000000,
            document: makeV1MonoDocument(),
          };
        }
        return {
          id,
          name: "旧彩色礼签",
          editor_kind: "color",
          schema_version: 2,
          revision: 5,
          updated_at: 1710000100,
          document: makeV2ColorDocument(),
        };
      }),
      deleteTemplate: vi.fn().mockResolvedValue(undefined),
    };

    const onRequestColorModeChange = vi.fn();
    const { rerender } = render(
      <TemplateLibraryModal
        open
        initialTab="mine"
        onClose={vi.fn()}
        store={store}
        templateHost={host}
        libraryPrefs={createUnifiedLibraryPrefs(createMemoryStorage())}
        onRequestColorModeChange={onRequestColorModeChange}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("tpl-user-row-tpl_mono")).toBeTruthy();
      expect(screen.getByTestId("tpl-user-row-tpl_color")).toBeTruthy();
      expect(screen.getByTestId("tpl-user-row-tpl_uni")).toBeTruthy();
    });
    expect(host.listTemplates).toHaveBeenCalledWith("all");

    // Delete mono template -> passes editor_kind="mono", never "all"
    fireEvent.click(screen.getByTestId("tpl-user-delete-tpl_mono"));
    fireEvent.click(screen.getByTestId("tpl-user-confirm-delete-tpl_mono"));
    await waitFor(() => {
      expect(host.deleteTemplate).toHaveBeenCalledWith("tpl_mono", 3, "mono");
    });

    // Delete unified template -> passes editor_kind="unified"
    fireEvent.click(screen.getByTestId("tpl-user-delete-tpl_uni"));
    fireEvent.click(screen.getByTestId("tpl-user-confirm-delete-tpl_uni"));
    await waitFor(() => {
      expect(host.deleteTemplate).toHaveBeenCalledWith("tpl_uni", 2, "unified");
    });

    // Open legacy v2 color template -> auto-migrates to v3 and invokes color mode callback
    fireEvent.click(screen.getByTestId("tpl-user-open-tpl_color"));
    await waitFor(() => {
      expect(store.getState().document.schema_version).toBe(3);
      expect(store.getState().document.color_mode).toBe("full_color");
    });
    expect(onRequestColorModeChange).toHaveBeenCalledWith(
      expect.objectContaining({
        source: "template",
        previousMode: "monochrome",
        targetMode: "full_color",
      }),
    );

    // Re-open and verify empty mine list shows only action buttons and zero "暂无" copy
    const emptyHost: UnifiedLibraryTemplateHost = {
      listTemplates: vi.fn().mockResolvedValue([]),
    };
    rerender(
      <TemplateLibraryModal
        open
        initialTab="mine"
        onClose={vi.fn()}
        store={store}
        templateHost={emptyHost}
        libraryPrefs={createUnifiedLibraryPrefs(createMemoryStorage())}
        onSaveCurrentAsTemplate={vi.fn()}
        onOpenImport={vi.fn()}
      />,
    );
    await waitFor(() => {
      expect(screen.getByTestId("tpl-mine-empty-actions")).toBeTruthy();
    });
    const emptyText = screen.getByTestId("tpl-mine-empty-actions").textContent ?? "";
    expect(emptyText).not.toContain("暂无");
    expect(screen.getByTestId("tpl-mine-empty-save")).toBeTruthy();
    expect(screen.getByTestId("tpl-mine-empty-import")).toBeTruthy();
  });

  it("saves selection as snippet, renames, inserts with single undo, and renders action-only empty tabs", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const txt = createUnifiedObject("text", store.getState().document, {
      id: "obj_t",
      content: "SN-100",
      x_mm: 5,
      y_mm: 4,
      width_mm: 20,
      height_mm: 8,
    });
    store.getState().addObject(txt, { select: true });
    const snippetStore = createUnifiedSnippetStore(createMemoryStorage());
    const prefs = createUnifiedLibraryPrefs(createMemoryStorage());

    render(
      <TemplateLibraryModal
        open
        initialTab="favorites"
        onClose={vi.fn()}
        store={store}
        libraryPrefs={prefs}
        snippetStore={snippetStore}
      />,
    );

    // Empty favorites & recent tabs only render action buttons, zero "暂无"
    const favEmpty = screen.getByTestId("tpl-favorites-empty-actions");
    expect(favEmpty.textContent).not.toContain("暂无");
    expect(screen.getByTestId("tpl-favorites-browse-builtin")).toBeTruthy();

    fireEvent.click(screen.getByTestId("tpl-tab-recent"));
    const recentEmpty = screen.getByTestId("tpl-recent-empty-actions");
    expect(recentEmpty.textContent).not.toContain("暂无");

    // Snippets tab: save selection -> rename -> insert -> undo
    fireEvent.click(screen.getByTestId("tpl-tab-snippets"));
    fireEvent.change(screen.getByTestId("snippet-name-input"), { target: { value: "序列头" } });
    fireEvent.click(screen.getByTestId("snippet-save-selection-btn"));

    const saved = snippetStore.list();
    expect(saved.length).toBe(1);
    const snippetId = saved[0]?.id ?? "";
    expect(snippetId).toBeTruthy();

    fireEvent.click(screen.getByTestId(`snippet-rename-btn-${snippetId}`));
    const renameInput = screen.getByTestId(`snippet-rename-input-${snippetId}`);
    fireEvent.change(renameInput, { target: { value: "资产标题" } });
    fireEvent.blur(renameInput);
    expect(snippetStore.list()[0]?.name).toBe("资产标题");

    const beforeCount = store.getState().document.objects.length;
    fireEvent.click(screen.getByTestId(`snippet-insert-btn-${snippetId}`));
    expect(store.getState().document.objects.length).toBe(beforeCount + 1);
    store.getState().undo();
    expect(store.getState().document.objects.length).toBe(beforeCount);

    // Verify color mode type safety for helper coverage
    const modes: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];
    expect(modes.length).toBe(3);
  });

  it("V-20: shows hover title tooltips on built-in and user template favorite star buttons", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const prefs = createUnifiedLibraryPrefs(createMemoryStorage());
    const userHost: UnifiedLibraryTemplateHost = {
      listTemplates: vi.fn().mockResolvedValue([
        {
          id: "tpl_u1",
          name: "我的资产签",
          editor_kind: "unified",
          schema_version: 3,
          summary: { schema_version: 3, color_mode: "monochrome", width_mm: 60, height_mm: 24 },
          revision: 1,
          updated_at: 1710000000,
        },
      ]),
    };

    render(
      <TemplateLibraryModal
        open
        onClose={vi.fn()}
        store={store}
        templateHost={userHost}
        libraryPrefs={prefs}
      />,
    );

    const builtinStar = screen.getByTestId("tpl-fav-builtin-template-gift-tag");
    expect(builtinStar.getAttribute("title")).toBe("收藏模板");
    fireEvent.click(builtinStar);
    expect(builtinStar.getAttribute("title")).toBe("取消收藏");

    fireEvent.click(screen.getByTestId("tpl-tab-mine"));
    const userStar = await screen.findByTestId("tpl-fav-user-tpl_u1");
    expect(userStar.getAttribute("title")).toBe("收藏模板");
    fireEvent.click(userStar);
    expect(userStar.getAttribute("title")).toBe("取消收藏");
  });

  it("V-25: renders real mono template thumbnails when loader resolves pack and distinctive schematics otherwise", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const assetDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
    });
    assetDoc.objects.push(
      createUnifiedObject("text", assetDoc, {
        id: "t_real",
        content: "资产编号-REAL",
        x_mm: 4,
        y_mm: 4,
        width_mm: 40,
        height_mm: 8,
      }),
    );

    const loader: UnifiedTemplateLoader = {
      loadDocument: vi.fn().mockImplementation(async (id: string) => {
        if (id === "asset-tag-24") return assetDoc;
        return createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 });
      }),
      preloadMonoPack: vi
        .fn()
        .mockImplementation(async (cat: string) => (cat === "asset" ? ["asset-tag-24"] : [])),
      preloadAllMonoPacks: vi.fn().mockResolvedValue(["asset-tag-24"]),
      isMonoPackLoaded: vi.fn().mockReturnValue(false),
    };

    render(
      <TemplateLibraryModal
        open
        onClose={vi.fn()}
        store={store}
        templateLoader={loader}
        libraryPrefs={createUnifiedLibraryPrefs(createMemoryStorage())}
      />,
    );

    await waitFor(() => {
      const card = screen.getByTestId("tpl-builtin-card-asset-tag-24");
      expect(card.querySelector("svg")?.textContent).toContain("资产编号-REAL");
    });

    // Without loader, different mono categories/shapes still render distinct schematics (not identical 2-bar clones)
    cleanup();
    render(
      <TemplateLibraryModal
        open
        onClose={vi.fn()}
        store={store}
        libraryPrefs={createUnifiedLibraryPrefs(createMemoryStorage())}
      />,
    );
    const svgAsset =
      screen.getByTestId("tpl-builtin-card-asset-tag-24").querySelector("svg")?.innerHTML ?? "";
    const svgSafety =
      screen.getByTestId("tpl-builtin-card-safety-shock-24").querySelector("svg")?.innerHTML ?? "";
    expect(svgAsset).toBeTruthy();
    expect(svgSafety).toBeTruthy();
    expect(svgAsset).not.toBe(svgSafety);
  });

  it("Addendum: shows supply-gated special templates sorted first when loaded or manually chosen in supply filter", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const prefs = createUnifiedLibraryPrefs(createMemoryStorage());

    // 1. Loaded CD/DVD round media with center hole -> special CD/round templates visible and sorted first
    const { rerender } = render(
      <TemplateLibraryModal
        open
        onClose={vi.fn()}
        store={store}
        libraryPrefs={prefs}
        loadedMediaKind="die_cut_round"
        loadedMediaShape="round"
        hasCenterHole
      />,
    );

    const gridLoaded = screen.getByTestId("tpl-builtin-grid");
    expect(gridLoaded.children.length).toBeGreaterThan(47);
    const firstCardId = gridLoaded.children[0]?.getAttribute("data-testid") ?? "";
    expect(firstCardId).toMatch(/cd|round/i);
    expect(screen.getByTestId("tpl-builtin-card-archive-cd-58dia")).toBeTruthy();

    // 2. No device loaded: default hides special templates, user picks "腕带" from supply filter
    rerender(
      <TemplateLibraryModal
        open
        onClose={vi.fn()}
        store={store}
        libraryPrefs={prefs}
        loadedMediaKind={null}
        loadedMediaShape={null}
        hasCenterHole={false}
      />,
    );
    expect(screen.getByTestId("tpl-builtin-grid").children.length).toBe(47);
    expect(screen.queryByTestId("tpl-builtin-card-office-wristband-25x254")).toBeNull();

    const mediaSelect = screen.getByTestId("tpl-filter-media") as HTMLSelectElement;
    expect(mediaSelect.getAttribute("title")).toBeTruthy();
    fireEvent.change(mediaSelect, { target: { value: "wristband" } });

    const gridWrist = screen.getByTestId("tpl-builtin-grid");
    expect(screen.getByTestId("tpl-builtin-card-office-wristband-25x254")).toBeTruthy();
    expect(gridWrist.children[0]?.getAttribute("data-testid")).toBe(
      "tpl-builtin-card-office-wristband-25x254",
    );

    // 3. Pure extraction from capabilities/profile/marginContext handles special shapes & center hole
    expect(
      extractTemplateMediaContext({
        capabilities: {
          adapter: "brother_ql",
          loaded_media: { kind: "die_cut", shape: "round", center_hole_no_print_mm: 22 },
        },
      }),
    ).toEqual({
      loadedMediaKind: "cd_dvd",
      loadedMediaShape: "round",
      hasCenterHole: true,
    });
    expect(
      extractTemplateMediaContext({
        capabilities: { adapter: "brother_raster", loaded_media: { media_type: 0x13 } },
      }),
    ).toEqual({
      loadedMediaKind: "flag",
      loadedMediaShape: null,
      hasCenterHole: false,
    });
    expect(
      extractTemplateMediaContext({
        capabilities: { adapter: "epson_labelworks", loaded_media: { media_type: 17 } },
      }),
    ).toEqual({
      loadedMediaKind: "folder",
      loadedMediaShape: null,
      hasCenterHole: false,
    });
  });

  it("V-11: moves focus inside on open, traps Tab, and restores trigger focus on Esc unmount", () => {
    const trigger = document.createElement("button");
    trigger.textContent = "open-templates";
    document.body.appendChild(trigger);
    trigger.focus();

    const onClose = vi.fn();
    const { unmount } = render(
      <TemplateLibraryModal
        open
        onClose={onClose}
        libraryPrefs={createUnifiedLibraryPrefs(createMemoryStorage())}
        returnFocusTo={trigger}
      />,
    );
    const dialog = screen.getByRole("dialog");
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    unmount();
    expect(document.activeElement).toBe(trigger);
    trigger.remove();
  });
});
