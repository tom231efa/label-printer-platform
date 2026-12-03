// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, validateUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  type CapturedScreenFrame,
  captureScreenFrame,
  isScreenCaptureSupported,
  ScreenCaptureModal,
} from "./index.ts";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function makeCapturedFrame(width = 640, height = 360): CapturedScreenFrame {
  const revoke = vi.fn();
  return {
    blob: new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    previewUrl: "data:image/png;base64,iVBORw0KGgo=",
    revoke,
    width,
    height,
  };
}

describe("screen capture helpers", () => {
  it("reports support only in secure context with mediaDevices.getDisplayMedia", () => {
    const getDisplayMedia = vi.fn();
    expect(
      isScreenCaptureSupported({ mediaDevices: { getDisplayMedia } }, { isSecureContext: true }),
    ).toBe(true);
    expect(
      isScreenCaptureSupported({ mediaDevices: { getDisplayMedia } }, { isSecureContext: false }),
    ).toBe(false);
    expect(isScreenCaptureSupported({ mediaDevices: {} }, { isSecureContext: true })).toBe(false);
    expect(isScreenCaptureSupported({}, { isSecureContext: true })).toBe(false);
    expect(isScreenCaptureSupported(null, { isSecureContext: true })).toBe(false);
    expect(isScreenCaptureSupported({ mediaDevices: { getDisplayMedia } }, null)).toBe(false);
  });

  it("returns null silently when user cancels browser screen picker", async () => {
    for (const name of ["AbortError", "NotAllowedError", "NotFoundError"]) {
      const err = new Error("cancelled");
      err.name = name;
      const nav = {
        mediaDevices: {
          getDisplayMedia: vi.fn(async () => {
            throw err;
          }),
        },
      };
      const result = await captureScreenFrame({
        nav,
        win: { isSecureContext: true },
      });
      expect(result).toBeNull();
    }
  });

  it("always stops stream tracks even when reading video frame fails", async () => {
    const stopTrack = vi.fn();
    const fakeStream = {
      getTracks: () => [{ stop: stopTrack }],
    } as unknown as MediaStream;
    const nav = {
      mediaDevices: {
        getDisplayMedia: vi.fn(async () => fakeStream),
      },
    };
    const origCreate = document.createElement.bind(document);
    vi.spyOn(document, "createElement").mockImplementation(((tag: string) => {
      if (tag === "video") {
        const video = origCreate("video");
        Object.defineProperty(video, "srcObject", {
          set() {
            queueMicrotask(() => {
              video.onerror?.(new Event("error"));
            });
          },
          configurable: true,
        });
        return video;
      }
      return origCreate(tag);
    }) as typeof document.createElement);

    await expect(captureScreenFrame({ nav, win: { isSecureContext: true } })).rejects.toThrow();
    expect(stopTrack).toHaveBeenCalledTimes(1);
  });
});

describe("ScreenCaptureModal", () => {
  it("captures a screen frame, uploads it, inserts an image object, and hands off to UnifiedCropModal", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const frame = makeCapturedFrame(800, 450);
    const captureFrame = vi.fn(async () => frame);
    const onUploadImage = vi.fn(async () => ({
      assetId: "asset-shot-1",
      naturalWidth: 800,
      naturalHeight: 450,
    }));
    const onOpenCropForObject = vi.fn();
    const onClose = vi.fn();

    render(
      <ScreenCaptureModal
        open
        store={store}
        isSupported
        captureFrame={captureFrame}
        onUploadImage={onUploadImage}
        onOpenCropForObject={onOpenCropForObject}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByTestId("screen-capture-start-btn"));

    await waitFor(() => {
      expect(screen.getByTestId("screen-capture-preview")).toBeTruthy();
    });
    expect(screen.getByTestId("screen-capture-size").textContent).toContain("800 × 450");

    fireEvent.click(screen.getByTestId("screen-capture-crop-insert-btn"));

    await waitFor(() => {
      expect(onUploadImage).toHaveBeenCalledTimes(1);
      expect(onOpenCropForObject).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });

    const objects = store.getState().document.objects;
    expect(objects).toHaveLength(1);
    const added = objects[0];
    expect(added?.type).toBe("image");
    if (added?.type === "image") {
      expect(added.asset_id).toBe("asset-shot-1");
      expect(added.natural_width).toBe(800);
      expect(added.natural_height).toBe(450);
    }
    expect(onOpenCropForObject).toHaveBeenCalledWith(added?.id);
    expect(validateUnifiedDocument(store.getState().document).valid).toBe(true);
  });

  it("supports direct insert without opening crop modal", async () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const frame = makeCapturedFrame(320, 200);
    const onUploadImage = vi.fn(async () => ({
      assetId: "asset-shot-2",
      naturalWidth: 320,
      naturalHeight: 200,
    }));
    const onOpenCropForObject = vi.fn();
    const onClose = vi.fn();
    const onNotify = vi.fn();

    render(
      <ScreenCaptureModal
        open
        store={store}
        isSupported
        captureFrame={vi.fn(async () => frame)}
        onUploadImage={onUploadImage}
        onOpenCropForObject={onOpenCropForObject}
        onClose={onClose}
        onNotify={onNotify}
      />,
    );

    fireEvent.click(screen.getByTestId("screen-capture-start-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("screen-capture-preview")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("screen-capture-direct-insert-btn"));
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
    expect(onOpenCropForObject).not.toHaveBeenCalled();
    expect(onNotify).toHaveBeenCalledTimes(1);
    expect(store.getState().document.objects).toHaveLength(1);
  });

  it("shows unsupported notice and disables capture button when screen capture is unavailable", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    render(
      <ScreenCaptureModal
        open
        store={store}
        isSupported={false}
        onUploadImage={vi.fn()}
        onOpenCropForObject={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId("screen-capture-unsupported")).toBeTruthy();
    expect((screen.getByTestId("screen-capture-start-btn") as HTMLButtonElement).disabled).toBe(
      true,
    );
  });

  it("blocks upload when document already reached 200-object limit", async () => {
    const doc = createDefaultUnifiedDocument();
    for (let i = 0; i < 200; i += 1) {
      doc.objects.push(
        createUnifiedObject("shape", doc, { id: `full_${String(i)}` }, { stagger: false }),
      );
    }
    const store = createUnifiedEditorStore(doc);
    const onUploadImage = vi.fn();
    const onError = vi.fn();

    render(
      <ScreenCaptureModal
        open
        store={store}
        isSupported
        captureFrame={vi.fn(async () => makeCapturedFrame())}
        onUploadImage={onUploadImage}
        onOpenCropForObject={vi.fn()}
        onClose={vi.fn()}
        onError={onError}
      />,
    );

    fireEvent.click(screen.getByTestId("screen-capture-start-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("screen-capture-preview")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("screen-capture-crop-insert-btn"));
    expect(onUploadImage).not.toHaveBeenCalled();
    expect(onError).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("screen-capture-error").textContent).toBeTruthy();
  });
});
