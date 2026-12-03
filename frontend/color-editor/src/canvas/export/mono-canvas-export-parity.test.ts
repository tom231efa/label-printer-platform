import { spawn } from "node:child_process";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { build, type Plugin } from "vite";
import { describe, expect, it } from "vitest";

const VIRTUAL_ENTRY_ID = "virtual:unified-canvas-export-parity-entry";
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

interface CaseResult {
  readonly id: string;
  readonly width: number;
  readonly height: number;
  readonly diffPixels: number;
  readonly diffBytes: number;
  readonly maxChannelDelta: number;
  readonly mono1BitDiffPixels: number;
  readonly firstDiff: unknown;
  readonly metrics: Record<string, number | boolean>;
}

async function bundleStageAndExportForChromium(): Promise<string> {
  const pkgRoot = resolve(import.meta.dirname, "../../..");
  const webRoot = resolve(pkgRoot, "../../web");
  const modelPath = resolve(pkgRoot, "src/model/index.ts");
  const exportPath = resolve(pkgRoot, "src/canvas/export/index.ts");
  const stagePath = resolve(pkgRoot, "src/canvas/UnifiedStageCanvas.tsx");
  const nodePath = resolve(pkgRoot, "src/canvas/nodes/UnifiedObjectNode.tsx");
  const catalogPath = resolve(pkgRoot, "src/assets/unified-catalog.ts");
  const imageCachePath = resolve(pkgRoot, "src/canvas/image-cache.ts");

  const entrySource = [
    'import React from "react";',
    'import { createRoot } from "react-dom/client";',
    'import Konva from "konva";',
    `import * as model from ${JSON.stringify(modelPath)};`,
    `import { exportUnifiedPage } from ${JSON.stringify(exportPath)};`,
    `import { UnifiedStageCanvas } from ${JSON.stringify(stagePath)};`,
    `import { UnifiedObjectNode } from ${JSON.stringify(nodePath)};`,
    `import { createUnifiedAssetRegistry, UNIFIED_FRAMES, UNIFIED_STICKERS } from ${JSON.stringify(catalogPath)};`,
    `import { ImageCache } from ${JSON.stringify(imageCachePath)};`,
    "globalThis.__STAGE_EXPORT_PARITY__ = {",
    "  React,",
    "  createRoot,",
    "  Konva,",
    "  model,",
    "  exportUnifiedPage,",
    "  UnifiedStageCanvas,",
    "  UnifiedObjectNode,",
    "  createUnifiedAssetRegistry,",
    "  UNIFIED_FRAMES,",
    "  UNIFIED_STICKERS,",
    "  ImageCache,",
    "};",
  ].join("\n");

  const virtualPlugin: Plugin = {
    name: "virtual-stage-export-parity",
    resolveId(id) {
      if (id === VIRTUAL_ENTRY_ID) return RESOLVED_VIRTUAL_ID;
      return null;
    },
    load(id) {
      if (id === RESOLVED_VIRTUAL_ID) return entrySource;
      return null;
    },
  };

  const output = await build({
    configFile: false,
    mode: "production",
    logLevel: "silent",
    root: pkgRoot,
    plugins: [virtualPlugin],
    resolve: {
      alias: {
        "@mono": webRoot,
      },
    },
    build: {
      write: false,
      minify: false,
      sourcemap: false,
      target: "es2022",
      rolldownOptions: {
        input: VIRTUAL_ENTRY_ID,
        output: {
          format: "es",
          codeSplitting: false,
        },
      },
    },
  });

  const outputs = Array.isArray(output) ? output : [output];
  for (const item of outputs) {
    if ("output" in item) {
      for (const chunk of item.output) {
        if (chunk.type === "chunk" && chunk.isEntry) {
          return chunk.code;
        }
      }
    }
  }
  throw new Error("Failed to build stage/export parity bundle");
}

