import { noticeSource, reconcileAlertOnNotice } from "../shared-mono/notice-timer.ts";

export { noticeSource, reconcileAlertOnNotice };

export interface PrinterSummary {
  id: string;
  name: string;
  manufacturer?: string;
  model?: string;
  location?: string;
  adapter?: string;
  endpoint?: string;
  web_url?: string | null;
  media_width_mm?: number | null;
  tape_width_mm?: number | null;
  enabled?: boolean;
  status?: string;
  last_seen?: number | null;
  last_error?: string | null;
  color_capability?: string;
  roll_media_kind?: string;
  roll_media_confirmable?: boolean;
  capabilities?: Record<string, unknown> | null;
  supply?: Record<string, unknown> | null;
  [key: string]: unknown;
}

export type HostToastKind = "info" | "error" | "warn" | "warning" | "ok" | "success";

export interface HostToastDetailItem {
  readonly source?: string;
  readonly title: string;
  readonly detail?: string;
  readonly tone?: "error" | "warn" | "info" | "";
  readonly blocked?: boolean;
}

export type HostToastBatchSummaryFormatter = (
  remainingDetails: readonly HostToastDetailItem[],
  remainingSources: readonly string[],
) =>
  | string
  | {
      readonly message?: string;
      readonly tone?: "error" | "warn";
      readonly keepAction?: boolean;
    };

export interface HostToastOptions {
  readonly source?: string;
  readonly sources?: readonly string[];
  readonly clearsSources?: readonly string[];
  readonly details?: readonly HostToastDetailItem[];
  readonly formatBatchSummary?: HostToastBatchSummaryFormatter;
}

export interface ColorEditorHostBridge {
  api: <T = unknown>(path: string, options?: RequestInit) => Promise<T>;
  apiBinary: (path: string, options?: RequestInit) => Promise<Blob>;
  getPrinters: () => PrinterSummary[];
  getDefaultStrategy: () => string;
  toast: (message: string, kind?: HostToastKind, options?: HostToastOptions) => void;
  onSubmitted: (jobId: string) => void;
  syncPrinters: () => Promise<void>;
  /**
   * Optional single-printer sync reusing the host shell's full sync workflow
   * (probe + registered media-width alignment + reload + toast).
   */
  syncPrinter?: (printerId: string, options?: { readonly silent?: boolean }) => Promise<void>;
  navigateTo: (hash: string) => void;
}

export interface UploadedAssetSummary {
  readonly asset_id: string;
  readonly mime_type: string;
  readonly width: number;
  readonly height: number;
  readonly byte_len: number;
  readonly deduplicated: boolean;
}

export type DraftSyncStatusKind =
  | "idle"
  | "saving"
  | "saved"
  | "conflict"
  | "error"
  | "session_expired"
  | "paused";

export interface DraftSyncState {
  readonly status: DraftSyncStatusKind;
  readonly draftId: string | null;
  readonly revision: number;
  readonly updatedAt: number | null;
  readonly message: string | null;
  readonly autoSaveEnabled: boolean;
  readonly hasPending: boolean;
  readonly hasConflict: boolean;
  readonly hasLocalBackup: boolean;
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

export interface HostHttpError extends Error {
  http?: number;
  status?: number;
  category?: string;
  occurredAt?: number;
}

export function getHttpStatus(error: unknown): number | undefined {
  if (typeof error !== "object" || error === null) return undefined;
  const candidate = error as { http?: unknown; status?: unknown };
  if (typeof candidate.http === "number" && Number.isInteger(candidate.http)) {
    return candidate.http;
  }
  if (typeof candidate.status === "number" && Number.isInteger(candidate.status)) {
    return candidate.status;
  }
  return undefined;
}

export function isAuthError(error: unknown): boolean {
  return getHttpStatus(error) === 401;
}

export function isConflictError(error: unknown): boolean {
  return getHttpStatus(error) === 409;
}

export function isClientValidationError(error: unknown): boolean {
  const status = getHttpStatus(error);
  return status === 400 || status === 413 || status === 422;
}

export function formatErrorMessage(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.trim().length > 0) {
    return error.message.trim();
  }
  if (typeof error === "string" && error.trim().length > 0) {
    return error.trim();
  }
  return fallback;
}
