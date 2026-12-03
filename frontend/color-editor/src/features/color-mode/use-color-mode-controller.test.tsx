// @vitest-environment happy-dom
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  BICOLOR_RED,
  createDefaultCropRect,
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedDocument,
  type UnifiedImageObject,
  type UnifiedShapeObject,
  type UnifiedStickerObject,
  type UnifiedTextObject,
  validateUnifiedDocument,
} from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedColorMode,
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { ColorModeDowngradeDialog } from "./ColorModeDowngradeDialog.tsx";
import { ColorModeSwitcher } from "./ColorModeSwitcher.tsx";
import { applyColorModeTransition, resolveDeviceColorMode } from "./device-capability.ts";
import type { ColorModeNotificationKind, DeviceSupplyColorTarget } from "./types.ts";
import { useColorModeController } from "./use-color-mode-controller.ts";

afterEach(() => {
  cleanup();
});

function makeText(overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id: "txt-1",
    type: "text",
    name: "Text",
    parent_id: null,
    x_mm: 4,
    y_mm: 4,
    width_mm: 30,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "Sample",
    font_family: "Microsoft YaHei",
    font_size_mm: 4,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: "straight",
    arc_degrees: 120,
    arc_radius_mm: 12,
    text_box_mode: "clip",
    wrap_text: false,
    fix_frame_size: true,
    keep_aspect: true,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: createDefaultUnifiedTextDeco(),
    ...overrides,
  };
}

function buildRichFullColorDocument(): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
  doc.background = {
    kind: "image",
    asset_id: "photo-bg",
    fit: "cover",
    crop_rect: createDefaultCropRect(),
    filter: { preset: "vivid", brightness: 5, contrast: 5, saturation: 10 },
    opacity: 1,
  };
  doc.page_frame = {
    frame_id: "border-ribbon",
    primary_color: "#2266CC",
    secondary_color: "#FFCC00",
    inset_mm: 1,
    stroke_scale: 1,
  };
  doc.groups = [
    {
      id: "grp-color-only",
      name: "Color Group",
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    },
  ];
  const blackText = makeText({ id: "t-black", color: "#000000" });
  const redText = makeText({ id: "t-red", color: BICOLOR_RED });
  const blueShape: UnifiedShapeObject = {
    id: "sh-blue",
    type: "shape",
    name: "Blue Box",
    parent_id: "grp-color-only",
    x_mm: 10,
    y_mm: 14,
    width_mm: 14,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    shape_kind: "rect",
    radius_mm: 1,
    sides: 4,
    star: false,
    star_ratio: 50,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "#2266CC",
    fill_pattern: "solid",
    stroke_color: "#003388",
    stroke_width_mm: 0.4,
    line_style: "solid",
    dash: [],
  };
  const sticker: UnifiedStickerObject = {
    id: "stk-1",
    type: "sticker",
    name: "Sticker",
    parent_id: "grp-color-only",
    x_mm: 30,
    y_mm: 10,
    width_mm: 12,
    height_mm: 12,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    sticker_id: "star-badge",
    palette_overrides: { primary: "#FF2222", accent: "#22AA44" },
  };
  const photo: UnifiedImageObject = {
    id: "img-1",
    type: "image",
    name: "Photo",
    parent_id: null,
    x_mm: 46,
    y_mm: 8,
    width_mm: 14,
    height_mm: 14,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    asset_id: "img-asset-1",
    natural_width: 400,
    natural_height: 300,
    fit: "cover",
    crop_rect: createDefaultCropRect(),
    trim_shape: "rectangle",
    transparent_bg: false,
    filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
    bicolor_mode: "dither",
  };
  doc.objects = [blackText, redText, blueShape, sticker, photo];
  return doc;
}

const PRINTER_FULL: DeviceSupplyColorTarget = {
  id: "vc-500w",
  name: "VC-500W",
  colorCapability: "full_color_rgb24",
};
const PRINTER_BICOLOR: DeviceSupplyColorTarget = {
  id: "ql-820",
  name: "QL-820NWB",
  colorCapability: "bicolor_black_red",
  rollMediaKind: "dk_2251_bicolor",
};
const PRINTER_MONO: DeviceSupplyColorTarget = {
  id: "pt-p950",
  name: "PT-P950NW",
  colorCapability: "monochrome_1bit",
};
const SUPPLY_MONO_ROLL: DeviceSupplyColorTarget = {
  id: "ql-820",
  name: "QL-820NWB",
  colorCapability: "bicolor_black_red",
  rollMediaKind: "dk_2205_mono",
};

