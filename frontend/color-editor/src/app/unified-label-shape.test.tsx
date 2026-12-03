// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createCustomFontRegistry, createMemoryFontStorage } from "../features/fonts/index.ts";
import {
  createUnifiedHostEventBus,
  type PrinterPrintCapabilities,
  type PrinterSummary,
  type StorageLike,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument, type LabelShape } from "../model/index.ts";
import type { PrintModeProfile } from "../shared-mono/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../store/index.ts";
import { UnifiedEditorApp } from "./UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./unified-host-controller.ts";
import {
  collectUnifiedLabelShapeExternalIssues,
  collectUnifiedSpecialSupplyIssues,
  resolveUnifiedCanvasShape,
} from "./unified-label-shape.ts";

interface CapturedStageShapeProps {
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly mediaShape?: "rect" | "round";
  readonly centerHoleNoPrintMm?: number | null;
}

const capturedStageProps: { current: CapturedStageShapeProps | null } = { current: null };

vi.mock("../canvas/UnifiedStageCanvas.tsx", () => ({
  UnifiedStageCanvas: (props: CapturedStageShapeProps) => {
    capturedStageProps.current = {
      labelShape: props.labelShape,
      uprightBitmap: props.uprightBitmap,
      mediaShape: props.mediaShape,
      centerHoleNoPrintMm: props.centerHoleNoPrintMm,
    };
    return (
      <div
        data-testid="mock-unified-stage-canvas"
        data-media-shape={props.mediaShape ?? ""}
        data-center-hole={String(props.centerHoleNoPrintMm ?? "")}
        data-label-shape-kind={props.labelShape?.kind ?? ""}
      />
    );
  },
}));

afterEach(() => {
  capturedStageProps.current = null;
  cleanup();
});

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

