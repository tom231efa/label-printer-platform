// @vitest-environment happy-dom
import { act, fireEvent, waitFor } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { mountUnifiedEditor } from "./entry.ts";
import type { UnifiedEditorHostBridge } from "./host/unified-host-types.ts";

const originalGetContext = HTMLCanvasElement.prototype.getContext;

function createMock2dContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const noop = () => {};
  return {
    canvas,
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    miterLimit: 10,
    font: "10px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    globalAlpha: 1,
    globalCompositeOperation: "source-over",
    imageSmoothingEnabled: true,
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    save: noop,
    restore: noop,
    scale: noop,
    rotate: noop,
    translate: noop,
    transform: noop,
    setTransform: noop,
    resetTransform: noop,
    clearRect: noop,
    fillRect: noop,
    strokeRect: noop,
    beginPath: noop,
    closePath: noop,
    moveTo: noop,
    lineTo: noop,
    bezierCurveTo: noop,
    quadraticCurveTo: noop,
    arc: noop,
    arcTo: noop,
    ellipse: noop,
    rect: noop,
    fill: noop,
    stroke: noop,
    clip: noop,
    setLineDash: noop,
    getLineDash: () => [],
    fillText: noop,
    strokeText: noop,
    measureText: (text: string) => ({ width: text.length * 7 }),
    drawImage: noop,
    createPattern: () => ({}),
    createImageData: (w: number, h: number) => ({
      width: w,
      height: h,
      data: new Uint8ClampedArray(w * h * 4),
    }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: Math.max(1, Math.round(w)),
      height: Math.max(1, Math.round(h)),
      data: new Uint8ClampedArray(Math.max(1, Math.round(w)) * Math.max(1, Math.round(h)) * 4),
    }),
    putImageData: noop,
  } as unknown as CanvasRenderingContext2D;
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = function getContextStub(
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    if (contextId === "2d") return createMock2dContext(this);
    return null;
  } as typeof HTMLCanvasElement.prototype.getContext;
});

afterAll(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
});

afterEach(() => {
  document.body.innerHTML = "";
  window.sessionStorage.clear();
  vi.restoreAllMocks();
});

function createUnifiedEntryBridge() {
  const calls: Array<{ method: string; path: string; body: unknown }> = [];
  const bridge: UnifiedEditorHostBridge = {
    async api<T = unknown>(path: string, init?: { method?: string; body?: unknown }) {
      const method = (init?.method ?? "GET").toUpperCase();
      calls.push({ method, path, body: init?.body });
      if (path.startsWith("/api/drafts") && method === "GET") return [] as T;
      if (path.startsWith("/api/templates") && method === "GET") return [] as T;
      if (path === "/api/barcodes" && method === "GET") return { types: [] } as T;
      if (path === "/api/label-types" && method === "GET") return { types: [] } as T;
      if (path.startsWith("/api/drafts/") && method === "PUT") {
        const raw = typeof init?.body === "string" ? JSON.parse(init.body) : init?.body;
        const body = raw as { name: string; snapshot: unknown; revision: number };
        return {
          id: path.slice("/api/drafts/".length).split("?")[0],
          name: body.name,
          snapshot: body.snapshot,
          revision: (body.revision ?? 0) + 1,
          updated_at: 1700005000,
          editor_kind: "unified",
        } as T;
      }
      return null as T;
    },
    async apiBinary() {
      return new Blob([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], { type: "image/png" });
    },
    getPrinters: () => [],
    getDefaultStrategy: () => "fifo",
    toast: vi.fn(),
    onSubmitted: vi.fn(),
    syncPrinters: vi.fn(async () => {}),
    navigateTo: vi.fn(),
  };
  return { bridge, calls };
}

describe("mountUnifiedEditor entry", () => {
  it("mounts the unified editor root, tracks dirty state and preserve, and unmounts idempotently", async () => {
    const container = document.createElement("div");
    document.body.append(container);

    const mock = createUnifiedEntryBridge();
    const instance = mountUnifiedEditor(container, mock.bridge);

    await waitFor(() => {
      expect(container.querySelector('[data-unified-editor-mounted="true"]')).not.toBeNull();
      expect(
        container.querySelector(
          '[data-testid="unified-editor-app"][data-unified-editor-ready="true"]',
        ),
      ).not.toBeNull();
    });

    await act(async () => {
      instance.activate({ startNew: true });
    });
    expect(instance.hasUnsaved()).toBe(false);
    expect(instance.hasPending()).toBe(false);

    const insertTab = container.querySelector('[data-testid="ribbon-tab-insert"]');
    expect(insertTab).not.toBeNull();
    if (insertTab) fireEvent.click(insertTab);
    const addTextBtn = await waitFor(() => {
      const el = container.querySelector('[data-testid="ribbon-insert-text"]');
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });
    fireEvent.click(addTextBtn);

    await waitFor(() => {
      expect(instance.hasUnsaved()).toBe(true);
    });

    await act(async () => {
      await instance.preserve();
    });
    expect(
      mock.calls.some((c) => c.method === "PUT" && c.path.includes("editor_kind=unified")),
    ).toBe(true);

    instance.refreshPrinters();
    instance.printersSynced();
    instance.deactivate();
    instance.disconnect();

    act(() => {
      instance.unmount();
      instance.unmount();
    });
    expect(container.querySelector('[data-unified-editor-mounted="true"]')).toBeNull();
  });
});
