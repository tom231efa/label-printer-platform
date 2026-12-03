// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  createDefaultUnifiedDocument,
  UNIFIED_MAX_OBJECT_COUNT,
  UNIFIED_MAX_TEXT_CONTENT_LENGTH,
} from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  classifyUnifiedPastePayload,
  EDITOR_CLIPBOARD_MIME,
  normalizePastedText,
} from "./clipboard-paste.ts";
import { UnifiedRibbon } from "./UnifiedRibbon.tsx";

afterEach(() => {
  cleanup();
});

function createMockClipboardData(opts: {
  map?: Record<string, string>;
  items?: Array<{ kind: string; type: string; getAsFile?: () => File | null }>;
  files?: File[];
}) {
  const store = new Map<string, string>(Object.entries(opts.map ?? {}));
  return {
    getData: (mime: string) => store.get(mime) ?? "",
    setData: (mime: string, value: string) => {
      store.set(mime, value);
    },
    items: opts.items ?? [],
    files: opts.files ?? [],
    _store: store,
  };
}

function dispatchClipboardEvent(
  target: EventTarget,
  type: "copy" | "cut" | "paste",
  clipboardData: ReturnType<typeof createMockClipboardData>,
): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", { value: clipboardData });
  act(() => {
    target.dispatchEvent(event);
  });
  return event;
}