describe("unified-label-shape helpers", () => {
  it("resolves device profile shape over saved document shape and falls back offline", () => {
    const docRound = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 58,
      heightMm: 58,
      labelShape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });

    // Offline -> falls back to doc.canvas.label_shape
    const offline = resolveUnifiedCanvasShape({ profile: null, document: docRound });
    expect(offline).toEqual({
      labelShape: { kind: "round", center_hole: { diameter_mm: 22 } },
      source: "document",
      mediaShape: "round",
      centerHoleNoPrintMm: 22,
      uprightBitmap: false,
    });

    // Live device rectangular profile overrides saved document round shape
    const rectProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 696,
      media_shape: "rectangular",
    } as unknown as PrintModeProfile;
    const live = resolveUnifiedCanvasShape({ profile: rectProfile, document: docRound });
    expect(live).toEqual({
      labelShape: { kind: "rectangular" },
      source: "device",
      mediaShape: "rect",
      centerHoleNoPrintMm: null,
      uprightBitmap: false,
    });
  });

  it("emits S-26 manual scissor cut and transfer mirror hints and clears mirror hint when mirror_output is enabled", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });

    // Brother PT heat-shrink / fabric: default_settings.special_tape_no_cut = true
    const ptTubeCaps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      default_settings: { special_tape_no_cut: true },
      modes: [],
    } as unknown as PrinterPrintCapabilities;
    const ptIssues = collectUnifiedSpecialSupplyIssues({ document: doc, capabilities: ptTubeCaps });
    expect(ptIssues.map((i) => (typeof i === "string" ? i : i.code))).toEqual([
      "supply_manual_cut",
    ]);
    expect(ptIssues.every((i) => typeof i !== "string" && i.severity === "info")).toBe(true);
    expect(typeof ptIssues[0] !== "string" && ptIssues[0]?.message).toBe("此耗材需剪刀裁切");

    // Epson iron-on transfer: material_constraints.full_cut_allowed = false + recommendations.settings.mirror = true
    const epsonTransferCaps = {
      adapter: "epson_labelworks",
      model: "LW-Z5000",
      native: true,
      material_constraints: { full_cut_allowed: false },
      recommendations: { settings: { mirror: true } },
      modes: [],
    } as unknown as PrinterPrintCapabilities;
    const transferIssues = collectUnifiedSpecialSupplyIssues({
      document: doc,
      capabilities: epsonTransferCaps,
    });
    expect(transferIssues.map((i) => (typeof i === "string" ? i : i.code))).toEqual([
      "supply_manual_cut",
      "supply_mirror_transfer",
    ]);
    expect(transferIssues.every((i) => typeof i !== "string" && i.severity === "info")).toBe(true);
    expect(typeof transferIssues[1] !== "string" && transferIssues[1]?.message).toBe(
      "转印耗材需开启镜像",
    );

    // Enabling mirror_output clears supply_mirror_transfer
    const mirroredDoc = { ...doc, mirror_output: true };
    expect(
      collectUnifiedSpecialSupplyIssues({
        document: mirroredDoc,
        capabilities: epsonTransferCaps,
      }).map((i) => (typeof i === "string" ? i : i.code)),
    ).toEqual(["supply_manual_cut"]);

    // F8-3 (S-26): mirror recommendation relies strictly on backend recommendations.settings.mirror,
    // not nonexistent loaded_media.kind / loaded_media.name / media_type_name fields.
    const bogusLoadedMediaCaps = {
      adapter: "epson_labelworks",
      model: "LW-Z5000",
      native: true,
      loaded_media: {
        kind: "iron_on",
        name: "转印烫印带",
        media_type_name: "transfer",
      },
      modes: [],
    } as unknown as PrinterPrintCapabilities;
    expect(
      collectUnifiedSpecialSupplyIssues({
        document: doc,
        capabilities: bogusLoadedMediaCaps,
      }),
    ).toEqual([]);
  });

  it("collects shape-aware external issues for live 58dia supply", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 58,
      heightMm: 58,
      marginPreset: "none",
    });
    doc.objects.push(
      createUnifiedObject("text", doc, { x_mm: 2, y_mm: 2, width_mm: 10, height_mm: 6 }),
      createUnifiedObject("text", doc, { x_mm: 24, y_mm: 26, width_mm: 10, height_mm: 6 }),
    );
    const canvasShape = resolveUnifiedCanvasShape({
      profile: {
        id: "standard",
        head_dpi: 300,
        feed_dpi: 300,
        printable_height_points: 618,
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      } as unknown as PrintModeProfile,
      document: doc,
    });
    const issues = collectUnifiedLabelShapeExternalIssues({
      document: doc,
      canvasShape,
      capabilities: null,
    });
    expect(issues.map((i) => (typeof i === "string" ? i : i.code))).toEqual([
      "shape_outline_overflow",
      "center_hole_overflow",
    ]);
  });

  it("lets TD/RJ and FBPL die-cut profiles inherit user-selected document label_shape and emit shape overflow warnings (F6-3)", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 50, heightMm: 50, marginPreset: "none" });
    doc.canvas.label_shape = { kind: "round" };
    doc.objects.push(
      createUnifiedObject("text", doc, {
        content: "Corner",
        x_mm: 1,
        y_mm: 1,
        width_mm: 10,
        height_mm: 6,
      }),
    );
    const canvasShape = resolveUnifiedCanvasShape({
      profile: {
        adapter: "brother_tdrj",
        media_shape: "rectangular",
        label_length_mm: 50,
      } as unknown as PrintModeProfile,
      document: doc,
    });
    expect(canvasShape.source).toBe("document");
    expect(canvasShape.labelShape).toEqual({ kind: "round" });
    expect(canvasShape.mediaShape).toBe("round");

    const issues = collectUnifiedLabelShapeExternalIssues({
      document: doc,
      canvasShape,
      capabilities: null,
    });
    expect(issues.map((i) => (typeof i === "string" ? i : i.code))).toContain(
      "shape_outline_overflow",
    );
  });
});

