import { BICOLOR_RED, type UnifiedColorMode } from "../../model/index.ts";

export interface StatusIconProps {
  readonly size?: number;
  readonly className?: string;
}

/** Original 20x20 stroke warning triangle matching `web/icons.js::warning`. */
export function WarningTriangleIcon({ size = 14, className }: StatusIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <path d="M10 3 2.5 16.5h15zM10 8v4M10 14.5h.01" />
    </svg>
  );
}

/** Original 20x20 stroke info circle matching the status bar icon geometry. */
export function InfoCircleIcon({ size = 14, className }: StatusIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <circle cx="10" cy="10" r="7.5" />
      <path d="M10 9v4.5M10 6.5h.01" />
    </svg>
  );
}

/** Original 20x20 stroke error alert circle matching `web/icons.js::alertCircle`. */
export function ErrorCircleIcon({ size = 14, className }: StatusIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <path d="M10 17.5a7.5 7.5 0 1 1 0-15 7.5 7.5 0 0 1 0 15zM10 6v5M10 13.7h.01" />
    </svg>
  );
}

/** Original 20x20 stroke sync arrow matching `UnifiedPrintIcons::SyncIcon`. */
export function SyncActionIcon({ size = 12, className }: StatusIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <path d="M16.4 9.5A6.5 6.5 0 1 1 14.6 4.8" />
      <path d="M15.5 2.6v3h-3" />
    </svg>
  );
}

export interface ColorModeDotIconProps extends StatusIconProps {
  readonly mode: UnifiedColorMode;
}

/** Original geometric swatch icon for the three unified color modes. */
export function ColorModeDotIcon({ mode, size = 11, className }: ColorModeDotIconProps) {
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