function buildChromiumRunnerSource(harnessUrl: string): string {
  return `
import { createPixelParitySession } from ${JSON.stringify(harnessUrl)};

async function readStdin() {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString("utf8");
}

const bundleCode = await readStdin();
const session = await createPixelParitySession();

const pageErrors = [];
try {
  session.page.on("pageerror", (e) => pageErrors.push(String(e)));
  session.page.on("console", (m) => {
    if (m.type() === "error") pageErrors.push("console.error: " + m.text());
  });
  await session.page.addScriptTag({ type: "module", content: bundleCode });
  await session.page.waitForFunction(() => Boolean(globalThis.__STAGE_EXPORT_PARITY__));

  const results = await session.page.evaluate(async () => {
    const lib = globalThis.__STAGE_EXPORT_PARITY__;
    const {
      React,
      createRoot,
      Konva,
      model,
      exportUnifiedPage,
      UnifiedStageCanvas,
      UnifiedObjectNode,
      createUnifiedAssetRegistry,
      UNIFIED_FRAMES,
      UNIFIED_STICKERS,
      ImageCache,
    } = lib;

    Konva.pixelRatio = 1;
    const assets = createUnifiedAssetRegistry();
    const DPI = 254;
    const PX_PER_MM = DPI / 25.4; // exact 10 px/mm

    function makeGradientDataUrl(w, h) {
      const c = document.createElement("canvas");
      c.width = w;
      c.height = h;
      const ctx = c.getContext("2d");
      const img = ctx.createImageData(w, h);
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          const i = (y * w + x) * 4;
          img.data[i] = Math.round((x / Math.max(1, w - 1)) * 255);
          img.data[i + 1] = Math.round((y / Math.max(1, h - 1)) * 255);
          img.data[i + 2] = 128;
          img.data[i + 3] = 255;
        }
      }
      ctx.putImageData(img, 0, 0);
      return c.toDataURL("image/png");
    }

    function diffImageData(a, b, width, height) {
      let diffPixels = 0;
      let diffBytes = 0;
      let maxChannelDelta = 0;
      let mono1BitDiffPixels = 0;
      let firstDiff = null;
      const total = width * height * 4;
      for (let p = 0, off = 0; off < total; p++, off += 4) {
        const dr = Math.abs(a[off] - b[off]);
        const dg = Math.abs(a[off + 1] - b[off + 1]);
        const db = Math.abs(a[off + 2] - b[off + 2]);
        const da = Math.abs(a[off + 3] - b[off + 3]);
        const aMono = (a[off] * 2126 + a[off + 1] * 7152 + a[off + 2] * 722 + 5000) / 10000 < 128 ? 0 : 255;
        const bMono = (b[off] * 2126 + b[off + 1] * 7152 + b[off + 2] * 722 + 5000) / 10000 < 128 ? 0 : 255;
        if (aMono !== bMono) mono1BitDiffPixels++;
        if (dr || dg || db || da) {
          diffPixels++;
          if (dr) diffBytes++;
          if (dg) diffBytes++;
          if (db) diffBytes++;
          if (da) diffBytes++;
          const m = Math.max(dr, dg, db, da);
          if (m > maxChannelDelta) maxChannelDelta = m;
          if (!firstDiff) {
            firstDiff = {
              x: p % width,
              y: Math.floor(p / width),
              stage: [a[off], a[off + 1], a[off + 2], a[off + 3]],
              exported: [b[off], b[off + 1], b[off + 2], b[off + 3]],
            };
          }
        }
      }
      return { diffPixels, diffBytes, maxChannelDelta, mono1BitDiffPixels, firstDiff };
    }

    function countNonWhiteInRect(rgba, width, rx, ry, rw, rh) {
      let count = 0;
      for (let y = ry; y < ry + rh; y++) {
        for (let x = rx; x < rx + rw; x++) {
          const off = (y * width + x) * 4;
          if (rgba[off] < 250 || rgba[off + 1] < 250 || rgba[off + 2] < 250) {
            count++;
          }
        }
      }
      return count;
    }

    function countDarkInRect(rgba, width, rx, ry, rw, rh) {
      let count = 0;
      for (let y = ry; y < ry + rh; y++) {
        for (let x = rx; x < rx + rw; x++) {
          const off = (y * width + x) * 4;
          if (rgba[off] < 64 && rgba[off + 1] < 64 && rgba[off + 2] < 64) {
            count++;
          }
        }
      }
      return count;
    }

    function countPureWhiteInRect(rgba, width, rx, ry, rw, rh) {
      let count = 0;
      for (let y = ry; y < ry + rh; y++) {
        for (let x = rx; x < rx + rw; x++) {
          const off = (y * width + x) * 4;
          if (rgba[off] >= 250 && rgba[off + 1] >= 250 && rgba[off + 2] >= 250) {
            count++;
          }
        }
      }
      return count;
    }

    async function renderStagePixels(doc) {
      const wPx = Math.round(doc.canvas.width_mm * PX_PER_MM);
      const hPx = Math.round(doc.canvas.height_mm * PX_PER_MM);
      const host = document.createElement("div");
      host.style.position = "fixed";
      host.style.left = "0";
      host.style.top = "0";
      host.style.width = wPx + "px";
      host.style.height = hPx + "px";
      document.body.appendChild(host);

      const imageCache = new ImageCache();
      let pendingLoads = 0;
      const onImageLoaded = () => {
        pendingLoads = Math.max(0, pendingLoads - 1);
      };
      for (const o of doc.objects) {
        if (o.type === "image") pendingLoads++;
      }

      const stagesBefore = Konva.stages.length;
      const root = createRoot(host);
      const element = React.createElement(UnifiedStageCanvas, {
        document: doc,
        selectedIds: [],
        width: wPx,
        height: hPx,
        pxPerMm: PX_PER_MM,
        viewport: { panX: 0, panY: 0, zoom: 1 },
        autoFitOnMount: false,
        showRulers: false,
        showGrid: false,
        showMargins: false,
        showSafeArea: false,
        showGuides: false,
        assets,
        renderObjectNode: (nodeProps) =>
          React.createElement(UnifiedObjectNode, {
            object: nodeProps.object,
            colorMode: doc.color_mode,
            pxPerMm: nodeProps.pxPerMm,
            interactive: false,
            groups: doc.groups,
            assets,
            imageCache,
            dpi: doc.canvas.dpi,
            allObjects: doc.objects,
            tableGroups: doc.table_groups,
            onImageLoaded,
            onSelect: () => {},
            onDragStart: () => {},
            onDragMove: () => {},
            onDragEnd: () => {},
            registerNodeRef: nodeProps.registerNodeRef,
          }),
      });
      root.render(element);

      // Wait for React render + any async inline image decode + Konva draw
      const deadline = Date.now() + 4000;
      while (Date.now() < deadline) {
        await new Promise((r) => requestAnimationFrame(r));
        await new Promise((r) => setTimeout(r, 20));
        const stage = Konva.stages[stagesBefore];
        const canvases = host.querySelectorAll("canvas");
        if ((stage || canvases.length >= 2) && pendingLoads === 0) break;
      }
      await new Promise((r) => requestAnimationFrame(r));
      await new Promise((r) => setTimeout(r, 60));

      const stage = Konva.stages[stagesBefore];
      const composite = document.createElement("canvas");
      composite.width = wPx;
      composite.height = hPx;
      const cctx = composite.getContext("2d", { willReadFrequently: true });
      cctx.fillStyle = "#FFFFFF";
      cctx.fillRect(0, 0, wPx, hPx);

      if (stage) {
        stage.batchDraw();
        const bgLayer = stage.findOne(".unified-background-layer");
        const contentLayer = stage.findOne(".unified-content-layer");
        bgLayer.draw();
        contentLayer.draw();
        cctx.drawImage(bgLayer.getNativeCanvasElement(), 0, 0);
        cctx.drawImage(contentLayer.getNativeCanvasElement(), 0, 0);
      } else {
        const canvases = [...host.querySelectorAll("canvas")];
        if (canvases.length < 2) {
          throw new Error("Stage canvas not mounted (canvases=" + canvases.length + ", html=" + host.innerHTML.slice(0, 200) + ")");
        }
        // Layer 0 = unified-background-layer, Layer 1 = unified-content-layer
        cctx.drawImage(canvases[0], 0, 0);
        cctx.drawImage(canvases[1], 0, 0);
      }
      const rgba = cctx.getImageData(0, 0, wPx, hPx).data;

      root.unmount();
      host.remove();
      return { width: wPx, height: hPx, rgba };
    }

    async function renderExportPixels(doc) {
      const res = await exportUnifiedPage(
        doc,
        { rasterizeMonochrome: false, encodePng: false },
        { now: new Date("2026-06-15T09:30:00Z") },
        { assets, imageCache: new ImageCache() },
      );
      const ctx = res.canvas.getContext("2d", { willReadFrequently: true });
      return {
        width: res.widthPx,
        height: res.heightPx,
        rgba: ctx.getImageData(0, 0, res.widthPx, res.heightPx).data,
      };
    }

    async function compareCase(id, doc, extraMetricsFn) {
      await document.fonts?.ready;
      const stageOut = await renderStagePixels(doc);
      const exportOut = await renderExportPixels(doc);
      if (stageOut.width !== exportOut.width || stageOut.height !== exportOut.height) {
        throw new Error(id + " size mismatch: " + stageOut.width + "x" + stageOut.height + " vs " + exportOut.width + "x" + exportOut.height);
      }
      const diff = diffImageData(stageOut.rgba, exportOut.rgba, stageOut.width, stageOut.height);
      const metrics = extraMetricsFn ? extraMetricsFn(stageOut.rgba, exportOut.rgba, stageOut.width, stageOut.height) : {};
      return {
        id,
        width: stageOut.width,
        height: stageOut.height,
        diffPixels: diff.diffPixels,
        diffBytes: diff.diffBytes,
        maxChannelDelta: diff.maxChannelDelta,
        mono1BitDiffPixels: diff.mono1BitDiffPixels,
        firstDiff: diff.firstDiff,
        metrics,
      };
    }

    const out = [];

    // 1) P-02: Per-image monochrome settings vs default
    const gradUrl = makeGradientDataUrl(120, 80);
    const makeP02Doc = (imageSettings) => {
      const doc = model.createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 30, heightMm: 20, dpi: DPI });
      doc.objects = [{
        id: "img-p02",
        type: "image",
        name: "P02 Image",
        parent_id: null,
        x_mm: 3,
        y_mm: 2,
        width_mm: 24,
        height_mm: 16,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        asset_id: null,
        inline_source: gradUrl,
        inline_original: null,
        natural_width: 120,
        natural_height: 80,
        fit: "stretch",
        crop_rect: { x: 0, y: 0, w: 1, h: 1 },
        trim_shape: "rectangle",
        transparent_bg: false,
        filter: model.createDefaultImageFilter(),
        bicolor_mode: "dither",
        image_settings: imageSettings,
      }];
      return doc;
    };
    const p02DefaultExport = await renderExportPixels(makeP02Doc(null));
    const p02CustomDoc = makeP02Doc({
      ...model.createDefaultMonoImageSettings(),
      algorithm: "bayer",
      invert: true,
      brightness: 0.1,
      contrast: 1.4,
    });
    out.push(
      await compareCase("p02-per-image-mono", p02CustomDoc, (_stageRgba, exportRgba, w, h) => ({
        diffFromDefault: diffImageData(p02DefaultExport.rgba, exportRgba, w, h).diffPixels,
      })),
    );

    // 2) P-05: Monochrome page_frame + overlaid white shape AND inverted text (0 black bleed-through)
    const p05Doc = model.createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 50, heightMm: 24, dpi: DPI });
    const monoFrame = UNIFIED_FRAMES.find((f) => f.id === "single") || UNIFIED_FRAMES.find((f) => f.kind === "mono") || UNIFIED_FRAMES[0];
    p05Doc.page_frame = {
      frame_id: monoFrame.id,
      primary_color: "#000000",
      secondary_color: "#FFFFFF",
      inset_mm: 1,
      stroke_scale: 1.5,
    };
    p05Doc.objects = [
      // White-filled rectangle spanning right across the top-left corner of the black page_frame
      {
        id: "white-cover",
        type: "shape",
        name: "White Cover",
        parent_id: null,
        x_mm: 0.2,
        y_mm: 0.2,
        width_mm: 14,
        height_mm: 10,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        shape_kind: "rect",
        radius_mm: 0,
        sides: 4,
        star: false,
        star_ratio: 50,
        arc_kind: "pie",
        start_angle: 0,
        end_angle: 270,
        fill_color: "#FFFFFF",
        fill_pattern: "solid",
        stroke_color: "none",
        stroke_width_mm: 0,
        line_style: "solid",
        dash: [],
      },
      // Inverted text (black box + white glyphs) overlapping the TOP frame border (y=10px)
      // so white glyph strokes cross directly over the black page_frame border.
      {
        id: "inv-text",
        type: "text",
        name: "Inverted Text",
        parent_id: null,
        x_mm: 18,
        y_mm: 0.2,
        width_mm: 24,
        height_mm: 7.5,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        content: "HELLO",
        font_family: "DejaVu Sans",
        font_size_mm: 5.5,
        bold: true,
        italic: false,
        underline: false,
        double_underline: false,
        strike: false,
        double_strike: false,
        align: "center",
        valign: "middle",
        baseline: "standard",
        vertical: false,
        line_height: 1.1,
        letter_spacing_mm: 0,
        text_scale_x: 1,
        text_scale_y: 1,
        text_path: "straight",
        arc_degrees: 120,
        arc_radius_mm: 12,
        text_box_mode: "fixed_frame",
        wrap_text: false,
        fix_frame_size: true,
        keep_aspect: true,
        drag_box: null,
        thousand_sep: false,
        color: "#000000",
        invert_text: true,
        background_fill: "solid",
        background_color: "#000000",
        mono_effect: "none",
        outline_width_mm: 0.3,
        color_deco: {
          style: "none",
          stroke_color: "#FFFFFF",
          stroke_width_mm: 0,
          shadow_color: "#000000",
          shadow_opacity: 0.35,
          shadow_blur_mm: 0,
          shadow_offset_x_mm: 0,
          shadow_offset_y_mm: 0,
        },
      },
    ];
    out.push(
      await compareCase("p05-page-frame-occlusion", p05Doc, (_stageRgba, exportRgba, w) => ({
        // Inside white-cover (covering frame corner at margin 1mm + inset 1mm = 20px): must have 0 black bleed-through!
        whiteCoverNonWhitePx: countNonWhiteInRect(exportRgba, w, 5, 5, 130, 90),
        // Uncovered right frame border (outer edge at 50 - 1 - 1 = 48mm = 480px, stroke ~474..480px): must have visible dark frame pixels!
        frameBorderDarkPx: countDarkInRect(exportRgba, w, 470, 40, 14, 120),
        // Along the exact top frame line row (y=20..28px) inside inverted text (x=185..415):
        // white glyph strokes must remain purely white (not punched through by black frame line!)
        invertTextBorderRowWhitePx: countPureWhiteInRect(exportRgba, w, 185, 20, 230, 14),
        invertTextWhiteGlyphPx: countPureWhiteInRect(exportRgba, w, 185, 5, 230, 68),
        invertTextDarkBgPx: countDarkInRect(exportRgba, w, 185, 5, 230, 68),
      })),
    );

    // 3) P-25: Downgraded monochrome sticker z-order under white rect (normal + mirrored)
    const stickerDef = UNIFIED_STICKERS[0];
    const makeP25Doc = (mirrorOutput) => {
      const doc = model.createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 40, heightMm: 24, dpi: DPI });
      doc.mirror_output = mirrorOutput;
      doc.page_frame = {
        frame_id: monoFrame.id,
        primary_color: "#FF0000",
        secondary_color: "#00AAFF",
        inset_mm: 1,
        stroke_scale: 1,
      };
      doc.objects = [
        {
          id: "stk-under",
          type: "sticker",
          name: "Downgraded Sticker",
          parent_id: null,
          x_mm: 6,
          y_mm: 4,
          width_mm: 16,
          height_mm: 16,
          rotation_deg: 0,
          flip_x: false,
          flip_y: false,
          opacity: 1,
          visible: true,
          locked: false,
          sticker_id: stickerDef.id,
          palette_overrides: { primary: "#FF2200", secondary: "#0099FF" },
        },
        {
          id: "rect-cover-sticker",
          type: "shape",
          name: "Covering White Rect",
          parent_id: null,
          x_mm: 10,
          y_mm: 7,
          width_mm: 12,
          height_mm: 10,
          rotation_deg: 0,
          flip_x: false,
          flip_y: false,
          opacity: 1,
          visible: true,
          locked: false,
          shape_kind: "rect",
          radius_mm: 0,
          sides: 4,
          star: false,
          star_ratio: 50,
          arc_kind: "pie",
          start_angle: 0,
          end_angle: 270,
          fill_color: "#FFFFFF",
          fill_pattern: "solid",
          stroke_color: "none",
          stroke_width_mm: 0,
          line_style: "solid",
          dash: [],
        },
      ];
      return doc;
    };
    out.push(
      await compareCase("p25-mono-sticker-zorder", makeP25Doc(false), (_stageRgba, exportRgba, w) => ({
        // Inside white rect covering sticker (x=105..215, y=75..165): must be 100% pure white (0 sticker bleed)
        coverRectNonWhitePx: countNonWhiteInRect(exportRgba, w, 105, 75, 110, 90),
        // Exposed left side of sticker (x=60..98, y=40..195): must have dark sticker pixels
        exposedStickerDarkPx: countDarkInRect(exportRgba, w, 60, 40, 38, 155),
      })),
    );
    out.push(
      await compareCase("p25-mono-sticker-mirrored", makeP25Doc(true), (_stageRgba, exportRgba, w) => ({
        // Mirrored cover rect spans x = 400 - 220 = 180 to 400 - 100 = 300
        mirroredCoverRectNonWhitePx: countNonWhiteInRect(exportRgba, w, 185, 75, 110, 90),
      })),
    );

    // 4) Star ratio 44 with stroke: both unified (no legacy flag) and migrated (legacy_star_stroke: true)
    // in BOTH full_color and monochrome!
    const makeStarDoc = (colorMode, legacyStarStroke) => {
      const doc = model.createDefaultUnifiedDocument({ colorMode, widthMm: 30, heightMm: 30, dpi: DPI });
      doc.canvas.bleed_mm = 0;
      doc.objects = [{
        id: "star-44",
        type: "shape",
        name: "Star 44",
        parent_id: null,
        x_mm: 5,
        y_mm: 5,
        width_mm: 20,
        height_mm: 20,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        shape_kind: "polygon",
        radius_mm: 0,
        sides: 5,
        star: true,
        star_ratio: 44,
        ...(legacyStarStroke ? { legacy_star_stroke: true } : {}),
        arc_kind: "pie",
        start_angle: 0,
        end_angle: 270,
        fill_color: colorMode === "monochrome" ? "#FFFFFF" : "#F1C40F",
        fill_pattern: "solid",
        stroke_color: "#000000",
        stroke_width_mm: 1.2,
        line_style: "solid",
        dash: [],
      }];
      return doc;
    };
    out.push(await compareCase("star44-unified-fullcolor", makeStarDoc("full_color", false)));
    out.push(await compareCase("star44-unified-monochrome", makeStarDoc("monochrome", false)));
    out.push(await compareCase("star44-legacy-fullcolor", makeStarDoc("full_color", true)));
    out.push(await compareCase("star44-legacy-monochrome", makeStarDoc("monochrome", true)));

    return out;
  });

  process.stdout.write(JSON.stringify(results));
} catch (err) {
  if (pageErrors.length) console.error("PAGE ERRORS:\\n" + pageErrors.join("\\n"));
  throw err;
} finally {
  await session.close();
}
`;
}