describe("Unified external clipboard integration (P-07)", () => {
  it("does not swallow Ctrl+V/Ctrl+C/Ctrl+X keydown so native clipboard events fire", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    act(() => {
      const added = store.getState().createAndAddObject("text", { content: "A" });
      if (added.ok) store.getState().setSelectedIds([added.value.id]);
    });

    render(<UnifiedRibbon store={store} />);

    for (const key of ["c", "x", "v"]) {
      const evt = new KeyboardEvent("keydown", {
        key,
        ctrlKey: true,
        bubbles: true,
        cancelable: true,
      });
      act(() => {
        window.dispatchEvent(evt);
      });
      expect(evt.defaultPrevented, `Ctrl+${key} must not call preventDefault on keydown`).toBe(
        false,
      );
    }
  });

  it("pastes external plain text as a new selected text object with normalized line endings", () => {
    const newObjectDefaultsResolver = vi.fn(() => ({ font_size_mm: 5, bold: true }));
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument(), {
      newObjectDefaultsResolver,
    });
    const onNotify = vi.fn();

    render(<UnifiedRibbon store={store} onNotify={onNotify} />);

    const data = createMockClipboardData({
      map: { "text/plain": "Line 1\r\nLine 2\rLine 3" },
    });
    const pasteEvt = dispatchClipboardEvent(document.body, "paste", data);

    expect(pasteEvt.defaultPrevented).toBe(true);
    const objects = store.getState().document.objects;
    expect(objects).toHaveLength(1);
    const created = objects[0];
    expect(created?.type).toBe("text");
    if (created?.type === "text") {
      expect(created.content).toBe("Line 1\nLine 2\nLine 3");
      expect(created.font_size_mm).toBe(5);
      expect(created.bold).toBe(true);
      expect(store.getState().selectedIds).toEqual([created.id]);
    }
    expect(newObjectDefaultsResolver).toHaveBeenCalledWith({
      type: "text",
      colorMode: "monochrome",
      shapeKind: undefined,
    });
    expect(onNotify).toHaveBeenCalledWith(t("uRibbon.clipboard.textPasted"));
  });

  it("pastes external screenshot image via onUploadImage (taking precedence over text/plain)", async () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onNotify = vi.fn();
    const onUploadImage = vi.fn(async () => ({
      assetId: "asset_pasted_1",
      naturalWidth: 400,
      naturalHeight: 200,
    }));

    render(<UnifiedRibbon store={store} actions={{ onUploadImage }} onNotify={onNotify} />);

    const pngFile = new File(["fake-png"], "screenshot.png", { type: "image/png" });
    const data = createMockClipboardData({
      map: { "text/plain": "https://example.com/ignored.png" },
      items: [{ kind: "file", type: "image/png", getAsFile: () => pngFile }],
    });
    const pasteEvt = dispatchClipboardEvent(document.body, "paste", data);
    expect(pasteEvt.defaultPrevented).toBe(true);
    expect(onUploadImage).toHaveBeenCalledWith(pngFile);

    await waitFor(() => {
      expect(store.getState().document.objects).toHaveLength(1);
    });
    const imgObj = store.getState().document.objects[0];
    expect(imgObj?.type).toBe("image");
    if (imgObj?.type === "image") {
      expect(imgObj.asset_id).toBe("asset_pasted_1");
      expect(store.getState().selectedIds).toEqual([imgObj.id]);
    }
    expect(onNotify).toHaveBeenCalledWith(t("uRibbon.clipboard.imagePasted"));
  });

  it("keeps internal copy/cut/paste coherent while allowing external text/image after switching out", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    let firstId = "";
    act(() => {
      const added = store.getState().createAndAddObject("text", { content: "InternalLabel" });
      if (added.ok) {
        firstId = added.value.id;
        store.getState().setSelectedIds([firstId]);
      }
    });

    render(<UnifiedRibbon store={store} defaultTab="home" />);

    // 1. Native copy writes custom MIME token + text/plain
    const copyData = createMockClipboardData({});
    const copyEvt = dispatchClipboardEvent(document.body, "copy", copyData);
    expect(copyEvt.defaultPrevented).toBe(true);
    expect(copyData.getData("text/plain")).toBe("InternalLabel");
    expect(copyData.getData("application/x-lp-editor-objects")).toBeTruthy();

    // 2. Pasting back the same clipboardData pastes internal object (offset copy, not fresh text)
    const pasteInternalEvt = dispatchClipboardEvent(document.body, "paste", copyData);
    expect(pasteInternalEvt.defaultPrevented).toBe(true);
    expect(store.getState().document.objects).toHaveLength(2);

    // 3. After window blur and external text copy, paste creates a new text object with external content
    act(() => {
      window.dispatchEvent(new Event("blur"));
    });
    const externalTextData = createMockClipboardData({
      map: { "text/plain": "ExternalClip" },
    });
    dispatchClipboardEvent(document.body, "paste", externalTextData);
    expect(store.getState().document.objects).toHaveLength(3);
    const newest = store.getState().document.objects[2];
    expect(newest?.type === "text" && newest.content).toBe("ExternalClip");

    // 4. Copying via Ribbon button sets local priority so immediate paste with stale OS text pastes internal object
    act(() => {
      store.getState().setSelectedIds([firstId]);
    });
    fireEvent.click(screen.getByTestId("ribbon-home-copy"));
    dispatchClipboardEvent(
      document.body,
      "paste",
      createMockClipboardData({ map: { "text/plain": "StaleSystemText" } }),
    );
    expect(store.getState().document.objects).toHaveLength(4);
    const ribbonPasted = store.getState().document.objects[3];
    expect(ribbonPasted?.type === "text" && ribbonPasted.content).toBe("InternalLabel");
  });

  it("ignores paste inside editable inputs, when a modal is open, or during inline editing, and reports oversized/limit errors", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onError = vi.fn();
    let modalOpen = false;

    render(
      <div>
        <UnifiedRibbon store={store} isModalOpen={() => modalOpen} onError={onError} />
        <input type="text" data-testid="editor-input" />
      </div>,
    );

    // 1. Inside editable input -> ignored
    const input = screen.getByTestId("editor-input");
    input.focus();
    const inputEvt = dispatchClipboardEvent(
      input,
      "paste",
      createMockClipboardData({ map: { "text/plain": "InInput" } }),
    );
    expect(inputEvt.defaultPrevented).toBe(false);
    expect(store.getState().document.objects).toHaveLength(0);
    input.blur();

    // 2. When modal is open -> ignored
    modalOpen = true;
    const modalEvt = dispatchClipboardEvent(
      document.body,
      "paste",
      createMockClipboardData({ map: { "text/plain": "InModal" } }),
    );
    expect(modalEvt.defaultPrevented).toBe(false);
    expect(store.getState().document.objects).toHaveLength(0);
    modalOpen = false;

    // 3. Oversized plain text -> reports TEXT_CONTENT_TOO_LONG
    const longEvt = dispatchClipboardEvent(
      document.body,
      "paste",
      createMockClipboardData({
        map: { "text/plain": "x".repeat(UNIFIED_MAX_TEXT_CONTENT_LENGTH + 1) },
      }),
    );
    expect(longEvt.defaultPrevented).toBe(true);
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("TEXT_CONTENT_TOO_LONG"));
    expect(store.getState().document.objects).toHaveLength(0);

    // 4. Blank whitespace-only paste -> noop
    const blankEvt = dispatchClipboardEvent(
      document.body,
      "paste",
      createMockClipboardData({ map: { "text/plain": "   \r\n\t " } }),
    );
    expect(blankEvt.defaultPrevented).toBe(false);
    expect(store.getState().document.objects).toHaveLength(0);

    // 5. At object limit -> external paste reports OBJECTS_COUNT_EXCEEDED
    const fullDoc = createDefaultUnifiedDocument();
    for (let i = 0; i < UNIFIED_MAX_OBJECT_COUNT; i++) {
      fullDoc.objects.push(
        createUnifiedObject("text", fullDoc, { id: `p07_${String(i)}` }, { stagger: false }),
      );
    }
    act(() => {
      store.getState().loadDocument(fullDoc);
    });
    dispatchClipboardEvent(
      document.body,
      "paste",
      createMockClipboardData({ map: { "text/plain": "Overflow" } }),
    );
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED"));
  });

  it("handles native cut and ignores paste during inline text editing", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    let firstId = "";
    act(() => {
      const added = store.getState().createAndAddObject("text", { content: "CutMe" });
      if (added.ok) {
        firstId = added.value.id;
        store.getState().setSelectedIds([firstId]);
      }
    });

    render(<UnifiedRibbon store={store} />);

    // Inline editing active -> paste is ignored
    act(() => {
      store.getState().setEditingTextId(firstId);
    });
    const inlineEvt = dispatchClipboardEvent(
      document.body,
      "paste",
      createMockClipboardData({ map: { "text/plain": "DuringInline" } }),
    );
    expect(inlineEvt.defaultPrevented).toBe(false);
    expect(store.getState().document.objects).toHaveLength(1);

    // Exit inline edit, cut removes object and populates internal + OS clipboard
    act(() => {
      store.getState().setEditingTextId(null);
    });
    const cutData = createMockClipboardData({});
    const cutEvt = dispatchClipboardEvent(document.body, "cut", cutData);
    expect(cutEvt.defaultPrevented).toBe(true);
    expect(store.getState().document.objects).toHaveLength(0);
    expect(cutData.getData("text/plain")).toBe("CutMe");
    expect(cutData.getData(EDITOR_CLIPBOARD_MIME)).toBeTruthy();

    // Pasting back restores the cut object
    const pasteEvt = dispatchClipboardEvent(document.body, "paste", cutData);
    expect(pasteEvt.defaultPrevented).toBe(true);
    expect(store.getState().document.objects).toHaveLength(1);
    const restored = store.getState().document.objects[0];
    expect(restored?.type === "text" && restored.content).toBe("CutMe");
  });

  it("classifies paste payloads deterministically (token, image, text, error, fallback)", () => {
    const png = new File(["img"], "shot.png", { type: "image/png" });
    expect(normalizePastedText("a\r\nb\rc")).toEqual({ ok: true, text: "a\nb\nc" });
    expect(normalizePastedText(" \t\r\n ")).toEqual({ ok: true, text: "" });
    expect(normalizePastedText("a".repeat(UNIFIED_MAX_TEXT_CONTENT_LENGTH + 1))).toEqual({
      ok: false,
      code: "TEXT_CONTENT_TOO_LONG",
    });

    expect(
      classifyUnifiedPastePayload(
        createMockClipboardData({
          map: { [EDITOR_CLIPBOARD_MIME]: "tok-1", "text/plain": "ignored" },
        }),
        { hasInternal: true, internalToken: "tok-1", preferInternal: false },
      ),
    ).toEqual({ kind: "internal" });

    expect(
      classifyUnifiedPastePayload(
        createMockClipboardData({
          map: { "text/plain": "url" },
          files: [png],
        }),
        { hasInternal: true, preferInternal: true },
      ),
    ).toEqual({ kind: "image", file: png });

    expect(
      classifyUnifiedPastePayload(
        createMockClipboardData({ map: { "text/plain": "ExternalNew" } }),
        {
          hasInternal: true,
          internalToken: "tok-1",
          internalPlainText: "OldLocal",
          preferInternal: true,
          copiedViaNativeEvent: true,
        },
      ),
    ).toEqual({ kind: "text", text: "ExternalNew" });

    expect(
      classifyUnifiedPastePayload(createMockClipboardData({}), { hasInternal: false }),
    ).toEqual({ kind: "empty" });
  });
});
