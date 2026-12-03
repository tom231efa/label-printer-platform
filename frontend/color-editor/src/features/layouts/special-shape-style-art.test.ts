// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { SPECIAL_SHAPE_ART_IDS, specialShapeStyleArt } from "./special-shape-style-art.ts";

/**
 * Structure every special shape shows, shared word for word with the template placeholder test in
 * `features/library/TemplateThumbOutline.test.tsx` so both drawings stay in step.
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

function parseArt(id: string): SVGSVGElement {
  const markup = specialShapeStyleArt(id, { title: id });
  expect(markup, id).toBeTruthy();
  const svg = new DOMParser().parseFromString(markup ?? "", "image/svg+xml").documentElement;
  expect(svg.tagName.toLowerCase()).toBe("svg");
  return svg as unknown as SVGSVGElement;
}

function parts(svg: Element, name: string): Element[] {
  return [...svg.querySelectorAll(`[data-part="${name}"]`)];
}

function isHorizontalLine(el: Element): boolean {
  return el.tagName.toLowerCase() === "line" && el.getAttribute("y1") === el.getAttribute("y2");
}

function hasVerticalDashedLine(svg: Element): boolean {
  return [...svg.querySelectorAll("line")].some(
    (el) => el.getAttribute("x1") === el.getAttribute("x2") && el.hasAttribute("stroke-dasharray"),
  );
}

describe("special-shape card art follows the label geometry", () => {
  it("keeps the eight art ids", () => {
    expect([...SPECIAL_SHAPE_ART_IDS].sort()).toEqual(
      [
        "cd_dvd_label",
        "folder_index",
        "glasses_tag",
        "oval_label",
        "price_tag",
        "round_label",
        "self_expiring",
        "wristband",
      ].sort(),
    );
  });

  it("glasses tag: one horizontal fold, an upside-down back, no centre fold block", () => {
    const svg = parseArt("glasses_tag");
    const folds = parts(svg, "fold");
    expect(folds).toHaveLength(1);
    expect(folds.every(isHorizontalLine)).toBe(true);
    expect(parts(svg, "back")[0]?.getAttribute("transform")).toMatch(/^rotate\(180 /);
    expect(hasVerticalDashedLine(svg)).toBe(false);
    // The old drawing had two wings joined by a filled fold block.
    expect(svg.querySelectorAll("path")).toHaveLength(2);
    expect(svg.innerHTML).not.toContain('fill="#efe3c8"');
  });

  it("price tag: notched outline, horizontal fold across the bridge, upside-down back", () => {
    const svg = parseArt("price_tag");
    expect(parts(svg, "notched-outline")).toHaveLength(1);
    const folds = parts(svg, "fold");
    expect(folds).toHaveLength(1);
    expect(folds.every(isHorizontalLine)).toBe(true);
    expect(parts(svg, "back")).toHaveLength(1);
  });

  it("self-expiring label: no zone block, a timer badge instead", () => {
    const svg = parseArt("self_expiring");
    expect(parts(svg, "timer")).toHaveLength(1);
    expect(svg.querySelectorAll("[stroke-dasharray]")).toHaveLength(0);
    // Only the badge outline itself is a rectangle.
    expect(svg.querySelectorAll("rect")).toHaveLength(1);
  });

  it("wristband: long leading strap, short trailing tail, no holes", () => {
    const svg = parseArt("wristband");
    const [lead, trail] = ["leading", "trailing"].map(
      (side) => svg.querySelector(`[data-part="tail"][data-side="${side}"]`) as Element,
    );
    expect(lead && trail).toBeTruthy();
    const width = (el: Element | undefined) => Number(el?.getAttribute("width"));
    expect(width(lead)).toBeGreaterThan(width(trail));
    expect(Number(lead?.getAttribute("x"))).toBeLessThan(Number(trail?.getAttribute("x")));
    expect(svg.querySelectorAll("circle")).toHaveLength(0);
  });

  it("disc label keeps its centre hole and the folder label its horizontal fold", () => {
    expect(parts(parseArt("cd_dvd_label"), "hole")).toHaveLength(1);
    expect(parts(parseArt("folder_index"), "fold").every(isHorizontalLine)).toBe(true);
  });

  it("each shape shows the structure the template placeholder shows", () => {
    const styles: Readonly<Record<string, string>> = {
      round: "round_label",
      cd_dvd: "cd_dvd_label",
      oval: "oval_label",
      wristband: "wristband",
      price_tag: "price_tag",
      glasses: "glasses_tag",
      self_expiring: "self_expiring",
      folder: "folder_index",
    };
    for (const [shape, expected] of Object.entries(SHAPE_STRUCTURE)) {
      expect(structure(parseArt(styles[shape] ?? "")), shape).toEqual([...expected].sort());
    }
  });
});