function runChromiumParityInNativeNode(bundleCode: string): Promise<CaseResult[]> {
  const harnessPath = resolve(import.meta.dirname, "../../../../../tests/pixel-parity/harness.mjs");
  const runnerSource = buildChromiumRunnerSource(pathToFileURL(harnessPath).href);

  return new Promise((resolvePromise, rejectPromise) => {
    const child = spawn(process.execPath, ["--input-type=module", "-e", runnerSource], {
      cwd: resolve(import.meta.dirname, "../../../../.."),
      stdio: ["pipe", "pipe", "pipe"],
      env: process.env,
    });
    const stdoutChunks: Buffer[] = [];
    const stderrChunks: Buffer[] = [];
    child.stdout.on("data", (chunk: Buffer) => stdoutChunks.push(chunk));
    child.stderr.on("data", (chunk: Buffer) => stderrChunks.push(chunk));
    child.on("error", rejectPromise);
    child.on("close", (code) => {
      const stdout = Buffer.concat(stdoutChunks).toString("utf8");
      const stderr = Buffer.concat(stderrChunks).toString("utf8");
      if (code !== 0) {
        rejectPromise(
          new Error(`Canvas/export parity runner exited ${String(code)}:\n${stderr || stdout}`),
        );
        return;
      }
      try {
        resolvePromise(JSON.parse(stdout) as CaseResult[]);
      } catch (error) {
        rejectPromise(
          new Error(`Failed to parse parity JSON: ${String(error)}\n${stdout}\n${stderr}`),
        );
      }
    });
    child.stdin.end(bundleCode, "utf8");
  });
}

