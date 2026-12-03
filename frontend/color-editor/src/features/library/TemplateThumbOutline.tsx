import type { ReactNode } from "react";
import type { UnifiedTemplateMeta } from "../../assets/unified-catalog.ts";

const INK = "#242424";
const MID = "#8A8886";
const BAR = "#767676";
const TAIL_FILL = "#D9DCE1";

/** Share of the self-laminating label's cross span that takes print; the rest is clear film. */
const SELF_LAMINATING_PRINT_RATIO = 0.47;

/** The media outline of a template placeholder and the horizontal extent it needs. */
export interface MonoOutline {
  /** Left edge of the view in mm; negative when a leading tail sits before the canvas. */
  readonly viewX: number;
  /** Width of the view in mm, including tails outside the canvas. */
  readonly viewW: number;
  readonly body: ReactNode;
  /** True when `body` already places the text bars, so the generic ones are left out. */
  readonly ownsContent: boolean;
}

function plain(w: number, body: ReactNode, ownsContent = false): MonoOutline {
  return { viewX: 0, viewW: w, body, ownsContent };
}

function dashedLine(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  strokeW: number,
  part?: string,
) {
  return (
    <line
      data-part={part}
      x1={x1}
      y1={y1}
      x2={x2}
      y2={y2}
      stroke={MID}
      strokeWidth={strokeW * 0.7}
      strokeDasharray={`${String(strokeW * 2.2)} ${String(strokeW * 1.5)}`}
    />
  );
}

/** Two text bars, left aligned; `upsideDown` turns them round as on the back of a fold. */
function panelBars(x: number, y: number, w: number, h: number, upsideDown = false) {
  const bars = (
    <>
      <rect x={x} y={y + h * 0.12} width={w * 0.72} height={h * 0.38} rx={0.4} fill={INK} />
      <rect x={x} y={y + h * 0.62} width={w * 0.5} height={h * 0.26} rx={0.4} fill={BAR} />
    </>
  );
  if (!upsideDown) return bars;
  return (
    <g data-part="back" transform={`rotate(180 ${String(x + w / 2)} ${String(y + h / 2)})`}>
      {bars}
    </g>
  );
}

function faceRect(w: number, h: number, strokeW: number, rx: number) {
  return (
    <rect
      x={strokeW / 2}
      y={strokeW / 2}
      width={w - strokeW}
      height={h - strokeW}
      rx={rx}
      fill="#FFFFFF"
      stroke={INK}
      strokeWidth={strokeW}
    />
  );
}

/** Horizontal centre fold with the front above and the upside-down back below. */
function foldedPanels(w: number, h: number, strokeW: number, pad: number) {
  const panelH = (h / 2 - pad - strokeW) * 0.9;
  return (
    <>
      {dashedLine(strokeW * 2, h / 2, w - strokeW * 2, h / 2, strokeW, "fold")}
      {panelBars(pad, pad, w - pad * 2, panelH)}
      {panelBars(pad, h - pad - panelH, w - pad * 2, panelH, true)}
    </>
  );
}

function tailRect(
  side: "leading" | "trailing",
  x: number,
  y: number,
  width: number,
  height: number,
  rx: number,
  strokeW: number,
) {
  return (
    <rect
      data-part="tail"
      data-side={side}
      x={x}
      y={y}
      width={width}
      height={height}
      rx={rx}
      fill={TAIL_FILL}
      stroke={MID}
      strokeWidth={strokeW * 0.9}
    />
  );
}

