import { describe, expect, it } from "vitest";
import { type CanvasMarginsMm, createDefaultUnifiedDocument } from "../model/index.ts";
import { areAllMarginsEqual } from "../shared-mono/editor-margins.ts";
import {
  defaultMarginsForDevice,
  setCrossHeightMm,
  setFeedLengthMm,
  splitMargins,
} from "../shared-mono/editor-page.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  computeMonoDeviceFeedMarginPatch,
  computeSyncedDeviceMarginMm,
  computeUnifiedDevicePaperSync,
  createPaperLengthTracker,
  projectUnifiedCanvasToMonoDoc,
} from "./unified-paper-sync.ts";
import { createUnifiedEditorStore, selectUnifiedIsDirty } from "./unified-store.ts";

function makeProfile(overrides: Partial<PrintModeProfile>): PrintModeProfile {
  return {
    id: "standard",
    label: "标准",
    feed_dpi: 360,
    head_dpi: 360,
    printable_height_points: 256,
    min_length_dots: 57,
    max_length_dots: 14173,
    total_max_length_dots: 14173,
    margin_dots: 14,
    actual_margin_mm: 0.988,
    tape_width_mm: 24,
    cross_min_margin_mm: 0.71,
    ...overrides,
  };
}

function makeCaps(
  adapter: string,
  profile: PrintModeProfile,
  extra: Partial<PrintCapabilities> = {},
): PrintCapabilities {
  return {
    adapter,
    model: extra.model ?? "TestModel",
    native: true,
    modes: [profile],
    fields: extra.fields ?? {},
    default_settings: extra.default_settings ?? {
      mode: (profile.id ?? "standard") as NonNullable<
        PrintCapabilities["default_settings"]
      >["mode"],
    },
    loaded_media: extra.loaded_media ?? { width_mm: profile.tape_width_mm ?? 24 },
    ...extra,
  };
}

const EPSON_24_PROFILE = makeProfile({
  adapter: "epson_labelworks",
  model: "LW-Z5000",
  id: "fast",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 240,
  min_length_dots: 1,
  max_length_dots: 11811,
  total_max_length_dots: 11811,
  margin_dots: 0,
  actual_margin_mm: 0,
  tape_width_mm: 24,
  cross_min_margin_mm: 0,
});
const EPSON_24_CAPS = makeCaps("epson_labelworks", EPSON_24_PROFILE, {
  model: "LW-Z5000",
  default_settings: { mode: "fast", margin_mm: 0 },
  fields: { margin_mm: { supported: false, adjustable: false, min: 0, max: 0 } },
});

const PT_12_PROFILE = makeProfile({
  adapter: "brother_raster",
  model: "PT-P950NW",
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 150,
  min_length_dots: 57,
  max_length_dots: 14173,
  total_max_length_dots: 14173,
  margin_dots: 14,
  actual_margin_mm: 0.988,
  tape_width_mm: 12,
  cross_min_margin_mm: 0.71,
});
const PT_12_CAPS = makeCaps("brother_raster", PT_12_PROFILE, {
  model: "PT-P950NW",
  default_settings: { mode: "standard", margin_mm: 0.988 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127, step: 0.5 } },
});

const PT_3_5_PROFILE = makeProfile({
  adapter: "brother_raster",
  model: "PT-P950NW",
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 32,
  min_length_dots: 57,
  max_length_dots: 14173,
  total_max_length_dots: 14173,
  margin_dots: 14,
  actual_margin_mm: 0.988,
  tape_width_mm: 3.5,
  cross_min_margin_mm: 0.62,
});
const PT_3_5_CAPS = makeCaps("brother_raster", PT_3_5_PROFILE, {
  model: "PT-P950NW",
  default_settings: { mode: "standard", margin_mm: 0.988 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127, step: 0.5 } },
});

const QL_CONT_62_PROFILE = makeProfile({
  adapter: "brother_ql",
  model: "QL-820NWB",
  id: "standard",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 696,
  min_length_dots: 150,
  max_length_dots: 11811,
  total_max_length_dots: 11811,
  margin_dots: 35,
  actual_margin_mm: 2.963,
  tape_width_mm: 62,
  cross_min_margin_mm: 1.54,
});
const QL_CONT_62_CAPS = makeCaps("brother_ql", QL_CONT_62_PROFILE, {
  model: "QL-820NWB",
  default_settings: { mode: "standard", margin_mm: 3 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 3, max: 127, step: 0.5 } },
});

