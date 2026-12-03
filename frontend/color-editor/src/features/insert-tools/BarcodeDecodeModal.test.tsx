// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BarcodeDecodeResponse } from "../../host/unified-host-types.ts";
import { createDefaultUnifiedDocument, validateUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  BarcodeDecodeModal,
  normalizeBarcodeDecodeResults,
  normalizeDecodedSymbology,
} from "./index.ts";

const SAMPLE_CATALOG = [
  { id: "CODE_128", name: "Code 128", two_dimensional: false },
  { id: "GS1_128", name: "GS1-128", two_dimensional: false },
  { id: "EAN_13", name: "EAN-13", two_dimensional: false },
  { id: "QR_CODE", name: "QR Code", two_dimensional: true },
  {
    id: "GS1_DATABAR_OMNIDIRECTIONAL",
    name: "GS1 DataBar Omnidirectional",
    two_dimensional: false,
  },
  { id: "GS1_DATABAR_EXPANDED", name: "GS1 DataBar Expanded", two_dimensional: false },
  { id: "RMQR_CODE", name: "rMQR Code", two_dimensional: true },
] as const;

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function makePngFile(name = "barcode.png", bytes = new Uint8Array([137, 80, 78, 71])): File {
  return new File([bytes], name, { type: "image/png" });
}

describe("barcode decode helpers", () => {
  it("maps rxing format ids to supported catalog symbologies and normalizes GS1 separators", () => {
    expect(normalizeDecodedSymbology("RSS_14", SAMPLE_CATALOG)).toEqual({
      symbology: "GS1_DATABAR_OMNIDIRECTIONAL",
      supported: true,
      originalSymbology: "RSS_14",
    });
    expect(normalizeDecodedSymbology("RSS_EXPANDED", SAMPLE_CATALOG)).toEqual({
      symbology: "GS1_DATABAR_EXPANDED",
      supported: true,
      originalSymbology: "RSS_EXPANDED",
    });
    expect(normalizeDecodedSymbology("RECTANGULAR_MICRO_QR_CODE", SAMPLE_CATALOG)).toEqual({
      symbology: "RMQR_CODE",
      supported: true,
      originalSymbology: "RECTANGULAR_MICRO_QR_CODE",
    });
    expect(normalizeDecodedSymbology("UNKNOWN_FORMAT", SAMPLE_CATALOG)).toEqual({
      symbology: "CODE_128",
      supported: false,
      originalSymbology: "UNKNOWN_FORMAT",
    });

    const normalized = normalizeBarcodeDecodeResults(
      {
        results: [
          { symbology: "GS1_128", text: "0112345678901231\u001d10ABC" },
          { symbology: "QR_CODE", text: "https://example.invalid/a" },
        ],
      },
      SAMPLE_CATALOG,
    );
    expect(normalized).toHaveLength(2);
    expect(normalized[0]?.symbology).toBe("GS1_128");
    expect(normalized[0]?.content).toBe("0112345678901231<GS>10ABC");
    expect(normalized[1]?.symbology).toBe("QR_CODE");
    expect(normalized[1]?.content).toBe("https://example.invalid/a");
  });
});

