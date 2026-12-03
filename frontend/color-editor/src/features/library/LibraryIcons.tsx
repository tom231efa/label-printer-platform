/**
 * Original 20x20 stroke SVG icons for the unified template/draft/import modals
 * and background/frames/stickers/symbols selection drawers.
 */

export const LIBRARY_ICON_PATHS = {
  star: ["M10 3l2.2 4.5 5 .7-3.6 3.5.9 5-4.5-2.4-4.5 2.4.9-5L2.8 8.2l5-.7L10 3z"],
  starFilled: ["M10 3l2.2 4.5 5 .7-3.6 3.5.9 5-4.5-2.4-4.5 2.4.9-5L2.8 8.2l5-.7L10 3z"],
  clock: ["M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14z", "M10 6v4l2.8 1.6"],
  snippet: ["M4 4h5v5H4z", "M11 4h5v5h-5z", "M4 11h5v5H4z", "M13.5 11v5", "M11 13.5h5"],
  importFile: ["M5 3h7l4 4v10H5V3z", "M12 3v4h4", "M10 14V9", "M7.8 11.2L10 9l2.2 2.2"],
  refresh: ["M15.5 10a5.5 5.5 0 1 1-1.4-3.7", "M15.5 3.5v3.2h-3.2"],
  warning: ["M10 3.2L17.2 16H2.8L10 3.2z", "M10 8v4", "M10 14.2h.01"],
  draft: ["M4.5 3.5h11v13h-11z", "M7.5 7.5h5", "M7.5 10.5h5", "M7.5 13.5h3.5"],
  template: ["M3.5 4.5h13v11h-13z", "M3.5 8.5h13", "M8.5 8.5v7"],
  background: [
    "M3.5 4.5h13v11h-13z",
    "M3.5 12.5l3.5-3.2 2.8 2.4 2.4-2.1 4.3 3.9",
    "M13 7.5a1 1 0 1 0 0 .01",
  ],
  frame: ["M3.5 4.5h13v11h-13z", "M6 7h8v6H6z"],
  sticker: ["M10 3.5l1.9 3.9 4.3.6-3.1 3 .7 4.3-3.8-2-3.8 2 .7-4.3-3.1-3 4.3-.6L10 3.5z"],
  symbol: ["M10 3.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13z", "M10 6.5v7", "M6.5 10h7"],
  check: ["M4.5 10.5l3.5 3.5 7.5-7.5"],
  trash: ["M4.5 6h11", "M8 6V4.2h4V6", "M6 6l.7 10.5h6.6L14 6", "M8.6 9v5", "M11.4 9v5"],
  edit: ["M13.5 4.5l2 2-8.2 8.2-2.8.8.8-2.8 8.2-8.2z"],
  media: [
    "M3.5 10a4.5 4.5 0 1 1 9 0 4.5 4.5 0 1 1-9 0",
    "M6.6 10a1.4 1.4 0 1 1 2.8 0 1.4 1.4 0 1 1-2.8 0",
    "M12.5 10h4v4.5H8",
  ],
} as const;

export type LibraryIconName = keyof typeof LIBRARY_ICON_PATHS;

export interface LibraryIconProps {
  readonly name: LibraryIconName;
  readonly size?: number;
  readonly className?: string;
}

export function LibraryIcon({ name, size = 15, className }: LibraryIconProps) {
  const paths = LIBRARY_ICON_PATHS[name];
  const filled = name === "starFilled";
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill={filled ? "currentColor" : "none"}
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      {paths.map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  );
}
