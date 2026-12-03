export declare const NOTICE_AUTO_DISMISS_MS: number;
export declare function noticeSource(operation: string, target: string): string;
export declare function noticeOperation(sourceKey: string): string;
export declare function normalizeNoticeSources(
  source?: string,
  sources?: readonly string[],
): string[];
export interface ReconcilableNoticeDetail {
  readonly source?: string;
  readonly title: string;
  readonly detail?: string;
  readonly tone?: "error" | "warn" | "info" | "";
  readonly blocked?: boolean;
}
export type NoticeBatchSummaryFormatter = (
  remainingDetails: readonly ReconcilableNoticeDetail[],
  remainingSources: readonly string[],
  alert: ReconcilableAlertState,
) =>
  | string
  | {
      readonly message?: string;
      readonly tone?: "error" | "warn";
      readonly action?: unknown;
      readonly keepAction?: boolean;
    };
export interface ReconcilableAlertState {
  readonly message: string;
  readonly tone: "error" | "warn";
  readonly action?: unknown;
  readonly source?: string;
  readonly sources?: readonly string[];
  readonly details?: readonly ReconcilableNoticeDetail[];
  readonly formatBatchSummary?: NoticeBatchSummaryFormatter | null;
}
export interface IncomingNoticeDescriptor {
  readonly tone: string;
  readonly message?: string;
  readonly action?: unknown;
  readonly source?: string;
  readonly sources?: readonly string[];
  readonly clearsSources?: readonly string[];
  readonly details?: readonly ReconcilableNoticeDetail[];
  readonly formatBatchSummary?: NoticeBatchSummaryFormatter | null;
}
export declare function reconcileAlertOnNotice(
  alert: ReconcilableAlertState | null,
  nextNotice?: IncomingNoticeDescriptor,
):
  | { readonly status: "unchanged"; readonly alert: ReconcilableAlertState | null }
  | { readonly status: "cleared"; readonly alert: null }
  | { readonly status: "updated"; readonly alert: ReconcilableAlertState }
  | { readonly status: "replaced"; readonly alert: ReconcilableAlertState };
export declare function shouldClearAlert(
  alertSourceOrSources: string | readonly string[],
  nextTone: string,
  nextSource: string,
  nextClearsSources?: readonly string[],
): boolean;
