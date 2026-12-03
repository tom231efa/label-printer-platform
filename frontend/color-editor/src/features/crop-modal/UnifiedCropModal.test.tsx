// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";

vi.mock("react-easy-crop", () => ({
  default: (props: {
    image?: string;
    cropShape?: string;
    showGrid?: boolean;
    maxZoom?: number;
    disableAutomaticStylesInjection?: boolean;
    initialCroppedAreaPercentages?: { x: number; y: number; width: number; height: number };
    onCropComplete?: (
      area: { x: number; y: number; width: number; height: number },
      pixels: { x: number; y: number; width: number; height: number },
    ) => void;
  }) => (
    <div
      data-testid="mock-unified-easy-crop"
      data-image-src={props.image ?? ""}
      data-crop-shape={props.cropShape ?? ""}
      data-show-grid={String(Boolean(props.showGrid))}
      data-max-zoom={String(props.maxZoom ?? "")}
      data-disable-style-injection={String(Boolean(props.disableAutomaticStylesInjection))}
      data-has-initial-area={String(Boolean(props.initialCroppedAreaPercentages))}
    >
      <button
        type="button"
        data-testid="mock-unified-trigger-crop"
        onClick={() =>
          props.onCropComplete?.(
            { x: 15, y: 25, width: 50, height: 40 },
            { x: 60, y: 75, width: 200, height: 120 },
          )
        }
      >
        simulate crop
      </button>
    </div>
  ),
}));

import {
  areaPercentToCropRect,
  cropRectToAreaPercent,
  UnifiedCropModal,
  type UnifiedCropTarget,
} from "./index.ts";

afterEach(() => {
  cleanup();
});

function createLoader() {
  return vi.fn(async () => {
    const img = new Image();
    img.src = "data:image/png;base64,iVBORw0KGgo=";
    return img;
  });
}

