/**
 * Minimal SVG path-data reader for the asset tests and the preview script. It checks the command
 * grammar (argument counts, a leading move) and returns every absolute coordinate it meets:
 * end points and Bezier control points, whose convex hull contains the drawn outline.
 */
import type { Pt } from "../path-kit.ts";

export interface ParsedPath {
  readonly ok: boolean;
  readonly error?: string;
  readonly points: readonly Pt[];
  readonly commands: string;
}

const ARG_COUNT: Readonly<Record<string, number>> = {
  M: 2,
  L: 2,
  H: 1,
  V: 1,
  C: 6,
  S: 4,
  Q: 4,
  T: 2,
  A: 7,
  Z: 0,
};

const COMMAND_RE = /^[MmLlHhVvCcSsQqTtAaZz]$/;
const TOKEN_RE = /[MmLlHhVvCcSsQqTtAaZz]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g;

export function parsePathData(d: string): ParsedPath {
  const fail = (error: string): ParsedPath => ({ ok: false, error, points: [], commands: "" });
  const tokens = d.match(TOKEN_RE) ?? [];
  if (d.replace(TOKEN_RE, "").replace(/[\s,]/g, "").length > 0) {
    return fail("unexpected characters");
  }
  const points: Pt[] = [];
  let commands = "";
  let i = 0;
  let cx = 0;
  let cy = 0;
  let sx = 0;
  let sy = 0;
  let cmd = "";
  while (i < tokens.length) {
    const tok = tokens[i] as string;
    if (COMMAND_RE.test(tok)) {
      cmd = tok;
      i++;
      if (commands.length === 0 && cmd.toUpperCase() !== "M") return fail("must start with M");
      commands += cmd;
      if (cmd.toUpperCase() === "Z") {
        cx = sx;
        cy = sy;
        continue;
      }
    } else if (cmd === "" || cmd.toUpperCase() === "Z") {
      return fail("number without command");
    }
    const upper = cmd.toUpperCase();
    const count = ARG_COUNT[upper] ?? -1;
    const args: number[] = [];
    for (let k = 0; k < count; k++) {
      const t = tokens[i + k];
      if (t === undefined || COMMAND_RE.test(t)) return fail(`${cmd} needs ${count} numbers`);
      const v = Number(t);
      if (!Number.isFinite(v)) return fail("non-finite number");
      args.push(v);
    }
    i += count;
    const rel = cmd !== upper;
    const ox = rel ? cx : 0;
    const oy = rel ? cy : 0;
    const at = (k: number): Pt => [(args[k] as number) + ox, (args[k + 1] as number) + oy];
    switch (upper) {
      case "H":
        cx = (args[0] as number) + ox;
        points.push([cx, cy]);
        break;
      case "V":
        cy = (args[0] as number) + oy;
        points.push([cx, cy]);
        break;
      case "A": {
        const end = at(5);
        points.push(end);
        [cx, cy] = end;
        break;
      }
      default: {
        for (let k = 0; k < count; k += 2) points.push(at(k));
        const end = at(count - 2);
        [cx, cy] = end;
        if (upper === "M") {
          sx = cx;
          sy = cy;
          // Further pairs after a move are implicit line-tos.
          cmd = rel ? "l" : "L";
        }
      }
    }
  }
  if (commands.length === 0) return fail("empty path");
  return { ok: true, points, commands };
}

export interface Bounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

export function boundsOf(points: readonly Pt[]): Bounds {
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const [x, y] of points) {
    minX = Math.min(minX, x);
    minY = Math.min(minY, y);
    maxX = Math.max(maxX, x);
    maxY = Math.max(maxY, y);
  }
  return { minX, minY, maxX, maxY };
}
