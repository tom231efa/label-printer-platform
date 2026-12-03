import { useEffect, useId, useRef } from "react";
import { labelStyleArt } from "../../shared-mono/label-style-art.ts";
import { specialShapeStyleArt } from "./special-shape-style-art.ts";

export interface LabelStyleArtPreviewProps {
  readonly styleId: string;
  readonly title: string;
  readonly className?: string;
}

/**
 * Safely mounts the original 2.5D / flat SVG illustration returned by
 * `shared-mono/label-style-art.ts` using `DOMParser` + `document.importNode`
 * (no `dangerouslySetInnerHTML`) and scopes internal gradient IDs per instance.
 */
export function LabelStyleArtPreview({ styleId, title, className }: LabelStyleArtPreviewProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const rawUid = useId();
  const idPrefix = rawUid.replace(/[^a-zA-Z0-9_-]/g, "");

  useEffect(() => {
    const host = containerRef.current;
    if (!host) return;
    host.textContent = "";

    const rawMarkup = specialShapeStyleArt(styleId, { title }) ?? labelStyleArt(styleId, { title });
    if (!rawMarkup || typeof DOMParser === "undefined") return;

    const parsed = new DOMParser().parseFromString(rawMarkup, "image/svg+xml");
    const svgEl = parsed.documentElement;
    if (svgEl?.tagName.toLowerCase() !== "svg") return;

    const idMap = new Map<string, string>();
    for (const node of svgEl.querySelectorAll("[id]")) {
      const oldId = node.getAttribute("id");
      if (!oldId) continue;
      const nextId = `${idPrefix}_${oldId}`;
      idMap.set(oldId, nextId);
      node.setAttribute("id", nextId);
    }

    if (idMap.size > 0) {
      for (const node of svgEl.querySelectorAll("*")) {
        for (const attr of [...node.attributes]) {
          if (attr.value.includes("url(#")) {
            let nextVal = attr.value;
            for (const [oldId, nextId] of idMap.entries()) {
              nextVal = nextVal.replaceAll(`url(#${oldId})`, `url(#${nextId})`);
            }
            if (nextVal !== attr.value) node.setAttribute(attr.name, nextVal);
          } else if (
            (attr.name === "href" || attr.name === "xlink:href") &&
            attr.value.startsWith("#")
          ) {
            const target = attr.value.slice(1);
            const mapped = idMap.get(target);
            if (mapped) node.setAttribute(attr.name, `#${mapped}`);
          }
        }
      }
    }

    const imported = document.importNode(svgEl, true);
    host.appendChild(imported);

    return () => {
      host.textContent = "";
    };
  }, [idPrefix, styleId, title]);

  return <div ref={containerRef} className={className} aria-hidden="true" />;
}