function priceTagOutline(w: number, h: number, strokeW: number, pad: number): MonoOutline {
  // Round-ended slots cut in from both side edges; the fold crosses the bridge between them.
  const x0 = strokeW / 2;
  const x1 = w - strokeW / 2;
  const y0 = strokeW / 2;
  const y1 = h - strokeW / 2;
  const r = Math.min(w, h) * 0.1;
  const top = h * 0.33;
  const bottom = h * 0.67;
  const depth = w * 0.26;
  const a = (bottom - top) / 2;
  const n = (v: number) => String(+v.toFixed(2));
  const d =
    `M${n(x0 + r)} ${n(y0)}H${n(x1 - r)}Q${n(x1)} ${n(y0)} ${n(x1)} ${n(y0 + r)}` +
    `V${n(top)}H${n(w - depth + a)}A${n(a)} ${n(a)} 0 0 0 ${n(w - depth + a)} ${n(bottom)}H${n(x1)}` +
    `V${n(y1 - r)}Q${n(x1)} ${n(y1)} ${n(x1 - r)} ${n(y1)}H${n(x0 + r)}Q${n(x0)} ${n(y1)} ${n(x0)} ${n(y1 - r)}` +
    `V${n(bottom)}H${n(depth - a)}A${n(a)} ${n(a)} 0 0 0 ${n(depth - a)} ${n(top)}H${n(x0)}` +
    `V${n(y0 + r)}Q${n(x0)} ${n(y0)} ${n(x0 + r)} ${n(y0)}Z`;
  const panelH = top - pad * 0.9;
  const inset = pad + r * 0.6;
  return plain(
    w,
    <>
      <path
        data-part="notched-outline"
        d={d}
        fill="#FFFFFF"
        stroke={INK}
        strokeWidth={strokeW}
        strokeLinejoin="round"
      />
      {dashedLine(depth + strokeW, h / 2, w - depth - strokeW, h / 2, strokeW, "fold")}
      {panelBars(inset, pad * 0.45, w - inset * 2, panelH)}
      {panelBars(inset, h - pad * 0.45 - panelH, w - inset * 2, panelH, true)}
    </>,
    true,
  );
}

function flagOutline(w: number, h: number, strokeW: number, pad: number): MonoOutline {
  // Folded flag face on the canvas; the narrow wrap tail runs off its trailing (right) edge.
  const tailW = h * 0.39;
  const tailL = w * 0.45;
  return {
    viewX: 0,
    viewW: w + tailL,
    ownsContent: true,
    body: (
      <>
        {tailRect("trailing", w - strokeW, (h - tailW) / 2, tailL, tailW, tailW * 0.25, strokeW)}
        {faceRect(w, h, strokeW, Math.min(w, h) * 0.14)}
        {foldedPanels(w, h, strokeW, pad)}
      </>
    ),
  };
}

function wristbandOutline(w: number, h: number, strokeW: number, pad: number): MonoOutline {
  // Printed panel between a long leading strap and a short adhesive tail; no holes.
  const tailW = h * 0.62;
  const ty = (h - tailW) / 2;
  const lead = w * 0.18;
  const trail = w * 0.09;
  const innerW = w - pad * 4;
  const innerH = h - pad * 2;
  return {
    viewX: -lead,
    viewW: w + lead + trail,
    ownsContent: true,
    body: (
      <>
        {tailRect("leading", -lead, ty, lead + strokeW, tailW, tailW / 2, strokeW)}
        {tailRect("trailing", w - strokeW, ty, trail, tailW, strokeW, strokeW)}
        {dashedLine(
          w + trail * 0.45,
          ty + strokeW,
          w + trail * 0.45,
          ty + tailW - strokeW,
          strokeW,
        )}
        {faceRect(w, h, strokeW, h * 0.18)}
        <rect
          x={pad * 2}
          y={pad + innerH * 0.14}
          width={innerW * 0.6}
          height={innerH * 0.3}
          rx={0.4}
          fill={INK}
        />
        <rect
          x={pad * 2}
          y={pad + innerH * 0.6}
          width={innerW * 0.4}
          height={innerH * 0.2}
          rx={0.4}
          fill={BAR}
        />
      </>
    ),
  };
}