interface HarnessProps {
  readonly initialDoc: UnifiedDocument;
  readonly initialTarget?: DeviceSupplyColorTarget | null;
  readonly onNotify?: (message: string, kind: ColorModeNotificationKind) => void;
  readonly onDocChange?: (doc: UnifiedDocument) => void;
  readonly failApply?: boolean;
}

function ColorModeHarness({
  initialDoc,
  initialTarget = PRINTER_FULL,
  onNotify,
  onDocChange,
  failApply = false,
}: HarnessProps) {
  const [doc, setDoc] = useState<UnifiedDocument>(initialDoc);
  const [history, setHistory] = useState<UnifiedDocument[]>([]);
  const [activeTarget, setActiveTarget] = useState<DeviceSupplyColorTarget | null>(initialTarget);

  const controller = useColorModeController({
    document: doc,
    activeTarget,
    onApplyModeChange: (req) => {
      if (failApply) {
        return { ok: false, errorMessage: "操作失败" };
      }
      const next = applyColorModeTransition(doc, req.toMode, req.action, req.downgradeOptions);
      setHistory((prev) => [...prev, doc]);
      setDoc(next.document);
      onDocChange?.(next.document);
      return { ok: true };
    },
    onNotify,
  });

  const handleUndo = () => {
    setHistory((prev) => {
      const last = prev[prev.length - 1];
      if (!last) return prev;
      setDoc(last);
      onDocChange?.(last);
      return prev.slice(0, -1);
    });
  };

  return (
    <div>
      <ColorModeSwitcher
        value={controller.currentMode}
        deviceMaxMode={activeTarget ? resolveDeviceColorMode(activeTarget) : null}
        onSelectMode={controller.requestColorMode}
      />

      <div data-testid="doc-mode">{doc.color_mode}</div>
      <div data-testid="doc-object-ids">{doc.objects.map((o) => o.id).join(",")}</div>
      <div data-testid="doc-group-ids">{doc.groups.map((g) => g.id).join(",")}</div>
      <div data-testid="active-device">{activeTarget?.name ?? ""}</div>
      <div data-testid="compat-issue">{controller.compatibility.issue?.code ?? ""}</div>
      <div data-testid="history-depth">{history.length}</div>

      <button type="button" data-testid="undo-btn" onClick={handleUndo}>
        Undo
      </button>
      <button
        type="button"
        data-testid="switch-device-mono"
        onClick={() =>
          controller.requestDeviceOrSupplyChange(PRINTER_MONO, {
            trigger: "device",
            onCommitTarget: () => setActiveTarget(PRINTER_MONO),
          })
        }
      >
        Switch Mono
      </button>
      <button
        type="button"
        data-testid="switch-device-bicolor"
        onClick={() =>
          controller.requestDeviceOrSupplyChange(PRINTER_BICOLOR, {
            trigger: "device",
            onCommitTarget: () => setActiveTarget(PRINTER_BICOLOR),
          })
        }
      >
        Switch Bicolor
      </button>
      <button
        type="button"
        data-testid="switch-supply-mono"
        onClick={() =>
          controller.requestDeviceOrSupplyChange(SUPPLY_MONO_ROLL, {
            trigger: "supply",
            onCommitTarget: () => setActiveTarget(SUPPLY_MONO_ROLL),
          })
        }
      >
        Switch Mono Supply
      </button>
      <button
        type="button"
        data-testid="switch-print-mono"
        onClick={() =>
          controller.requestDeviceOrSupplyChange(PRINTER_MONO, {
            trigger: "print",
            onCommitTarget: () => setActiveTarget(PRINTER_MONO),
          })
        }
      >
        Print Mono
      </button>

      <ColorModeDowngradeDialog
        pending={controller.pendingDowngrade}
        onConvert={controller.confirmConvert}
        onRemoveColorElements={controller.confirmRemoveColorElements}
        onCancel={controller.cancelDowngrade}
      />
    </div>
  );
}

