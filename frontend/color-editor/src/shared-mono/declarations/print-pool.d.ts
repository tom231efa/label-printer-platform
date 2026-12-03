import type {
  FrozenCandidateTarget,
  NativePreviewResponse,
  PoolPrinterSummary,
  PreparedNativeJob,
  SchedulingStrategyId,
  SchedulingStrategyOption,
} from "../types/print.ts";

export declare const SCHEDULING_STRATEGIES: readonly SchedulingStrategyOption[];
export declare const DEFAULT_SCHEDULING_STRATEGY: SchedulingStrategyId;
export declare const SCHEDULING_STRATEGY_TIP: string;

/** Validates and returns a scheduling strategy; throws an Error when invalid. */
export declare function schedulingStrategy(value?: string | null): SchedulingStrategyId;
export declare function schedulingStrategyLabel(value?: string | null): string;
/** Validates and returns an integer priority in `[0, 100]`; throws an Error when invalid. */
export declare function printPriority(value?: number): number;

/** Validates and deduplicates extra candidate IDs (max 15); throws an Error when invalid. */
export declare function extraCandidateIds(primaryId: string, values?: string[]): string[];
/** Validates and freezes candidate targets (max 16); throws an Error when invalid. */
export declare function frozenCandidateTargets(values?: unknown[]): FrozenCandidateTarget[];

/** Verifies preview scheduling metadata and returns a cloned scheduling object; throws an Error when invalid. */
export declare function verifyScheduling(
  preview: NativePreviewResponse | null | undefined,
  selection?: Record<string, unknown> | null,
): Record<string, unknown>;

export declare function canSubmitNative(prepared: PreparedNativeJob | null | undefined): boolean;

/** Builds a queue reorder request body; throws an Error when the move is invalid. */
export declare function queueMoveBody(
  job: Record<string, unknown>,
  rows: Record<string, unknown>[],
  revision: number,
  direction: "up" | "down",
): { priority: number; before_job_id: string | null; expected_revision: number };

/** Returns an empty string when `candidate` is eligible as a pool peer, or a non-empty reason otherwise. */
export declare function poolPeerReason(
  primary: PoolPrinterSummary | null | undefined,
  candidate: PoolPrinterSummary | null | undefined,
  strategy?: SchedulingStrategyId,
  options?: { allowRerender?: boolean; now?: number | Date | null },
): string;

export declare function poolPreviewHtml(
  prepared: PreparedNativeJob,
  options?: { splitHtml?: string },
): string;

export declare function mountPrintPool(options: Record<string, unknown>): unknown;
