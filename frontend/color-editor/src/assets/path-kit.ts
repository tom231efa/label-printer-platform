/**
 * Small geometry kit used to author the asset library. Every helper returns plain SVG path data
 * made of absolute M, L, Q, C and Z commands only, so that the convex hull of the listed points
 * always contains the drawn shape (this is what the bounds tests rely on).
 */

export type Pt = readonly [number, number];

/** Formats a coordinate with at most three decimals and no trailing zeros. */
export function num(value: number): string {
  const rounded = Math.round(value * 1000) / 1000;
  return String(rounded === 0 ? 0 : rounded);
}

function pt(p: Pt): string {
  return `${num(p[0])} ${num(p[1])}`;
}

export function polar(cx: number, cy: number, r: number, deg: number): Pt {
  const a = (deg * Math.PI) / 180;
  return [cx + r * Math.cos(a), cy + r * Math.sin(a)];
}

export function rotate(points: readonly Pt[], cx: number, cy: number, deg: number): Pt[] {
  const a = (deg * Math.PI) / 180;
  const cos = Math.cos(a);
  const sin = Math.sin(a);
  return points.map(([x, y]) => {
    const dx = x - cx;
    const dy = y - cy;
    return [cx + dx * cos - dy * sin, cy + dx * sin + dy * cos] as const;
  });
}

export function translate(points: readonly Pt[], dx: number, dy: number): Pt[] {
  return points.map(([x, y]) => [x + dx, y + dy] as const);
}

/** Builds points from a flat coordinate list: `pts(10, 20, 30, 40)`. */
export function pts(...coords: number[]): Pt[] {
  const out: Pt[] = [];
  for (let i = 0; i + 1 < coords.length; i += 2) {
    out.push([coords[i] as number, coords[i + 1] as number]);
  }
  return out;
}

/** Straight polygon (or polyline when `close` is false). */
export function poly(points: readonly Pt[], close = true): string {
  if (points.length === 0) return "";
  const [first, ...rest] = points as [Pt, ...Pt[]];
  return `M${pt(first)}${rest.map((p) => `L${pt(p)}`).join("")}${close ? "Z" : ""}`;
}

export function rect(x: number, y: number, w: number, h: number): string {
  return poly(pts(x, y, x + w, y, x + w, y + h, x, y + h));
}

/**
 * Cubic Bezier segments for a circular arc from `a0` to `a1` degrees (either direction). The
 * current point must already be at the arc start; only `C` commands are returned.
 */
export function arcTo(cx: number, cy: number, r: number, a0: number, a1: number): string {
  const span = a1 - a0;
  const steps = Math.max(1, Math.ceil(Math.abs(span) / 90 - 1e-9));
  const step = span / steps;
  const k = (4 / 3) * Math.tan((step * Math.PI) / 720);
  let out = "";
  for (let i = 0; i < steps; i++) {
    const s = ((a0 + step * i) * Math.PI) / 180;
    const e = ((a0 + step * (i + 1)) * Math.PI) / 180;
    const p0: Pt = [cx + r * Math.cos(s), cy + r * Math.sin(s)];
    const p3: Pt = [cx + r * Math.cos(e), cy + r * Math.sin(e)];
    const c1: Pt = [p0[0] - k * r * Math.sin(s), p0[1] + k * r * Math.cos(s)];
    const c2: Pt = [p3[0] + k * r * Math.sin(e), p3[1] - k * r * Math.cos(e)];
    out += `C${pt(c1)} ${pt(c2)} ${pt(p3)}`;
  }
  return out;
}

export function ellipse(cx: number, cy: number, rx: number, ry: number): string {
  const k = 0.5523;
  return (
    `M${pt([cx + rx, cy])}` +
    `C${pt([cx + rx, cy + ry * k])} ${pt([cx + rx * k, cy + ry])} ${pt([cx, cy + ry])}` +
    `C${pt([cx - rx * k, cy + ry])} ${pt([cx - rx, cy + ry * k])} ${pt([cx - rx, cy])}` +
    `C${pt([cx - rx, cy - ry * k])} ${pt([cx - rx * k, cy - ry])} ${pt([cx, cy - ry])}` +
    `C${pt([cx + rx * k, cy - ry])} ${pt([cx + rx, cy - ry * k])} ${pt([cx + rx, cy])}Z`
  );
}

export function circle(cx: number, cy: number, r: number): string {
  return ellipse(cx, cy, r, r);
}

/** Rectangle with circular corners drawn as cubic quarter arcs; `r` is clamped to fit. */
export function rrect(x: number, y: number, w: number, h: number, r: number): string {
  const rr = Math.max(0, Math.min(r, w / 2, h / 2));
  if (rr === 0) return rect(x, y, w, h);
  const c = rr * (1 - 0.5523);
  const x1 = x + w;
  const y1 = y + h;
  return (
    `M${pt([x + rr, y])}L${pt([x1 - rr, y])}` +
    `C${pt([x1 - c, y])} ${pt([x1, y + c])} ${pt([x1, y + rr])}` +
    `L${pt([x1, y1 - rr])}` +
    `C${pt([x1, y1 - c])} ${pt([x1 - c, y1])} ${pt([x1 - rr, y1])}` +
    `L${pt([x + rr, y1])}` +
    `C${pt([x + c, y1])} ${pt([x, y1 - c])} ${pt([x, y1 - rr])}` +
    `L${pt([x, y + rr])}` +
    `C${pt([x, y + c])} ${pt([x + c, y])} ${pt([x + rr, y])}Z`
  );
}