function selfLaminatingOutline(w: number, h: number, strokeW: number, pad: number): MonoOutline {
  // Print on the upper part; the lower part is clear film that wraps over it.
  const split = h * SELF_LAMINATING_PRINT_RATIO;
  return plain(
    w,
    <>
      {faceRect(w, h, strokeW, Math.min(w, h) * 0.05)}
      <g data-part="laminate">
        <rect
          x={strokeW}
          y={split}
          width={w - strokeW * 2}
          height={h - split - strokeW}
          fill="#F3F4F6"
        />
        {[0.15, 0.35, 0.55, 0.75].map((f) => (
          <line
            key={`sheen-${String(f)}`}
            x1={w * f}
            y1={h - strokeW * 2}
            x2={w * f + (h - split) * 0.4}
            y2={split + strokeW * 1.5}
            stroke={MID}
            strokeWidth={strokeW * 0.6}
          />
        ))}
      </g>
      {dashedLine(strokeW, split, w - strokeW, split, strokeW)}
      {panelBars(pad, pad * 0.6, w - pad * 2, split - pad)}
    </>,
    true,
  );
}

function timerBadge(w: number, h: number, strokeW: number) {
  const r = Math.min(w, h) * 0.17;
  const cx = w - r - strokeW * 2;
  const cy = h - r - strokeW * 2;
  return (
    <g data-part="timer">
      <circle cx={cx} cy={cy} r={r} fill="#FFFFFF" stroke={INK} strokeWidth={strokeW * 1.2} />
      <path
        d={`M${String(cx)} ${String(cy - r * 0.6)}V${String(cy)}L${String(cx + r * 0.45)} ${String(cy + r * 0.28)}`}
        fill="none"
        stroke={INK}
        strokeWidth={strokeW * 1.2}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </g>
  );
}

/** Draws the media outline of a template placeholder from its media shape and kinds. */
export function renderMonoOutline(
  w: number,
  h: number,
  strokeW: number,
  meta: UnifiedTemplateMeta,
): MonoOutline {
  const shape = meta.mediaShape;
  const isCd = meta.mediaKinds?.includes("cd_dvd") ?? false;
  const pad = Math.min(w, h) * 0.12;
  if (shape === "round" || isCd) {
    const r = Math.min(w, h) / 2 - strokeW / 2;
    return plain(
      w,
      <>
        <circle
          cx={w / 2}
          cy={h / 2}
          r={Math.max(2, r)}
          fill="#FFFFFF"
          stroke={INK}
          strokeWidth={strokeW}
        />
        {isCd && (
          <circle
            data-part="hole"
            cx={w / 2}
            cy={h / 2}
            r={Math.max(1.2, r * 0.36)}
            fill="#F3F4F6"
            stroke={MID}
            strokeWidth={strokeW * 0.75}
            strokeDasharray={`${String(strokeW * 2)} ${String(strokeW * 1.4)}`}
          />
        )}
      </>,
    );
  }
  if (shape === "oval") {
    return plain(
      w,
      <ellipse
        cx={w / 2}
        cy={h / 2}
        rx={Math.max(2, w / 2 - strokeW / 2)}
        ry={Math.max(2, h / 2 - strokeW / 2)}
        fill="#FFFFFF"
        stroke={INK}
        strokeWidth={strokeW}
      />,
    );
  }
  if (shape === "price_tag") return priceTagOutline(w, h, strokeW, pad);
  if (shape === "flag") return flagOutline(w, h, strokeW, pad);
  if (shape === "wristband") return wristbandOutline(w, h, strokeW, pad);
  if (shape === "self_laminating") return selfLaminatingOutline(w, h, strokeW, pad);
  if (shape === "glasses") {
    return plain(
      w,
      <>
        {faceRect(w, h, strokeW, Math.min(w, h) * 0.08)}
        {foldedPanels(w, h, strokeW, pad)}
      </>,
      true,
    );
  }
  const rx = meta.dieCutSizeMm ? Math.min(w, h) * 0.14 : Math.min(w, h) * 0.05;
  return plain(
    w,
    <>
      {faceRect(w, h, strokeW, rx)}
      {shape === "folder" &&
        dashedLine(strokeW * 2, h * 0.5, w - strokeW * 2, h * 0.5, strokeW, "fold")}
      {shape === "self_expiring" && timerBadge(w, h, strokeW)}
    </>,
  );
}