const QL_DIE_29X90_PROFILE = makeProfile({
  adapter: "brother_ql",
  model: "QL-820NWB",
  id: "standard",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 306,
  min_length_dots: 991,
  max_length_dots: 991,
  total_max_length_dots: 991,
  margin_dots: 0,
  actual_margin_mm: 0,
  tape_width_mm: 29,
  cross_min_margin_mm: 1.54,
  media_shape: "die_cut",
  fixed_length_dots: 991,
  fixed_length_mm: 83.9,
});
const QL_DIE_29X90_CAPS = makeCaps("brother_ql", QL_DIE_29X90_PROFILE, {
  model: "QL-820NWB",
  default_settings: { mode: "standard", margin_mm: 0 },
  fields: { margin_mm: { supported: false, adjustable: false } },
});

const FBPL_100X60_PROFILE = makeProfile({
  adapter: "brother_fbpl",
  model: "TD-4420TN",
  id: "standard",
  feed_dpi: 203,
  head_dpi: 203,
  printable_height_points: 800,
  min_length_dots: 80,
  max_length_dots: 16000,
  total_max_length_dots: 16000,
  margin_dots: 0,
  actual_margin_mm: 0,
  upright_bitmap: true,
  label_width_mm: 100,
  label_length_mm: 60,
  tape_width_mm: 100,
  cross_min_margin_mm: 0,
});
const FBPL_100X60_CAPS = makeCaps("brother_fbpl", FBPL_100X60_PROFILE, {
  model: "TD-4420TN",
  default_settings: { mode: "standard", label_width_mm: 100, label_length_mm: 60 },
  fields: { margin_mm: { supported: false, adjustable: false } },
});

