export {
  drawGuidesOverlay,
  drawRulerGuideMarkers,
  hitGuide,
  hitRulerGuide,
  MAX_GUIDES,
  resolveGuideDrop,
  snapRectToGuides,
  snapResizeDeltaToGuides,
  validateDocumentGuides,
} from "@mono/editor-canvas-guides.js";
export type { MonoGuide } from "./types/document.ts";
export type {
  GuideDropResult,
  GuideResizeSnapResult,
  GuideSnapResult,
} from "./types/layout.ts";