describe("UnifiedEditorApp S-01 & S-26 wiring", () => {
  it("passes QL 58dia labelShape, mediaShape='round', centerHoleNoPrintMm=22 to UnifiedStageCanvas and surfaces overflow + center-hole warnings", async () => {
    const printers: readonly PrinterSummary[] = [
      {
        id: "ql-cd",
        name: "QL-820NWB",
        adapter: "brother_ql",
        enabled: true,
        status: "ready",
        color_capability: "monochrome_1bit",
        media_width_mm: 58,
      },
    ];
    const eventBus = createUnifiedHostEventBus();
    const bridge: UnifiedEditorHostBridge = {
      api: async <T = unknown>(path: string): Promise<T> => {
        if (path.startsWith("/api/printers/ql-cd/print-capabilities")) {
          return {
            adapter: "brother_ql",
            model: "QL-820NWB",
            native: true,
            color_capability: "monochrome_1bit",
            default_settings: { mode: "standard" },
            modes: [
              {
                id: "standard",
                label: "标准",
                head_dpi: 300,
                feed_dpi: 300,
                printable_height_points: 618,
                min_length_dots: 618,
                max_length_dots: 618,
                fixed_length: true,
                tape_width_mm: 58,
                media_kind: "die_cut",
                media_shape: "round",
                center_hole_no_print_mm: 22,
                label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
              },
            ],
            loaded_media: { width_mm: 58, length_mm: 58, kind: "die_cut", matched_code: "58dia" },
            fields: {},
          } as T;
        }
        if (path.startsWith("/api/printers/ql-cd/media")) {
          return {
            supported: true,
            width_mm: 58,
            length_mm: 58,
            kind: "die_cut",
            matched_code: "58dia",
          } as T;
        }
        if (path.startsWith("/api/printers")) return { items: printers } as T;
        if (path.startsWith("/api/barcodes")) return { items: [], unsupported_official: [] } as T;
        if (path.startsWith("/api/editor/symbols")) return { categories: [], items: [] } as T;
        if (path.startsWith("/api/editor/label-styles")) return { items: [] } as T;
        if (path.startsWith("/api/editor/templates")) return { items: [] } as T;
        if (path.startsWith("/api/editor/drafts")) return { items: [] } as T;
        return {} as T;
      },
      apiBinary: async () => new Blob(),
      getPrinters: () => [...printers],
      getDefaultStrategy: () => "least_loaded",
      toast: () => {},
      onSubmitted: vi.fn(),
      syncPrinters: async () => {},
      navigateTo: () => {},
      eventBus,
      staticAssetBasePath: "",
      fetchStaticText: async () => JSON.stringify({ items: [] }),
    };

    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 52.32,
        heightMm: 52.32,
        dpi: 300,
        marginPreset: "none",
      }),
    );
    const controller = createUnifiedHostController(bridge, store, {
      storage: createMemoryStorage(),
    });
    const fontRegistry = createCustomFontRegistry({ storage: createMemoryFontStorage() });

    render(<UnifiedEditorApp store={store} controller={controller} fontRegistry={fontRegistry} />);
    await act(async () => {
      await controller.activate({ printerId: "ql-cd" });
    });

    await waitFor(() => {
      expect(capturedStageProps.current?.mediaShape).toBe("round");
      expect(capturedStageProps.current?.centerHoleNoPrintMm).toBe(22);
      expect(capturedStageProps.current?.labelShape).toEqual({
        kind: "round",
        center_hole: { diameter_mm: 22 },
      });
    });

    // Place one text in top-left corner dead zone and one text over the 22mm center hole
    act(() => {
      store.getState().addObject(
        createUnifiedObject("text", store.getState().document, {
          id: "txt_corner",
          x_mm: 1,
          y_mm: 1,
          width_mm: 10,
          height_mm: 6,
        }),
      );
      store.getState().addObject(
        createUnifiedObject("text", store.getState().document, {
          id: "txt_hole",
          x_mm: 22,
          y_mm: 24,
          width_mm: 10,
          height_mm: 6,
        }),
      );
    });

    const trigger = await screen.findByTestId("status-bar-issues-trigger");
    fireEvent.click(trigger);
    await waitFor(() => {
      const drawer = screen.getByTestId("status-bar-issues-drawer");
      expect(drawer.textContent).toContain("对象超出标签轮廓");
      expect(drawer.textContent).toContain("对象压在中心孔上");
    });

    controller.dispose();
  });
});