describe("BarcodeDecodeModal", () => {
  it("decodes a picked image file and inserts a valid barcode object into the store", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const decodeBarcode = vi.fn(
      async (): Promise<BarcodeDecodeResponse> => ({
        results: [{ symbology: "EAN_13", text: "6901234567892" }],
        warnings: [],
      }),
    );
    const onClose = vi.fn();
    const onNotify = vi.fn();

    render(
      <BarcodeDecodeModal
        open
        store={store}
        decodeBarcode={decodeBarcode}
        barcodeTypes={SAMPLE_CATALOG}
        onClose={onClose}
        onNotify={onNotify}
      />,
    );

    const input = screen.getByTestId("barcode-decode-file-input") as HTMLInputElement;
    fireEvent.change(input, { target: { files: [makePngFile()] } });

    await waitFor(() => {
      expect(decodeBarcode).toHaveBeenCalledTimes(1);
      expect(screen.getByTestId("barcode-decode-result-0")).toBeTruthy();
    });

    expect((screen.getByTestId("barcode-decode-symbology") as HTMLSelectElement).value).toBe(
      "EAN_13",
    );
    expect((screen.getByTestId("barcode-decode-content") as HTMLInputElement).value).toBe(
      "6901234567892",
    );

    fireEvent.click(screen.getByTestId("barcode-decode-insert-btn"));

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onNotify).toHaveBeenCalledTimes(1);
    const objects = store.getState().document.objects;
    expect(objects).toHaveLength(1);
    const added = objects[0];
    expect(added?.type).toBe("barcode");
    if (added?.type === "barcode") {
      expect(added.symbology).toBe("EAN_13");
      expect(added.content).toBe("6901234567892");
    }
    expect(store.getState().selectedIds).toEqual([added?.id]);
    expect(validateUnifiedDocument(store.getState().document).valid).toBe(true);
  });

  it("decodes a pasted image, lets the user pick among multiple results, and inserts QR_CODE", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const decodeBarcode = vi.fn(
      async (): Promise<BarcodeDecodeResponse> => ({
        results: [
          { symbology: "CODE_128", text: "FIRST-01" },
          { symbology: "QR_CODE", text: "SECOND-QR" },
        ],
      }),
    );
    const onClose = vi.fn();

    render(
      <BarcodeDecodeModal
        open
        store={store}
        decodeBarcode={decodeBarcode}
        barcodeTypes={SAMPLE_CATALOG}
        onClose={onClose}
      />,
    );

    const file = makePngFile("pasted.png");
    const pasteEvent = new Event("paste", { bubbles: true, cancelable: true }) as ClipboardEvent;
    Object.defineProperty(pasteEvent, "clipboardData", {
      value: {
        items: [
          {
            kind: "file",
            type: "image/png",
            getAsFile: () => file,
          },
        ],
        files: [file],
      },
    });
    window.dispatchEvent(pasteEvent);

    await waitFor(() => {
      expect(screen.getByTestId("barcode-decode-result-1")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("barcode-decode-result-1"));
    expect((screen.getByTestId("barcode-decode-content") as HTMLInputElement).value).toBe(
      "SECOND-QR",
    );

    fireEvent.click(screen.getByTestId("barcode-decode-insert-btn"));

    const added = store.getState().document.objects[0];
    expect(added?.type).toBe("barcode");
    if (added?.type === "barcode") {
      expect(added.symbology).toBe("QR_CODE");
      expect(added.content).toBe("SECOND-QR");
    }
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("supports decoding the currently selected canvas image object", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const imgObj = createUnifiedObject("image", store.getState().document, {
      asset_id: "asset-bc-1",
      natural_width: 200,
      natural_height: 80,
    });
    store.getState().addObject(imgObj, { select: true });

    const loadImageBlob = vi.fn(
      async () => new Blob([new Uint8Array([1, 2, 3, 4])], { type: "image/png" }),
    );
    const decodeBarcode = vi.fn(
      async (): Promise<BarcodeDecodeResponse> => ({
        results: [{ symbology: "CODE_128", text: "ASSET-CODE" }],
      }),
    );

    render(
      <BarcodeDecodeModal
        open
        store={store}
        decodeBarcode={decodeBarcode}
        loadImageBlob={loadImageBlob}
        barcodeTypes={SAMPLE_CATALOG}
        selectedIds={[imgObj.id]}
        onClose={vi.fn()}
      />,
    );

    const btn = screen.getByTestId("barcode-decode-selected-btn");
    fireEvent.click(btn);

    await waitFor(() => {
      expect(loadImageBlob).toHaveBeenCalledWith("asset-bc-1", expect.any(AbortSignal));
      expect(decodeBarcode).toHaveBeenCalledTimes(1);
      expect(screen.getByTestId("barcode-decode-result-0")).toBeTruthy();
    });
  });

  it("shows empty notice with backend warnings and blocks insert when nothing is decoded", async () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const decodeBarcode = vi.fn(
      async (): Promise<BarcodeDecodeResponse> => ({
        results: [],
        warnings: ["图像模糊"],
      }),
    );

    render(
      <BarcodeDecodeModal
        open
        store={store}
        decodeBarcode={decodeBarcode}
        barcodeTypes={SAMPLE_CATALOG}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByTestId("barcode-decode-file-input") as HTMLInputElement;
    fireEvent.change(input, { target: { files: [makePngFile()] } });

    await waitFor(() => {
      expect(screen.getByTestId("barcode-decode-empty")).toBeTruthy();
    });
    expect(screen.getByTestId("barcode-decode-warnings").textContent).toContain("图像模糊");
    expect((screen.getByTestId("barcode-decode-insert-btn") as HTMLButtonElement).disabled).toBe(
      true,
    );
  });

  it("translates store object-limit error when inserting into a full document", async () => {
    const doc = createDefaultUnifiedDocument();
    for (let i = 0; i < 200; i += 1) {
      doc.objects.push(
        createUnifiedObject("shape", doc, { id: `s_${String(i)}` }, { stagger: false }),
      );
    }
    const store = createUnifiedEditorStore(doc);
    const decodeBarcode = vi.fn(
      async (): Promise<BarcodeDecodeResponse> => ({
        results: [{ symbology: "CODE_128", text: "FULL-DOC" }],
      }),
    );
    const onError = vi.fn();

    render(
      <BarcodeDecodeModal
        open
        store={store}
        decodeBarcode={decodeBarcode}
        barcodeTypes={SAMPLE_CATALOG}
        onClose={vi.fn()}
        onError={onError}
      />,
    );

    fireEvent.change(screen.getByTestId("barcode-decode-file-input"), {
      target: { files: [makePngFile()] },
    });
    await waitFor(() => {
      expect(screen.getByTestId("barcode-decode-result-0")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("barcode-decode-insert-btn"));
    expect(onError).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("barcode-decode-error").textContent).toBeTruthy();
  });

  it("handles inline selected image, unsupported symbology fallback, file validation, and Escape close", async () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const inlineImg = createUnifiedObject("image", store.getState().document, {
      asset_id: null,
      inline_source: "data:image/png;base64,iVBORw0KGgo=",
      natural_width: 120,
      natural_height: 60,
    });
    store.getState().addObject(inlineImg, { select: true });

    const decodeBarcode = vi.fn(
      async (): Promise<BarcodeDecodeResponse> => ({
        results: [{ symbology: "CUSTOM_UNKNOWN_CODE", text: "FALLBACK-99" }],
      }),
    );
    const onClose = vi.fn();

    render(
      <BarcodeDecodeModal
        open
        store={store}
        decodeBarcode={decodeBarcode}
        barcodeTypes={SAMPLE_CATALOG}
        selectedIds={[inlineImg.id]}
        onClose={onClose}
      />,
    );

    // Non-image file rejected locally without calling API
    const txtFile = new File(["hello"], "note.txt", { type: "text/plain" });
    fireEvent.change(screen.getByTestId("barcode-decode-file-input"), {
      target: { files: [txtFile] },
    });
    expect(screen.getByTestId("barcode-decode-error").textContent).toBeTruthy();
    expect(decodeBarcode).not.toHaveBeenCalled();

    // Decode inline selected image -> shows fallback note for unknown symbology
    fireEvent.click(screen.getByTestId("barcode-decode-selected-btn"));
    await waitFor(() => {
      expect(decodeBarcode).toHaveBeenCalledWith("iVBORw0KGgo=", {
        signal: expect.any(AbortSignal),
      });
      expect(screen.getByTestId("barcode-decode-fallback-note")).toBeTruthy();
    });
    expect((screen.getByTestId("barcode-decode-symbology") as HTMLSelectElement).value).toBe(
      "CODE_128",
    );

    // Escape closes modal
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