function StoreBackedHarness({
  editorStore,
  onNotify,
  onRegisterDismiss,
}: {
  readonly editorStore: UnifiedEditorStoreApi;
  readonly onNotify: (message: string, kind: ColorModeNotificationKind) => void;
  readonly onRegisterDismiss: (fn: () => void) => void;
}) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, editorStore);
  const mode = useUnifiedEditorStore(selectUnifiedColorMode, editorStore);
  const [activeTarget, setActiveTarget] = useState<DeviceSupplyColorTarget | null>(PRINTER_FULL);
  const ctrl = useColorModeController({
    store: editorStore,
    document: doc,
    activeTarget,
    onNotify,
  });
  onRegisterDismiss(ctrl.dismissDowngrade);

  return (
    <div>
      <ColorModeSwitcher
        value={mode}
        deviceMaxMode={activeTarget ? resolveDeviceColorMode(activeTarget) : null}
        onSelectMode={ctrl.requestColorMode}
      />
      <div data-testid="store-doc-mode">{mode}</div>
      <div data-testid="store-active-device">{activeTarget?.name ?? ""}</div>
      <button
        type="button"
        data-testid="store-switch-mono"
        onClick={() =>
          ctrl.requestDeviceOrSupplyChange(PRINTER_MONO, {
            trigger: "device",
            onCommitTarget: () => setActiveTarget(PRINTER_MONO),
          })
        }
      >
        Switch Mono
      </button>
      <ColorModeDowngradeDialog
        pending={ctrl.pendingDowngrade}
        onConvert={ctrl.confirmConvert}
        onRemoveColorElements={ctrl.confirmRemoveColorElements}
        onCancel={ctrl.cancelDowngrade}
      />
    </div>
  );
}

function LibraryTriggerProbe({
  editorStore,
  onReady,
}: {
  readonly editorStore: UnifiedEditorStoreApi;
  readonly onReady: (ctrl: ReturnType<typeof useColorModeController>) => void;
}) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, editorStore);
  const ctrl = useColorModeController({
    store: editorStore,
    document: doc,
    activeTarget: PRINTER_FULL,
  });
  onReady(ctrl);
  return (
    <ColorModeDowngradeDialog
      pending={ctrl.pendingDowngrade}
      onConvert={ctrl.confirmConvert}
      onRemoveColorElements={ctrl.confirmRemoveColorElements}
      onCancel={ctrl.cancelDowngrade}
    />
  );
}

