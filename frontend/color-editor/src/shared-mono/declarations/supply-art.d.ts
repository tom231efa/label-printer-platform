import type { PoolPrinterSummary } from "../types/print.ts";
import type { SupplyColourEntry, SupplyLook } from "../types/supply.ts";

export declare const KIND_TEXT: Readonly<Record<string, string>>;

export declare function setSupplies(value: unknown): void;
export declare function supplies(): { manufacturers: unknown[]; note: string };

export declare function lookFrom(value: unknown): SupplyLook | null;
export declare function lookOfPrinter(
  printer: PoolPrinterSummary | null | undefined,
): SupplyLook | null;
export declare function lookOfCombination(
  maker: {
    tape_colors?: readonly SupplyColourEntry[];
    text_colors?: readonly SupplyColourEntry[];
    [key: string]: unknown;
  },
  combination: {
    kind: string;
    tape?: number | null;
    text?: number | null;
    [key: string]: unknown;
  },
  widthMm?: number,
): SupplyLook;

export declare function describeColours(look: SupplyLook | null | undefined): string;
export declare function describeLook(look: SupplyLook | null | undefined): string;

export declare function supplyArt(
  look: SupplyLook | null | undefined,
  options?: { width?: number; sample?: string; label?: string },
): string;
