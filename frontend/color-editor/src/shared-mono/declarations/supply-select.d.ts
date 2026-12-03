import type { PoolPrinterSummary, PrintCapabilities, PrintModeProfile } from "../types/print.ts";
import type { SupplyCatalog, SupplyCatalogItem, SupplyMismatchStatus } from "../types/supply.ts";

export declare const AUTO_SUPPLY_VALUE: "";
export declare const LOADED_SUPPLY_VALUE: "__loaded__";
export declare const OTHER_GROUP_LABEL: string;

export declare function formatWidthMm(mm: number | null | undefined): string;
export declare function deviceWidthMm(
  capabilities: PrintCapabilities | null | undefined,
  printer: PoolPrinterSummary | null | undefined,
): number | null;

export declare function buildSupplyCatalog(options?: {
  catalogue?: unknown;
  capabilities?: PrintCapabilities | null;
  printer?: PoolPrinterSummary | null;
}): SupplyCatalog;

export declare function defaultWidthFilter(
  catalog: SupplyCatalog | null | undefined,
  selectedItem?: SupplyCatalogItem | null,
): string;

export declare function resolveSupplySelection(
  selection: Record<string, unknown> | null | undefined,
  catalog: SupplyCatalog | null | undefined,
): SupplyCatalogItem | null;

export declare function effectiveSupplyProfile(
  baseProfile: PrintModeProfile | null | undefined,
  selectedItem: SupplyCatalogItem | null | undefined,
): PrintModeProfile | null | undefined;

export declare function supplyMismatchStatus(
  selectedItem: SupplyCatalogItem | null | undefined,
  capabilities: PrintCapabilities | null | undefined,
  printer: PoolPrinterSummary | null | undefined,
): SupplyMismatchStatus;