describe("Real Chromium stage-canvas vs export pixel parity (P-02, P-05, P-25, star_ratio=44)", () => {
  it("matches Konva UnifiedStageCanvas pixels with exportUnifiedPage across all monochrome & star scenarios", async () => {
    const bundleCode = await bundleStageAndExportForChromium();
    const results = await runChromiumParityInNativeNode(bundleCode);

    const byId = new Map(results.map((r) => [r.id, r]));
    const summary = results
      .map(
        (r) =>
          `${r.id}: diff=${String(r.diffPixels)}px maxDelta=${String(r.maxChannelDelta)} mono1BitDiff=${String(r.mono1BitDiffPixels)}px firstDiff=${JSON.stringify(r.firstDiff)} metrics=${JSON.stringify(r.metrics)}`,
      )
      .join("\n");

    const exactZeroIds = [
      "p02-per-image-mono",
      "p05-page-frame-occlusion",
      "star44-unified-fullcolor",
      "star44-unified-monochrome",
      "star44-legacy-fullcolor",
      "star44-legacy-monochrome",
    ];
    for (const id of exactZeroIds) {
      const r = byId.get(id);
      expect(r, `Missing case ${id}`).toBeDefined();
      expect(r?.diffPixels, `\n${summary}\nFailed on ${id}`).toBe(0);
      expect(r?.mono1BitDiffPixels, `\n${summary}\n1-bit diff on ${id}`).toBe(0);
    }

    // P-02: per-image monochrome settings measurably change pixels relative to default
    expect(byId.get("p02-per-image-mono")?.metrics.diffFromDefault).toBeGreaterThan(500);

    // P-05: page_frame occluded cleanly by white shape & inverted text (0 bleed-through)
    const p05 = byId.get("p05-page-frame-occlusion");
    expect(p05?.metrics.whiteCoverNonWhitePx).toBe(0);
    expect(p05?.metrics.frameBorderDarkPx).toBeGreaterThan(20);
    expect(p05?.metrics.invertTextBorderRowWhitePx).toBeGreaterThan(20);
    expect(p05?.metrics.invertTextWhiteGlyphPx).toBeGreaterThan(20);
    expect(p05?.metrics.invertTextDarkBgPx).toBeGreaterThan(100);

    // P-25: downgraded monochrome sticker respects z-order (0 pixels bleeding over covering white rect)
    // Note: Konva transparent content-layer compositing can cause ±1/255 alpha-premultiplication rounding on
    // anti-aliased diagonal sticker edges, while 1-bit monochrome output matches with 0 diff.
    const p25 = byId.get("p25-mono-sticker-zorder");
    expect(p25?.mono1BitDiffPixels, `\n${summary}`).toBe(0);
    expect(p25?.maxChannelDelta, `\n${summary}`).toBeLessThanOrEqual(1);
    expect(p25?.metrics.coverRectNonWhitePx).toBe(0);
    expect(p25?.metrics.exposedStickerDarkPx).toBeGreaterThan(20);

    // Mirrored stage flips vectors before rasterization while export flips bitmap (matches web/editor-canvas.js),
    // so only a handful of diagonal sub-pixel edge tie-breaks may differ, with 0 bleed inside cover rect.
    const p25Mirror = byId.get("p25-mono-sticker-mirrored");
    expect(p25Mirror?.mono1BitDiffPixels, `\n${summary}`).toBeLessThanOrEqual(4);
    expect(p25Mirror?.metrics.mirroredCoverRectNonWhitePx).toBe(0);
  }, 60_000);
});
