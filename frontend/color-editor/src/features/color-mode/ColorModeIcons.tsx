import { BICOLOR_RED, type UnifiedColorMode } from "../../model/index.ts";

export interface ColorModeSwatchIconProps {
  readonly mode: UnifiedColorMode;
  readonly size?: number;
  readonly className?: string;
}

/**
 * Original geometric SVG swatches representing the three unified color modes:
 * - monochrome: black / white split disc
 * - bicolor_black_red: black / print-red (#D62828) split disc
 * - full_color: three-sector RGB color wheel disc
 */
export function ColorModeSwatchIcon({ mode, size = 12, className }: ColorModeSwatchIconProps) {
  if (mode === "monochrome") {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 16 16"
        className={className}
        aria-hidden="true"
        focusable="false"
      >
        <circle cx="8" cy="8" r="6.25" fill="#ffffff" stroke="#616161" strokeWidth="1.25" />
        <path d="M8 1.75A6.25 6.25 0 0 0 8 14.25Z" fill="#242424" />
      </svg>
    );
  }

  if (mode === "bicolor_black_red") {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 16 16"
        className={className}
        aria-hidden="true"
        focusable="false"
      >
        <circle cx="8" cy="8" r="6.25" fill={BICOLOR_RED} stroke="#616161" strokeWidth="1" />
        <path d="M8 1.75A6.25 6.25 0 0 0 8 14.25Z" fill="#242424" />
      </svg>
    );
  }

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <path d="M8 8V1.75A6.25 6.25 0 0 1 13.41 11.12Z" fill="#d62828" />
      <path d="M8 8L13.41 11.12A6.25 6.25 0 0 1 2.59 11.12Z" fill="#107c10" />
      <path d="M8 8L2.59 11.12A6.25 6.25 0 0 1 8 1.75Z" fill="#0f6cbd" />
      <circle cx="8" cy="8" r="6.25" fill="none" stroke="rgba(0,0,0,0.22)" strokeWidth="0.9" />
    </svg>
  );
}

export function TransitionArrowIcon({ size = 14 }: { readonly size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M3 8h10M9.5 4.5 13 8l-3.5 3.5" />
    </svg>
  );
}

export function WarningGlyphIcon({ size = 14 }: { readonly size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M8 2.2 14 13H2Z" />
      <path d="M8 6.4v3.2" />
      <circle cx="8" cy="11.3" r="0.6" fill="currentColor" stroke="none" />
    </svg>
  );
}
