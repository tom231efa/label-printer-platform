import { BICOLOR_RED, type UnifiedDocument, type UnifiedTextDecoSpec } from "../model/index.ts";
import type {
  MonoDataView,
  MonoDataViewRow,
  PrintCapabilities,
  PrintModeProfile,
} from "../shared-mono/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildProfileForMediaOption,
  buildUnifiedMediaCatalog,
  type createUnifiedEditorStore,
} from "../store/index.ts";
import {
  EPSON_CAPS_24,
  EPSON_PROFILE_24,
  FULL_CATALOG,
} from "../store/unified-media-boundary-fixtures.ts";

export const QL_62_BICOLOR_PROFILE: PrintModeProfile = {
  id: "ql_62_bicolor",
  label: "62mm 黑红连续卷",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 696,
  tape_width_mm: 62,
  min_length_dots: 150,
  max_length_dots: 11811,
  min_margin_dots: 35,
  max_margin_dots: 35,
  margin_dots: 35,
  media_shape: "continuous",
  upright_bitmap: false,
};

export const QL_62_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  model: "QL-820NWB",
  default_mode_id: "ql_62_bicolor",
  modes: [QL_62_BICOLOR_PROFILE],
  fields: { margin_mm: { supported: false, fixed: 2.96 } },
};

export function makeColorDeco(overrides: Partial<UnifiedTextDecoSpec>): UnifiedTextDecoSpec {
  return {
    style: "outline",
    stroke_color: BICOLOR_RED,
    stroke_width_mm: 0,
    shadow_color: "#000000",
    shadow_offset_x_mm: 0,
    shadow_offset_y_mm: 0,
    shadow_blur_mm: 0,
    shadow_opacity: 1,
    ...overrides,
  };
}

export function installDeterministicCanvas2DStub() {
  const origGetContext = HTMLCanvasElement.prototype.getContext;
  const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
  const origToBlob = HTMLCanvasElement.prototype.toBlob;

  HTMLCanvasElement.prototype.getContext = function getContext(
    this: HTMLCanvasElement,
    type: string,
  ) {
    if (type !== "2d") return null;
    const ops: string[] = [];
    (this as unknown as { __drawOps?: string[] }).__drawOps = ops;
    const ctx = {
      canvas: this,
      fillStyle: "#ffffff",
      strokeStyle: "#000000",
      lineWidth: 1,
      lineJoin: "miter",
      lineCap: "butt",
      miterLimit: 10,
      globalAlpha: 1,
      imageSmoothingEnabled: true,
      font: "400 24px sans-serif",
      textBaseline: "alphabetic",
      textAlign: "left",
      shadowColor: "transparent",
      shadowBlur: 0,
      shadowOffsetX: 0,
      shadowOffsetY: 0,
      save() {
        ops.push("S");
      },
      restore() {
        ops.push("R");
      },
      scale(x: number, y: number) {
        ops.push(`sc:${x.toFixed(2)},${y.toFixed(2)}`);
      },
      translate(x: number, y: number) {
        ops.push(`tr:${x.toFixed(2)},${y.toFixed(2)}`);
      },
      rotate(r: number) {
        ops.push(`rot:${r.toFixed(3)}`);
      },
      beginPath() {},
      closePath() {},
      moveTo() {},
      lineTo() {},
      quadraticCurveTo() {},
      bezierCurveTo() {},
      ellipse() {},
      rect() {},
      arc() {},
      clip() {},
      fill() {},
      stroke() {},
      fillRect(x: number, y: number, w: number, h: number) {
        ops.push(`fr:${x.toFixed(1)},${y.toFixed(1)},${w.toFixed(1)},${h.toFixed(1)}`);
      },
      strokeRect() {},
      clearRect() {},
      drawImage() {},
      fillText(text: string, x: number, y: number) {
        ops.push(`ft:${this.font}|${text}|${x.toFixed(2)},${y.toFixed(2)}`);
      },
      strokeText(text: string, x: number, y: number) {
        ops.push(
          `st:${this.font}|${this.lineWidth.toFixed(2)}|${text}|${x.toFixed(2)},${y.toFixed(2)}`,
        );
      },
      setLineDash() {},
      setTransform() {},
      getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
      measureText(text: string) {
        const match = /(\d+(?:\.\d+)?)px/.exec(this.font);
        const fontPx = match ? Number(match[1]) : 16;
        const w = text.length * fontPx * 0.62;
        return {
          width: w,
          actualBoundingBoxLeft: 0,
          actualBoundingBoxRight: w,
          actualBoundingBoxAscent: fontPx * 0.8,
          actualBoundingBoxDescent: fontPx * 0.2,
        };
      },
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        width: w,
        height: h,
        data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255),
      }),
      putImageData() {},
    };
    return ctx as unknown as CanvasRenderingContext2D;
  } as typeof HTMLCanvasElement.prototype.getContext;

  HTMLCanvasElement.prototype.toDataURL = function toDataURL() {
    const ops = (this as unknown as { __drawOps?: string[] }).__drawOps ?? [];
    const payload = `${String(this.width)}x${String(this.height)}:${ops.join(";")}`;
    return `data:image/png;base64,${Buffer.from(payload, "utf8").toString("base64")}`;
  };

  HTMLCanvasElement.prototype.toBlob = function toBlob(cb) {
    const dataUrl = this.toDataURL();
    const b64 = dataUrl.split(",")[1] ?? "";
    cb(new Blob([Buffer.from(b64, "base64")], { type: "image/png" }));
  };

  return () => {
    HTMLCanvasElement.prototype.getContext = origGetContext;
    HTMLCanvasElement.prototype.toDataURL = origToDataURL;
    HTMLCanvasElement.prototype.toBlob = origToBlob;
  };
}

export function makeDataView(rows: readonly Record<string, string>[]): MonoDataView {
  const entries: MonoDataViewRow[] = rows.map((row, sourceIndex) => ({
    values: Object.values(row),
    sourceIndex,
    row,
    marked: false,
    visible: true,
    hidden: false,
  }));
  return {
    allRows: entries,
    visibleRows: entries,
    hiddenCount: 0,
    markedCount: 0,
    markedVisibleCount: 0,
    activeFilters: [],
    activeSorts: [],
  };
}

export function switchEpsonTapeWidth(
  store: ReturnType<typeof createUnifiedEditorStore>,
  widthMm: number,
  colorMode: UnifiedDocument["color_mode"] = "monochrome",
) {
  const curDoc = store.getState().document;
  const cat = buildUnifiedMediaCatalog({
    printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
    capabilities: EPSON_CAPS_24,
    media: { width_mm: 24, media_type: 0 },
    supplyCatalog: FULL_CATALOG,
    colorMode,
    loadedProfile: EPSON_PROFILE_24,
    doc: curDoc,
  });
  const opt = cat.options.find((o) => o.kind === "tape" && o.widthMm === widthMm);
  if (!opt) throw new Error(`expected Epson ${String(widthMm)} mm`);
  const built = buildProfileForMediaOption({
    option: opt,
    capabilities: EPSON_CAPS_24,
    baseProfile: EPSON_PROFILE_24,
    doc: curDoc,
  });
  const patch = buildCanvasPatchForMediaOption({
    doc: curDoc,
    option: opt,
    capabilities: EPSON_CAPS_24,
    loadedProfile: EPSON_PROFILE_24,
    colorMode,
  });
  return {
    res: store.getState().applyDevicePaperSync(patch, {
      recenterCrossAxis: true,
      capabilities: built.capabilities,
      profile: built.profile,
    }),
    capabilities: built.capabilities,
    profile: built.profile,
  };
}