describe("UnifiedCropModal", () => {
  it("converts percentage areas and normalized crop rects accurately", () => {
    const rect = areaPercentToCropRect({ x: 10, y: 20, width: 60, height: 50 });
    expect(rect).toEqual({ x: 0.1, y: 0.2, w: 0.6, h: 0.5 });
    expect(cropRectToAreaPercent(rect)).toEqual({ x: 10, y: 20, width: 60, height: 50 });
  });

  it("crops a unified image object with undo support and applies round shape for ellipse trim", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 60, heightMm: 30 }),
    );
    const imgObj = createUnifiedObject("image", store.getState().document, {
      asset_id: "asset-u-1",
      natural_width: 400,
      natural_height: 300,
      trim_shape: "ellipse",
    });
    const added = store.getState().addObject(imgObj);
    expect(added.ok).toBe(true);
    const objectId = imgObj.id;
    const loader = createLoader();
    const onClose = vi.fn();

    const target: UnifiedCropTarget = { kind: "object", objectId };
    render(<UnifiedCropModal target={target} store={store} loadImage={loader} onClose={onClose} />);

    await waitFor(() => {
      expect(screen.getByTestId("mock-unified-easy-crop")).toBeTruthy();
    });
    const cropper = screen.getByTestId("mock-unified-easy-crop");
    expect(cropper.getAttribute("data-disable-style-injection")).toBe("true");
    expect(cropper.getAttribute("data-crop-shape")).toBe("round");
    expect(cropper.getAttribute("data-show-grid")).toBe("true");
    expect(cropper.getAttribute("data-max-zoom")).toBe("4");

    // Cancel leaves object untouched
    fireEvent.click(screen.getByTestId("mock-unified-trigger-crop"));
    fireEvent.click(screen.getByTestId("unified-crop-cancel"));
    expect(onClose).toHaveBeenCalledTimes(1);
    const beforeObj = store.getState().document.objects[0];
    expect(beforeObj?.type === "image" && beforeObj.crop_rect).toEqual({ x: 0, y: 0, w: 1, h: 1 });

    // Confirm commits crop_rect and can undo in a single step
    fireEvent.click(screen.getByTestId("mock-unified-trigger-crop"));
    fireEvent.click(screen.getByTestId("unified-crop-confirm"));
    expect(onClose).toHaveBeenCalledTimes(2);
    const afterObj = store.getState().document.objects[0];
    expect(afterObj?.type === "image" && afterObj.crop_rect).toEqual({
      x: 0.15,
      y: 0.25,
      w: 0.5,
      h: 0.4,
    });

    act(() => {
      store.getState().undo();
    });
    const undoneObj = store.getState().document.objects[0];
    expect(undoneObj?.type === "image" && undoneObj.crop_rect).toEqual({ x: 0, y: 0, w: 1, h: 1 });
  });

  it("clears initialCroppedAreaPercentages and switches aspect to original on reset, and prefers inline_original", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const imgObj = createUnifiedObject("image", store.getState().document, {
      asset_id: null,
      inline_source: "data:image/png;base64,cropped",
      inline_original: "data:image/png;base64,original",
      natural_width: 200,
      natural_height: 100,
      crop_rect: { x: 0.2, y: 0.1, w: 0.5, h: 0.6 },
    });
    store.getState().addObject(imgObj);
    const loader = createLoader();
    const onClose = vi.fn();

    render(
      <UnifiedCropModal
        target={{ kind: "object", objectId: imgObj.id }}
        store={store}
        loadImage={loader}
        onClose={onClose}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("mock-unified-easy-crop")).toBeTruthy();
    });
    expect(loader).not.toHaveBeenCalled();
    expect(screen.getByTestId("mock-unified-easy-crop").getAttribute("data-image-src")).toBe(
      "data:image/png;base64,original",
    );
    expect(screen.getByTestId("mock-unified-easy-crop").getAttribute("data-has-initial-area")).toBe(
      "true",
    );

    // Clicking reset clears initialCroppedAreaPercentages, activates "original" aspect, and resets rect.
    fireEvent.click(screen.getByTestId("unified-crop-reset"));
    expect(screen.getByTestId("mock-unified-easy-crop").getAttribute("data-has-initial-area")).toBe(
      "false",
    );
    expect(screen.getByTestId("unified-crop-aspect-original").getAttribute("aria-pressed")).toBe(
      "true",
    );

    fireEvent.click(screen.getByTestId("unified-crop-confirm"));
    const updated = store.getState().document.objects[0];
    expect(updated?.type === "image" && updated.crop_rect).toEqual({ x: 0, y: 0, w: 1, h: 1 });
  });

  it("crops a table cell image and updates table_groups cell crop_rect", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const created = store.getState().addTable({ rows: 1, columns: 2 });
    expect(created.ok).toBe(true);
    const tableId = store.getState().document.table_groups[0]?.id ?? "";
    store.getState().updateTableCell(
      tableId,
      { row: 0, col: 0 },
      {
        kind: "image",
        image: {
          asset_id: "asset-cell-1",
          fit: "contain",
          flip_x: false,
          flip_y: false,
          transparent_bg: false,
          crop_rect: { x: 0, y: 0, w: 1, h: 1 },
        },
      },
    );

    const loader = createLoader();
    const onClose = vi.fn();

    render(
      <UnifiedCropModal
        target={{ kind: "cell", tableId, cell: { row: 0, col: 0 } }}
        store={store}
        loadImage={loader}
        onClose={onClose}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("mock-unified-easy-crop")).toBeTruthy();
    });
    expect(loader).toHaveBeenCalledWith("asset-cell-1", expect.any(AbortSignal));

    fireEvent.click(screen.getByTestId("mock-unified-trigger-crop"));
    fireEvent.click(screen.getByTestId("unified-crop-confirm"));

    expect(onClose).toHaveBeenCalledTimes(1);
    const cell = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell?.image?.crop_rect).toEqual({ x: 0.15, y: 0.25, w: 0.5, h: 0.4 });
  });

  it("disables confirm button and shows error message when image fails to load", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 60, heightMm: 30 }),
    );
    const imgObj = createUnifiedObject("image", store.getState().document, {
      asset_id: "missing-asset",
      natural_width: 100,
      natural_height: 100,
    });
    store.getState().addObject(imgObj);
    const failingLoader = vi.fn(async () => {
      throw new Error("not found");
    });

    render(
      <UnifiedCropModal
        target={{ kind: "object", objectId: imgObj.id }}
        store={store}
        loadImage={failingLoader}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect((screen.getByTestId("unified-crop-confirm") as HTMLButtonElement).disabled).toBe(true);
    });
    expect(screen.queryByTestId("mock-unified-easy-crop")).toBeNull();
  });
});
