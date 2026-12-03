/**
 * Original 20x20 stroke SVG icon paths for the color editor.
 * Reuses this project's own hand-drawn paths from web/icons.js and extends them
 * with additional original geometric paths in the same 1.5px stroke style.
 */
export const ICON_PATHS = {
  // File & history (reused from web/icons.js)
  document: "M5 2.5h7l4 4V17.5H5zM12 2.5v4h4",
  folder: "M3 5h5l2 2h7v9H3z",
  save: "M4 3h10l3 3v11H4zM7 3v5h6V3M7 17v-5h6v5",
  saveAs: "M3 3h9l2.5 2.5V9M3 3v13h5M6 3v4h5V3M15.5 10.5l2 2L12 18h-2v-2z",
  undo: "M7 5 3.5 8.5 7 12M3.5 8.5H12a4.5 4.5 0 0 1 0 9H9",
  redo: "M13 5l3.5 3.5L13 12M16.5 8.5H8a4.5 4.5 0 0 0 0 9h3",
  printer: "M6 7V3h8v4M6 14H3V7h14v7h-3M6 11h8v6H6z",

  // Insert objects
  text: "M4 5V4h12v1M10 4v12M7.5 16h5",
  image: "M3 4h14v12H3zM3 13l4-4 3 3 2.5-2.5L17 14M12.5 7.5h.01",
  sticker:
    "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM7.5 8.5h.01M12.5 8.5h.01M7.3 12a3.3 3.3 0 0 0 5.4 0",
  shapes: "M3 3h8v8H3zM12.5 17.5a5 5 0 1 0 0-10 5 5 0 0 0 0 10z",
  line: "M3 15 17 5",
  frame: "M3 3h14v14H3zM6 6h8v8H6z",
  background: "M3 3h14v14H3zM3 9l6-6M3 15l12-12M9 17l8-8",
  template: "M3 3h14v14H3zM3 8h14M9 8v9",

  // Shapes
  rect: "M3 5h14v10H3z",
  roundRect: "M6 5h8a3 3 0 0 1 3 3v4a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3z",
  circle: "M10 17a7 7 0 1 0 0-14 7 7 0 0 0 0 14z",
  triangle: "M10 3.5 17 16H3z",
  hexagon: "M10 2.5 16.5 6.25v7.5L10 17.5 3.5 13.75v-7.5z",
  star: "M10 3.1l1.9 4.9 5.2.3-4.1 3.3 1.4 5.1L10 13.8l-4.4 2.9 1.4-5.1-4.1-3.3 5.2-.3z",

  // Text formatting
  bold: "M6 4h5a3 3 0 0 1 0 6H6zm0 6h5.5a3 3 0 0 1 0 6H6z",
  italic: "M8.5 4h6M5.5 16h6M11.5 4l-3 12",
  underline: "M6 4v5.5a4 4 0 0 0 8 0V4M4.5 16.5h11",
  alignLeft: "M3 5h14M3 9h9M3 13h14M3 17h7",
  alignCenter: "M3 5h14M6 9h8M3 13h14M7 17h6",
  alignRight: "M3 5h14M8 9h9M3 13h14M10 17h7",
  textVertical: "M3 4h7M6.5 4v12M14.5 4v12M12 13.5l2.5 2.5 2.5-2.5",

  // Object alignment & distribution
  arrange: "M3 3v14M6 5.5h10v3H6zM6 11.5h6v3H6z",
  alignObjLeft: "M3.5 3v14M6.5 5.5h9v3h-9zM6.5 11.5h6v3h-6z",
  alignObjCenterX: "M10 3v14M5 5.5h10v3H5zM6.5 11.5h7v3h-7z",
  alignObjRight: "M16.5 3v14M4.5 5.5h9v3h-9zM7.5 11.5h6v3h-6z",
  alignObjTop: "M3 3.5h14M5.5 6.5h3v9h-3zM11.5 6.5h3v6h-3z",
  alignObjCenterY: "M3 10h14M5.5 5h3v10h-3zM11.5 6.5h3v7h-3z",
  alignObjBottom: "M3 16.5h14M5.5 4.5h3v9h-3zM11.5 7.5h3v6h-3z",
  distributeH: "M3.5 3v14M16.5 3v14M8.5 5.5h3v9h-3z",
  distributeV: "M3 3.5h14M3 16.5h14M5.5 8.5h9v3h-9z",

  // Layer ordering & object actions
  layers: "M10 3 3 7l7 4 7-4zM3 10.5l7 4 7-4M3 14l7 4 7-4",
  front: "M7 7h10v10H7zM3 3h7v2M3 3v7h2",
  back: "M3 3h10v10H3zM13 10h4v7h-7v-4",
  forward: "M10 15V5M6 9l4-4 4 4",
  backward: "M10 5v10M6 11l4 4 4-4",
  duplicate: "M7 7h10v10H7zM4 13V3h10M12 9.5v5M9.5 12h5",
  trash: "M4 6h12M8 6V3.5h4V6M6 6l.7 11h6.6L14 6M8.5 9v5M11.5 9v5",
  selectAll: "M3 6V3h3M9 3h2M14 3h3v3M17 9v2M17 14v3h-3M11 17H9M6 17H3v-3M3 11V9M7 7h6v6H7z",

  // Transform & image
  rotateLeft: "M4 8a6.5 6.5 0 1 1 1 7M4 3.5V8h4.5",
  rotateRight: "M16 8a6.5 6.5 0 1 0-1 7M16 3.5V8h-4.5",
  flipH: "M3 17 8.5 9v8zM17 17l-5.5-8v8zM4.5 5h11M6.5 3l-2 2 2 2M13.5 3l2 2-2 2",
  flipV: "M3 3l8 5.5H3zM3 17l8-5.5H3zM15 4.5v11M13 6.5l2-2 2 2M13 13.5l2 2 2-2",
  crop: "M5.5 2.5v12h12M2.5 5.5h12v12",
  restoreImage: "M8 4h9v12H3V9M3 13l4-4 3 3 2.5-2.5L17 14M5 2 2.5 4.5 5 7M2.5 4.5H7",
  upload: "M10 12V3M6.5 6.5 10 3l3.5 3.5M4 14v3h12v-3",

  // View controls & states
  zoomIn: "M10 5v10M5 10h10",
  zoomOut: "M5 10h10",
  fit: "M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4",
  grid: "M3 3h14v14H3zM3 7.7h14M3 12.3h14M7.7 3v14M12.3 3v14",
  ruler: "M3 6h14v8H3zM6.5 6v3M10 6v4.5M13.5 6v3",
  snap: "M5.41 6.66L8.23 3.83A5.75 5.75 0 0 1 16.37 11.97L13.54 14.79L11.06 12.32L13.89 9.49A2.25 2.25 0 0 0 10.71 6.31L7.88 9.14zM6.82 5.25L9.29 7.72M12.48 10.91L14.95 13.38M1.95 15.25l2.5-2.5 2.5 2.5-2.5 2.5z",
  bicolor: "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM10 3v14M10 7l4-2.5M10 10.5l5.5-3.5M10 14l4.5-3",
  eye: "M2.5 10S5.5 5 10 5s7.5 5 7.5 5-3 5-7.5 5-7.5-5-7.5-5zM10 12a2 2 0 1 0 0-4 2 2 0 0 0 0 4z",
  eyeOff:
    "M2.5 10S5.5 5 10 5s7.5 5 7.5 5-3 5-7.5 5-7.5-5-7.5-5zM10 12a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM3.5 3.5l13 13",
  lock: "M5 9h10v8H5zM7 9V6.5a3 3 0 0 1 6 0V9",
  unlock: "M5 9h10v8H5zM7 9V6.5a3 3 0 0 1 5.6-1.5",
  rename: "M3 6h14v8H3zM7 8.5v3M7 10h5",
  grip: "M7.5 5h.01M12.5 5h.01M7.5 10h.01M12.5 10h.01M7.5 15h.01M12.5 15h.01",

  // Misc chrome
  close: "M5 5l10 10M15 5 5 15",
  chevronDown: "M5 8l5 5 5-5",
  search: "M8.5 14a5.5 5.5 0 1 1 0-11 5.5 5.5 0 0 1 0 11zM12.5 12.5 17 17",
  panelLeft: "M3 4h14v12H3zM7.5 4v12",
  panelRight: "M3 4h14v12H3zM12.5 4v12",
  landscape: "M2.5 5.5h15v9h-15zM6 10h8",
  portrait: "M5.5 2.5h9v15h-9zM10 6v8",
  check: "M4 10.5l4 4 8-9",
  palette:
    "M10 3a7 7 0 1 0 0 14h1.2a1.8 1.8 0 0 0 1.4-2.9 1.6 1.6 0 0 1 1.3-2.6H15a2 2 0 0 0 2-2A6.5 6.5 0 0 0 10 3zM7 9.5h.01M9.5 6.5h.01M13 7.5h.01",
} as const;

export type IconName = keyof typeof ICON_PATHS;