describe("unified-paper-sync transactions, trackers, and shape sync", () => {
  it("restores saved continuous length when pristine doc switches continuous -> die-cut/FBPL -> continuous", () => {
    const tracker = createPaperLengthTracker();
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );

    // 1. Pristine -> Brother PT 12mm continuous (60 x 10.583)
    const r1 = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: PT_12_CAPS,
      profile: PT_12_PROFILE,
      mediaWidthMm: 12,
      pristine: true,
      tracker,
    });
    expect(r1).not.toBeNull();
    if (!r1) return;
    store.getState().applyDevicePaperSync(r1.patch, { silentPristine: true });
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);
    expect(store.getState().document.canvas.width_mm).toBe(60);

    // 2. Pristine -> QL 29x90 die-cut (fixed length 83.9 mm)
    const r2 = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: QL_DIE_29X90_CAPS,
      profile: QL_DIE_29X90_PROFILE,
      mediaWidthMm: 29,
      pristine: true,
      tracker,
    });
    expect(r2).not.toBeNull();
    if (!r2) return;
    store.getState().applyDevicePaperSync(r2.patch, { silentPristine: true });
    expect(store.getState().document.canvas.length_mode).toBe("fixed");
    expect(store.getState().document.canvas.width_mm).toBeCloseTo(83.9, 2);
    expect(tracker.fromFixed).toBe(true);

    // 3. Pristine -> FBPL 100x60 upright
    const r3 = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: FBPL_100X60_CAPS,
      profile: FBPL_100X60_PROFILE,
      mediaWidthMm: null,
      pristine: true,
      tracker,
    });
    expect(r3).not.toBeNull();
    if (!r3) return;
    store.getState().applyDevicePaperSync(r3.patch, { silentPristine: true });
    expect(store.getState().document.canvas.width_mm).toBe(100);
    expect(store.getState().document.canvas.height_mm).toBe(60);

    // 4. Pristine -> back to Epson LW 24mm continuous: restores 60 mm feed length!
    const r4 = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: EPSON_24_CAPS,
      profile: EPSON_24_PROFILE,
      mediaWidthMm: 24,
      pristine: true,
      tracker,
    });
    expect(r4).not.toBeNull();
    if (!r4) return;
    store.getState().applyDevicePaperSync(r4.patch, { silentPristine: true });
    expect(store.getState().document.canvas.width_mm).toBe(60);
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(20.32, 6);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);
    expect(tracker.fromFixed).toBe(false);
  });

  it("preserves full_color VC-500W (with 0 bleed on 50mm, 0.508mm on 9-25mm) and bicolor 62mm rules", () => {
    const blankColor = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const vc50 = computeUnifiedDevicePaperSync({
      doc: blankColor,
      syncMode: "full_color",
      capabilities: null,
      profile: null,
      mediaWidthMm: 50,
      vc500wResolution: { crosswebDpi: 320, lpi: 317 },
      pristine: true,
    });
    expect(vc50?.patch.width_mm).toBe(85);
    expect(vc50?.patch.height_mm).toBe(50);
    expect(vc50?.patch.dpi).toBe(320);
    expect(vc50?.patch.bleed_mm).toBe(0);

    const vc19 = computeUnifiedDevicePaperSync({
      doc: blankColor,
      syncMode: "full_color",
      capabilities: null,
      profile: null,
      mediaWidthMm: 19,
      vc500wResolution: { crosswebDpi: 320, lpi: 264 },
      pristine: true,
    });
    expect(vc19?.patch.width_mm).toBe(60);
    expect(vc19?.patch.height_mm).toBe(19);
    expect(vc19?.patch.bleed_mm).toBeCloseTo(0.508, 3);

    const blankBi = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    const bi = computeUnifiedDevicePaperSync({
      doc: blankBi,
      syncMode: "bicolor_black_red",
      capabilities: QL_CONT_62_CAPS,
      profile: QL_CONT_62_PROFILE,
      mediaWidthMm: 62,
      pristine: true,
    });
    expect(bi?.patch.width_mm).toBe(100);
    expect(bi?.patch.height_mm).toBe(62);
    expect(bi?.patch.dpi).toBe(300);
    expect(bi?.patch.bleed_mm).toBe(0);
  });

  it("commits explicit active-doc sync in 1 undoable transaction and syncs device feed margins", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        dpi: 360,
      }),
    );
    store.getState().createAndAddObject("text", { content: "Asset-01" });
    const before = JSON.parse(JSON.stringify(store.getState().document.canvas));

    const res = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: EPSON_24_CAPS,
      profile: EPSON_24_PROFILE,
      mediaWidthMm: 24,
      pristine: false,
    });
    expect(res?.changed).toBe(true);
    if (!res) return;
    const applied = store.getState().applyDevicePaperSync(res.patch);
    expect(applied.ok && applied.value).toBe(true);
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(20.32, 6);
    expect(store.getState().document.canvas.dpi).toBe(300);

    // Repeated sync with identical patch is a no-op (no extra history entry)
    const pastLen = store.getState().past.length;
    const noop = store.getState().applyDevicePaperSync(res.patch);
    expect(noop.ok && noop.value).toBe(false);
    expect(store.getState().past.length).toBe(pastLen);

    // 1-step undo restores entire canvas state
    store.getState().undo();
    expect(store.getState().document.canvas).toEqual(before);

    // Feed margin sync matches shared-mono splitMargins & updateMarginsFromDeviceFeed
    const ptSync = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: PT_12_CAPS,
      profile: PT_12_PROFILE,
      mediaWidthMm: 12,
      pristine: true,
    });
    expect(ptSync).not.toBeNull();
    if (!ptSync) return;
    store.getState().applyDevicePaperSync(ptSync.patch);
    const syncedMargin = computeSyncedDeviceMarginMm(
      store.getState().document,
      PT_12_CAPS,
      PT_12_PROFILE,
    );
    expect(syncedMargin).toBeCloseTo(1, 2);

    const feedPatch = computeMonoDeviceFeedMarginPatch(store.getState().document, 4, 0.71);
    expect(feedPatch?.margins_mm?.left).toBe(4);
    expect(feedPatch?.margins_mm?.right).toBe(4);
    if (!feedPatch?.margins_mm) return;
    const split = splitMargins(
      projectUnifiedCanvasToMonoDoc({
        ...store.getState().document,
        canvas: {
          ...store.getState().document.canvas,
          margins_mm: feedPatch.margins_mm as CanvasMarginsMm,
        },
      }),
      PT_12_CAPS,
      PT_12_PROFILE,
    );
    expect(split.deviceMarginMm).toBeCloseTo(4, 1);

    // Verify helper sanity for narrow tape (cannot unify)
    const narrowMono = projectUnifiedCanvasToMonoDoc(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
      { includeExplicitMargins: false },
    );
    setCrossHeightMm(narrowMono, (32 * 25.4) / 360);
    setFeedLengthMm(narrowMono, 60);
    narrowMono.margins_mm = defaultMarginsForDevice(PT_3_5_CAPS, PT_3_5_PROFILE, "landscape");
    expect(areAllMarginsEqual(narrowMono.margins_mm)).toBe(false);
  });

  it("writes device label_shape into canvas.label_shape and clears it when device has no shape, in 1 undo step", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        dpi: 360,
      }),
    );
    store.getState().createAndAddObject("text", { content: "CD" });
    const cdProfile = makeProfile({
      adapter: "brother_ql",
      model: "QL-820NWB",
      id: "standard",
      feed_dpi: 300,
      head_dpi: 300,
      printable_height_points: 618,
      min_length_dots: 618,
      max_length_dots: 618,
      total_max_length_dots: 618,
      margin_dots: 0,
      actual_margin_mm: 0,
      tape_width_mm: 58,
      media_shape: "round",
      center_hole_no_print_mm: 22,
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
    } as Partial<PrintModeProfile>);
    const cdCaps = makeCaps("brother_ql", cdProfile, {
      model: "QL-820NWB",
      loaded_media: { width_mm: 58, length_mm: 58, kind: "die_cut", matched_code: "58dia" },
    });

    const pastBefore = store.getState().past.length;
    const syncCd = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: cdCaps,
      profile: cdProfile,
      mediaWidthMm: 58,
      pristine: false,
    });
    expect(syncCd?.changed).toBe(true);
    expect(syncCd?.patch.label_shape).toEqual({ kind: "round", center_hole: { diameter_mm: 22 } });
    if (!syncCd) throw new Error("Expected syncCd");

    store.getState().applyDevicePaperSync(syncCd.patch);
    expect(store.getState().past.length).toBe(pastBefore + 1);
    expect(store.getState().document.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });

    // Single undo removes both size change and label_shape
    store.getState().undo();
    expect(store.getState().document.canvas.label_shape).toBeUndefined();
    expect(store.getState().document.canvas.width_mm).toBe(60);

    // Redo restores both
    store.getState().redo();
    expect(store.getState().document.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });

    // Feed-margin-only sync preserves canvas.label_shape
    const marginPatch = computeMonoDeviceFeedMarginPatch(store.getState().document, 3, 1);
    expect(marginPatch).not.toBeNull();
    expect("label_shape" in (marginPatch ?? {})).toBe(false);
    if (!marginPatch) throw new Error("Expected marginPatch");
    store.getState().applyDevicePaperSync(marginPatch);
    expect(store.getState().document.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });

    // Syncing to a device profile without label_shape clears canvas.label_shape in 1 undo step
    const pastBeforeClear = store.getState().past.length;
    const syncPlain = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: EPSON_24_CAPS,
      profile: EPSON_24_PROFILE,
      mediaWidthMm: 24,
      pristine: false,
    });
    expect(syncPlain?.changed).toBe(true);
    expect("label_shape" in (syncPlain?.patch ?? {})).toBe(true);
    expect(syncPlain?.patch.label_shape).toBeUndefined();
    if (!syncPlain) throw new Error("Expected syncPlain");
    store.getState().applyDevicePaperSync(syncPlain.patch);
    expect(store.getState().past.length).toBe(pastBeforeClear + 1);
    expect(store.getState().document.canvas.label_shape).toBeUndefined();
    expect("label_shape" in store.getState().document.canvas).toBe(false);

    store.getState().undo();
    expect(store.getState().document.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });
  });
});