/**
 * Polygon whose corners are rounded with quadratic curves that start `r` units before each
 * vertex. Joins between the straight parts and the curves are tangent, so stroke joins never
 * produce miter spikes whatever the renderer's line-join default is.
 */
export function roundPoly(points: readonly Pt[], r: number): string {
  const count = points.length;
  if (count < 3) return poly(points);
  const cuts = points.map((v, i) => {
    const prev = points[(i - 1 + count) % count] as Pt;
    const next = points[(i + 1) % count] as Pt;
    const toward = (target: Pt): Pt => {
      const dx = target[0] - v[0];
      const dy = target[1] - v[1];
      const len = Math.hypot(dx, dy);
      const d = Math.min(r, len / 2);
      return [v[0] + (dx / len) * d, v[1] + (dy / len) * d];
    };
    return { a: toward(prev), b: toward(next), v };
  });
  let out = "";
  cuts.forEach((c, i) => {
    out += `${i === 0 ? "M" : "L"}${pt(c.a)}Q${pt(c.v)} ${pt(c.b)}`;
  });
  return `${out}Z`;
}

/** Star outline points: `n` tips at radius `ro`, valleys at radius `ri`. */
export function star(cx: number, cy: number, ro: number, ri: number, n: number, rot = -90): Pt[] {
  const out: Pt[] = [];
  for (let i = 0; i < n * 2; i++) {
    out.push(polar(cx, cy, i % 2 === 0 ? ro : ri, rot + (i * 180) / n));
  }
  return out;
}

/** Outline polygon of a polyline of width `w` with butt ends and mitred joins. */
export function thickLine(points: readonly Pt[], w: number): Pt[] {
  const h = w / 2;
  const normals: Pt[] = [];
  for (let i = 0; i + 1 < points.length; i++) {
    const [x0, y0] = points[i] as Pt;
    const [x1, y1] = points[i + 1] as Pt;
    const len = Math.hypot(x1 - x0, y1 - y0);
    normals.push([-(y1 - y0) / len, (x1 - x0) / len]);
  }
  const side = (sign: number): Pt[] =>
    points.map((p, i) => {
      const nPrev = normals[Math.max(0, i - 1)] as Pt;
      const nNext = normals[Math.min(normals.length - 1, i)] as Pt;
      const mx = nPrev[0] + nNext[0];
      const my = nPrev[1] + nNext[1];
      const mLen = Math.hypot(mx, my);
      const cos = (mx * nNext[0] + my * nNext[1]) / mLen;
      const scale = (sign * h) / cos;
      return [p[0] + (mx / mLen) * scale, p[1] + (my / mLen) * scale] as const;
    });
  return [...side(1), ...side(-1).reverse()];
}

export function polygonArea(points: readonly Pt[]): number {
  let sum = 0;
  for (let i = 0; i < points.length; i++) {
    const [x0, y0] = points[i] as Pt;
    const [x1, y1] = points[(i + 1) % points.length] as Pt;
    sum += x0 * y1 - x1 * y0;
  }
  return sum / 2;
}

/** Sutherland-Hodgman clip of any polygon against an axis-aligned rectangle. */
export function clipToRect(
  points: readonly Pt[],
  x0: number,
  y0: number,
  x1: number,
  y1: number,
): Pt[] {
  const edges: ReadonlyArray<{ inside: (p: Pt) => boolean; cut: (a: Pt, b: Pt) => Pt }> = [
    { inside: (p) => p[0] >= x0, cut: (a, b) => lerpAt(a, b, 0, x0) },
    { inside: (p) => p[0] <= x1, cut: (a, b) => lerpAt(a, b, 0, x1) },
    { inside: (p) => p[1] >= y0, cut: (a, b) => lerpAt(a, b, 1, y0) },
    { inside: (p) => p[1] <= y1, cut: (a, b) => lerpAt(a, b, 1, y1) },
  ];
  let out: Pt[] = [...points];
  for (const edge of edges) {
    const input = out;
    out = [];
    for (let i = 0; i < input.length; i++) {
      const cur = input[i] as Pt;
      const prev = input[(i - 1 + input.length) % input.length] as Pt;
      const curIn = edge.inside(cur);
      const prevIn = edge.inside(prev);
      if (curIn) {
        if (!prevIn) out.push(edge.cut(prev, cur));
        out.push(cur);
      } else if (prevIn) {
        out.push(edge.cut(prev, cur));
      }
    }
    if (out.length === 0) break;
  }
  return out.filter((p, i) => {
    const prev = out[(i - 1 + out.length) % out.length] as Pt;
    return out.length === 1 || Math.hypot(p[0] - prev[0], p[1] - prev[1]) > 1e-9;
  });
}

function lerpAt(a: Pt, b: Pt, axis: 0 | 1, value: number): Pt {
  const t = (value - a[axis]) / (b[axis] - a[axis]);
  const p: [number, number] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
  p[axis] = value;
  return p;
}