describe("useColorModeController integration", () => {
  it("upgrades monochrome -> bicolor -> full_color silently with no dialog", async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const monoDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    monoDoc.objects.push(makeText({ id: "t-1", color: "#000000" }));

    render(
      <ColorModeHarness initialDoc={monoDoc} initialTarget={PRINTER_FULL} onNotify={notify} />,
    );

    await user.click(screen.getByTestId("color-mode-option-bicolor_black_red"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("bicolor_black_red");

    await user.click(screen.getByTestId("color-mode-option-full_color"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("full_color");
    expect(notify).not.toHaveBeenCalled();
  });

  it("downgrades silently across all 3 directions when affected count === 0", async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const pureBlackDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    pureBlackDoc.objects.push(makeText({ id: "t-plain", color: "#000000" }));

    render(<ColorModeHarness initialDoc={pureBlackDoc} onNotify={notify} />);

    // full_color -> bicolor_black_red (0 affected)
    await user.click(screen.getByTestId("color-mode-option-bicolor_black_red"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("bicolor_black_red");

    // bicolor_black_red -> monochrome (0 affected)
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("monochrome");

    // Upgrade back to full_color then full_color -> monochrome (0 affected)
    await user.click(screen.getByTestId("color-mode-option-full_color"));
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("monochrome");
    expect(notify).not.toHaveBeenCalled();
  });

  it("handles full_color -> monochrome convert, remove, cancel, and single-step undo", async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const initialDoc = buildRichFullColorDocument();
    const originalSnapshot = JSON.stringify(initialDoc);
    let latestDoc = initialDoc;

    render(
      <ColorModeHarness
        initialDoc={initialDoc}
        onNotify={notify}
        onDocChange={(d) => {
          latestDoc = d;
        }}
      />,
    );

    // 1. Open downgrade dialog -> Cancel keeps document untouched
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.getByTestId("color-mode-downgrade-total").textContent).toBe("共 6 项");
    await user.click(screen.getByTestId("color-mode-downgrade-cancel"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("full_color");
    expect(screen.getByTestId("history-depth").textContent).toBe("0");

    // 2. Open downgrade dialog -> Convert preserves all objects, validates, emits toast, undoes in 1 step
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    await user.click(screen.getByTestId("color-mode-downgrade-convert"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("monochrome");
    expect(screen.getByTestId("doc-object-ids").textContent).toBe(
      "t-black,t-red,sh-blue,stk-1,img-1",
    );
    expect(validateUnifiedDocument(latestDoc).issues).toEqual([]);
    expect(notify).toHaveBeenLastCalledWith("已转换，可撤销", "ok");
    expect(screen.getByTestId("history-depth").textContent).toBe("1");

    await user.click(screen.getByTestId("undo-btn"));
    expect(JSON.stringify(latestDoc)).toBe(originalSnapshot);

    // 3. Open downgrade dialog -> Remove color elements deletes colored objects & prunes empty group
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    await user.click(screen.getByTestId("color-mode-downgrade-remove"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("monochrome");
    expect(screen.getByTestId("doc-object-ids").textContent).toBe("t-black");
    expect(screen.getByTestId("doc-group-ids").textContent).toBe("");
    expect(validateUnifiedDocument(latestDoc).issues).toEqual([]);
    expect(notify).toHaveBeenLastCalledWith("已删除彩色元素", "ok");

    // One undo restores all deleted objects, groups, background, page_frame, and full_color mode
    await user.click(screen.getByTestId("undo-btn"));
    expect(JSON.stringify(latestDoc)).toBe(originalSnapshot);
  });

  it("handles device and supply downgrades via the same dialog; cancel keeps doc color_mode and flags compatibility", async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const fullDoc = buildRichFullColorDocument();

    render(
      <ColorModeHarness initialDoc={fullDoc} initialTarget={PRINTER_FULL} onNotify={notify} />,
    );

    // Switch device from VC-500W to PT-P950NW -> dialog opens -> Cancel
    await user.click(screen.getByTestId("switch-device-mono"));
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("所选设备仅支持黑白");
    expect(screen.getByTestId("color-mode-downgrade-target").textContent).toBe("PT-P950NW");

    await user.click(screen.getByTestId("color-mode-downgrade-cancel"));
    expect(screen.queryByRole("dialog")).toBeNull();
    // Device switched, document color_mode preserved, mismatch warning surfaced
    expect(screen.getByTestId("active-device").textContent).toBe("PT-P950NW");
    expect(screen.getByTestId("doc-mode").textContent).toBe("full_color");
    expect(screen.getByTestId("compat-issue").textContent).toBe("color_exceeds_supply");
    expect(screen.getByTestId("color-mode-exceeds-supply")).toBeTruthy();

    // Switch device to bicolor -> Convert -> clears mismatch warning
    await user.click(screen.getByTestId("switch-device-bicolor"));
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("所选设备仅支持黑红");
    await user.click(screen.getByTestId("color-mode-downgrade-convert"));
    expect(screen.getByTestId("active-device").textContent).toBe("QL-820NWB");
    expect(screen.getByTestId("doc-mode").textContent).toBe("bicolor_black_red");
    expect(screen.getByTestId("compat-issue").textContent).toBe("");
    expect(notify).toHaveBeenLastCalledWith("已转换，可撤销", "ok");

    // Supply switch on QL-820NWB from bicolor roll to mono roll -> triggers same dialog!
    await user.click(screen.getByTestId("switch-supply-mono"));
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("当前耗材仅支持黑白");

    await user.click(screen.getByTestId("color-mode-downgrade-remove"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByTestId("doc-mode").textContent).toBe("monochrome");
    expect(screen.getByTestId("compat-issue").textContent).toBe("");
    expect(notify).toHaveBeenLastCalledWith("已删除彩色元素", "ok");
  });

  it("does not commit target when cancelling a print-triggered downgrade and keeps dialog open on apply failure", async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const fullDoc = buildRichFullColorDocument();

    const { rerender } = render(
      <ColorModeHarness initialDoc={fullDoc} initialTarget={PRINTER_FULL} onNotify={notify} />,
    );

    await user.click(screen.getByTestId("switch-print-mono"));
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("目标设备仅支持黑白");
    await user.click(screen.getByTestId("color-mode-downgrade-cancel"));
    // Print trigger cancel does NOT commit target or modify document
    expect(screen.getByTestId("active-device").textContent).toBe("VC-500W");
    expect(screen.getByTestId("doc-mode").textContent).toBe("full_color");

    // Failed apply reports error and keeps dialog open
    rerender(
      <ColorModeHarness
        initialDoc={fullDoc}
        initialTarget={PRINTER_FULL}
        onNotify={notify}
        failApply
      />,
    );
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    await user.click(screen.getByTestId("color-mode-downgrade-convert"));
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(notify).toHaveBeenLastCalledWith("操作失败", "error");
  });

  it("uses store pendingColorDowngrade as single source of truth across manual, device, route, and dismiss flows", async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const store = createUnifiedEditorStore(buildRichFullColorDocument());
    const originalSnapshot = JSON.stringify(store.getState().document);
    let latestDismiss: (() => void) | null = null;

    render(
      <StoreBackedHarness
        editorStore={store}
        onNotify={notify}
        onRegisterDismiss={(fn) => {
          latestDismiss = fn;
        }}
      />,
    );

    // 1. Direct store-initiated downgrade (e.g. route `mode=` or PageInspector) opens dialog directly
    act(() => {
      store.getState().requestColorModeChange("monochrome", { trigger: "manual" });
    });
    expect(store.getState().pendingColorDowngrade?.targetMode).toBe("monochrome");
    expect(screen.getByRole("dialog")).toBeTruthy();

    // Cancel preserves document & color_mode
    await user.click(screen.getByTestId("color-mode-downgrade-cancel"));
    expect(store.getState().pendingColorDowngrade).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(JSON.stringify(store.getState().document)).toBe(originalSnapshot);

    // 2. Manual switcher writes to store.pendingColorDowngrade, confirm removes colored elements & undoes in 1 step
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    expect(store.getState().pendingColorDowngrade?.targetMode).toBe("monochrome");
    await user.click(screen.getByTestId("color-mode-downgrade-remove"));
    expect(store.getState().pendingColorDowngrade).toBeNull();
    expect(store.getState().document.color_mode).toBe("monochrome");
    expect(notify).toHaveBeenLastCalledWith("已删除彩色元素", "ok");

    act(() => {
      store.getState().undo();
    });
    expect(JSON.stringify(store.getState().document)).toBe(originalSnapshot);

    // 3. Device switch cancel commits device, keeps document full_color, records capability mismatch
    await user.click(screen.getByTestId("store-switch-mono"));
    expect(store.getState().pendingColorDowngrade?.trigger).toBe("device_change");
    await user.click(screen.getByTestId("color-mode-downgrade-cancel"));
    expect(screen.getByTestId("store-active-device").textContent).toBe("PT-P950NW");
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().colorCapabilityMismatch?.deviceMaxMode).toBe("monochrome");

    // 4. Dismiss clears pending without committing target (leaving editor route)
    await user.click(screen.getByTestId("color-mode-option-monochrome"));
    expect(store.getState().pendingColorDowngrade).not.toBeNull();
    act(() => {
      latestDismiss?.();
    });
    expect(store.getState().pendingColorDowngrade).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("preserves template/draft/import triggers without running onCommitTarget on cancel (UF-17)", async () => {
    const user = userEvent.setup();
    const store = createUnifiedEditorStore(buildRichFullColorDocument());
    const onCommit = vi.fn();
    let capturedCtrl: ReturnType<typeof useColorModeController> | null = null;

    render(
      <LibraryTriggerProbe
        editorStore={store}
        onReady={(ctrl) => {
          capturedCtrl = ctrl;
        }}
      />,
    );
    act(() => {
      capturedCtrl?.requestDeviceOrSupplyChange(
        { id: "pt-1", name: "PT-P950NW", colorCapability: "monochrome_1bit" },
        { trigger: "template", onCommitTarget: onCommit },
      );
    });
    expect(screen.getByTestId("color-mode-downgrade-backdrop").getAttribute("data-trigger")).toBe(
      "template",
    );
    expect(screen.getByTestId("color-mode-downgrade-cancel-hint").textContent).toBe(
      "取消将保留原色彩，可稍后换机或降级",
    );

    await user.click(screen.getByTestId("color-mode-downgrade-cancel"));
    expect(onCommit).not.toHaveBeenCalled();
    expect(store.getState().document.color_mode).toBe("full_color");
  });
});
