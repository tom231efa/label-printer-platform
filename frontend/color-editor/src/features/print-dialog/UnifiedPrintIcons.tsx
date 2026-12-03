import type { SVGProps } from "react";
import { Icon } from "../../ui/index.ts";

interface IconProps extends SVGProps<SVGSVGElement> {
  readonly size?: number;
}

function svgProps(size: number, rest: SVGProps<SVGSVGElement>): SVGProps<SVGSVGElement> {
  return {
    width: size,
    height: size,
    viewBox: "0 0 20 20",
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 1.5,
    strokeLinecap: "round",
    strokeLinejoin: "round",
    ...rest,
  };
}

export function PrintIcon({ size = 16, className }: IconProps) {
  return <Icon name="printer" size={size} className={className} />;
}

export function SyncIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <path d="M16.4 9.5A6.5 6.5 0 1 1 14.6 4.8" />
      <path d="M15.5 2.6v3h-3" />
    </svg>
  );
}

export function ChevronLeftIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <path d="M12.5 4.5 7 10l5.5 5.5" />
    </svg>
  );
}

export function ChevronRightIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <path d="M7.5 4.5 13 10l-5.5 5.5" />
    </svg>
  );
}

export function TileGridIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <rect x="2.8" y="2.8" width="6" height="6" rx="1" />
      <rect x="11.2" y="2.8" width="6" height="6" rx="1" />
      <rect x="2.8" y="11.2" width="6" height="6" rx="1" />
      <rect x="11.2" y="11.2" width="6" height="6" rx="1" />
    </svg>
  );
}

export function ResumeCutIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <path d="M3.2 10a6.8 6.8 0 1 0 2-4.8" />
      <path d="M3.2 3.2v3.2h3.2" />
      <path d="M10 6.5V10l2.5 1.8" />
    </svg>
  );
}

export function MatchWandIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <path d="M3.2 16.8 11.8 8.2" />
      <path d="M13.8 2.6v2.6M13.8 7.8v2.4M10 5.2h2.4M15.2 5.2h2.4" />
    </svg>
  );
}

export function WarnIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <circle cx="10" cy="10" r="7.2" />
      <path d="M10 6.4v4.4M10 13.6h.01" />
    </svg>
  );
}

export function InfoCircleIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <circle cx="10" cy="10" r="7.2" />
      <path d="M10 6.6v4.2M10 13.5h.01" />
    </svg>
  );
}

export function CompareIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <rect x="2.8" y="3.5" width="14.4" height="13" rx="1.5" />
      <path d="M10 3.5v13" />
    </svg>
  );
}

export function AutoTuneIcon({ size = 15, ...rest }: IconProps) {
  return (
    <svg aria-hidden="true" {...svgProps(size, rest)}>
      <path d="M3 5.5h14M3 10h14M3 14.5h14" />
      <circle cx="6.8" cy="5.5" r="1.6" fill="currentColor" stroke="none" />
      <circle cx="13.2" cy="10" r="1.6" fill="currentColor" stroke="none" />
      <circle cx="8.2" cy="14.5" r="1.6" fill="currentColor" stroke="none" />
    </svg>
  );
}

export function CutModeGraphic({ styleId }: { readonly styleId: string }) {
  return (
    <svg viewBox="0 0 56 22" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
      <rect x="2" y="4" width="22" height="14" rx="2" opacity="0.85" />
      <rect x="32" y="4" width="22" height="14" rx="2" opacity="0.85" />
      {(styleId === "full" || styleId === "each_label") && <path d="M28 1v20" />}
      {(styleId === "interval" || styleId === "every_n") && (
        <>
          <path d="M28 4v14" strokeDasharray="2 2" opacity="0.5" />
          <path d="M55 1v20" />
        </>
      )}
      {styleId === "after_job" && (
        <>
          <path d="M24 11h8" opacity="0.4" />
          <path d="M55 1v20" />
        </>
      )}
      {styleId === "half" && <path d="M28 4v14" strokeDasharray="3 2" />}
      {styleId === "none" && <path d="M24 11h8" opacity="0.4" />}
    </svg>
  );
}
