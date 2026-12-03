// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { UNIFIED_MONO_TEMPLATES, type UnifiedTemplateMeta } from "../../assets/unified-catalog.ts";
import { BuiltinTemplateThumb } from "./TemplateThumbSvg.tsx";

afterEach(cleanup);

/**
 * Structure every special shape shows, shared word for word with the card art test in
 * `features/layouts/special-shape-style-art.test.ts` so both drawings stay in step.
 */
const SHAPE_STRUCTURE: Readonly<Record<string, readonly string[]>> = {
  round: [],
  cd_dvd: ["hole"],
  oval: [],
  wristband: ["tail:leading", "tail:trailing"],
  price_tag: ["back", "fold", "notched-outline"],
  glasses: ["back", "fold"],
  self_expiring: ["timer"],
  folder: ["fold"],
};

/** The marked parts of a drawing; tails carry their side. */
function structure(root: Element): string[] {
  const names = [...root.querySelectorAll("[data-part]")].map((el) => {
    const part = el.getAttribute("data-part") ?? "";
    const side = el.getAttribute("data-side");
    return side ? `${part}:${side}` : part;
  });
  return [...new Set(names)].sort();
}

function meta(id: string): UnifiedTemplateMeta {
  const found = UNIFIED_MONO_TEMPLATES.find((m) => m.id === id);
  if (!found) throw new Error(`no template ${id}`);
  return found;
}

function renderThumb(id: string): SVGSVGElement {
  const { container } = render(<BuiltinTemplateThumb meta={meta(id)} />);
  const svg = container.querySelector("svg");
  if (!svg) throw new Error(`no svg for ${id}`);
  return svg;
}

function isHorizontalLine(el: Element): boolean {
  return el.tagName.toLowerCase() === "line" && el.getAttribute("y1") === el.getAttribute("y2");
}

function viewBox(svg: Element): number[] {
  return (svg.getAttribute("viewBox") ?? "").split(" ").map(Number);
}

describe("template placeholder outlines follow the label geometry", () => {
  it("glasses: a horizontal centre fold with an upside-down back, no centre block", () => {
    const svg = renderThumb("storage-glasses-35x21");
    const folds = [...svg.querySelectorAll('[data-part="fold"]')];
    expect(folds).toHaveLength(1);
    expect(folds.every(isHorizontalLine)).toBe(true);
    expect(svg.querySelector('[data-part="back"]')?.getAttribute("transform")).toMatch(
      /^rotate\(180 /,
    );
    expect(svg.querySelector('rect[fill="#EFEFEF"]')).toBeNull();
  });

  it("flag: folded horizontally, narrow tail off the trailing edge outside the canvas", () => {
    const m = meta("cable-fle-flag-21x45");
    const svg = renderThumb(m.id);
    expect([...svg.querySelectorAll('[data-part="fold"]')].every(isHorizontalLine)).toBe(true);
    expect(svg.querySelector('[data-part="back"]')).toBeTruthy();
    const tail = svg.querySelector('[data-part="tail"][data-side="trailing"]');
    expect(tail).toBeTruthy();
    expect(Number(tail?.getAttribute("x"))).toBeGreaterThan(m.widthMm * 0.9);
    expect(Number(tail?.getAttribute("height"))).toBeLessThan(m.heightMm * 0.6);
    const [vx, , vw] = viewBox(svg);
    expect(vx).toBe(0);
    expect(vw).toBeGreaterThan(m.widthMm);
  });

  it("price tag: notched outline and a fold across the bridge", () => {
    const svg = renderThumb("storage-pricetag-57x26");
    expect(svg.querySelector('[data-part="notched-outline"]')).toBeTruthy();
    const fold = svg.querySelector('[data-part="fold"]');
    expect(fold && isHorizontalLine(fold)).toBe(true);
    expect(svg.querySelector('[data-part="back"]')).toBeTruthy();
  });

  it("wristband: tails at both ends, the leading one longer, no holes", () => {
    const svg = renderThumb("office-wristband-25x254");
    const lead = svg.querySelector('[data-part="tail"][data-side="leading"]');
    const trail = svg.querySelector('[data-part="tail"][data-side="trailing"]');
    expect(Number(lead?.getAttribute("width"))).toBeGreaterThan(
      Number(trail?.getAttribute("width")),
    );
    expect(viewBox(svg)[0]).toBeLessThan(0);
    expect(svg.querySelectorAll("circle")).toHaveLength(0);
  });

  it("self-expiring: plain outline with a timer badge, no zone", () => {
    const svg = renderThumb("office-visitor-47x71");
    expect(structure(svg)).toEqual(["timer"]);
  });

  it("self-laminating: clear film zone below the print", () => {
    const svg = renderThumb("cable-selflam-24");
    expect(svg.querySelector('[data-part="laminate"]')).toBeTruthy();
  });

  it("disc keeps its centre hole; plain round labels have none", () => {
    expect(structure(renderThumb("archive-cd-58dia"))).toEqual(["hole"]);
    expect(structure(renderThumb("storage-round-24"))).toEqual([]);
  });

  it("each shared shape shows the structure the card art shows", () => {
    const templates: Readonly<Record<string, string>> = {
      round: "storage-round-24",
      cd_dvd: "archive-cd-58dia",
      oval: "home-oval-38x25",
      wristband: "office-wristband-25x254",
      price_tag: "storage-pricetag-57x26",
      glasses: "storage-glasses-35x21",
      self_expiring: "office-visitor-47x71",
      folder: "archive-folder-18",
    };
    for (const [shape, expected] of Object.entries(SHAPE_STRUCTURE)) {
      expect(structure(renderThumb(templates[shape] ?? "")), shape).toEqual([...expected].sort());
      cleanup();
    }
  });
});
