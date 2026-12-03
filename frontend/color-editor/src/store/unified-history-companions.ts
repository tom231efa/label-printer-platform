import type { UnifiedDocument } from "../model/index.ts";

export interface UnifiedHistoryCompanionPayload<T = unknown> {
  readonly channel: string;
  readonly before: T;
  readonly after: T;
  /** Optional cap on how many entries for this channel keep snapshots in `past` (e.g. huge datasets). */
  readonly maxChannelEntries?: number;
}

export interface UnifiedHistoryTruncationInfo {
  readonly channel: string;
  readonly retainedEntries: number;
  readonly droppedEntries: number;
}

export interface UnifiedHistoryChannelHandler<T = unknown> {
  readonly applySnapshot: (
    snapshot: T,
    direction: "undo" | "redo",
    payload: UnifiedHistoryCompanionPayload<T>,
  ) => void;
  readonly onTruncated?: (info: UnifiedHistoryTruncationInfo) => void;
}

export interface StoredHistoryCompanionRecord {
  readonly payload: UnifiedHistoryCompanionPayload;
  readonly documentChanged: boolean;
}

export interface UnifiedHistoryCompanionRegistry {
  readonly registerChannel: <T = unknown>(
    channel: string,
    handler: UnifiedHistoryChannelHandler<T>,
  ) => () => void;
  readonly setTransactionCompanion: (payload: UnifiedHistoryCompanionPayload | null) => void;
  readonly takeTransactionCompanion: () => UnifiedHistoryCompanionPayload | null;
  readonly attachToDoc: (doc: UnifiedDocument, record: StoredHistoryCompanionRecord) => void;
  readonly getFromDoc: (doc: UnifiedDocument) => StoredHistoryCompanionRecord | null;
  readonly apply: (payload: UnifiedHistoryCompanionPayload, direction: "undo" | "redo") => void;
  readonly pruneChannel: (
    stack: readonly UnifiedDocument[],
    channel: string,
  ) => readonly UnifiedDocument[];
  readonly enforceChannelLimit: (
    stack: readonly UnifiedDocument[],
    channel: string,
    maxEntries: number,
  ) => readonly UnifiedDocument[];
}

/**
 * Per-store registry binding external state snapshots (such as the active data-merge dataset)
 * onto `UnifiedDocument` history entries so document edits and data edits share one atomic
 * undo/redo timeline without changing the `readonly UnifiedDocument[]` shape of `past`/`future`.
 */
export function createUnifiedHistoryCompanionRegistry(): UnifiedHistoryCompanionRegistry {
  const docCompanions = new WeakMap<UnifiedDocument, StoredHistoryCompanionRecord>();
  const channels = new Map<string, UnifiedHistoryChannelHandler>();
  let transactionCompanion: UnifiedHistoryCompanionPayload | null = null;

  const truncateAfter = (
    stack: readonly UnifiedDocument[],
    cutIndex: number,
  ): readonly UnifiedDocument[] => {
    if (cutIndex < 0) return stack;
    for (let i = 0; i <= cutIndex; i += 1) {
      const doc = stack[i];
      if (doc) docCompanions.delete(doc);
    }
    return stack.slice(cutIndex + 1);
  };

  const findLastChannelIndex = (stack: readonly UnifiedDocument[], channel: string): number => {
    for (let i = stack.length - 1; i >= 0; i -= 1) {
      const doc = stack[i];
      if (doc && docCompanions.get(doc)?.payload.channel === channel) {
        return i;
      }
    }
    return -1;
  };

  return {
    registerChannel(channel, handler) {
      const typed = handler as UnifiedHistoryChannelHandler;
      channels.set(channel, typed);
      return () => {
        if (channels.get(channel) === typed) {
          channels.delete(channel);
        }
      };
    },

    setTransactionCompanion(payload) {
      transactionCompanion = payload;
    },

    takeTransactionCompanion() {
      const current = transactionCompanion;
      transactionCompanion = null;
      return current;
    },

    attachToDoc(doc, record) {
      docCompanions.set(doc, record);
    },

    getFromDoc(doc) {
      return docCompanions.get(doc) ?? null;
    },

    apply(payload, direction) {
      const handler = channels.get(payload.channel);
      if (!handler) return;
      const snapshot = direction === "undo" ? payload.before : payload.after;
      handler.applySnapshot(snapshot, direction, payload);
    },

    pruneChannel(stack, channel) {
      return truncateAfter(stack, findLastChannelIndex(stack, channel));
    },

    enforceChannelLimit(stack, channel, maxEntries) {
      if (!Number.isFinite(maxEntries) || maxEntries < 0) return stack;
      const limit = Math.trunc(maxEntries);
      if (limit === 0) {
        const next = truncateAfter(stack, findLastChannelIndex(stack, channel));
        if (next.length < stack.length) {
          channels.get(channel)?.onTruncated?.({
            channel,
            retainedEntries: next.length,
            droppedEntries: stack.length - next.length,
          });
        }
        return next;
      }
      let seen = 0;
      for (let i = stack.length - 1; i >= 0; i -= 1) {
        const doc = stack[i];
        if (doc && docCompanions.get(doc)?.payload.channel === channel) {
          seen += 1;
          if (seen > limit) {
            // Whole-step prefix truncation: drop the overflowing entry and all earlier steps
            // so paired document/data mutations are never split into half-reverted timeline states.
            const next = truncateAfter(stack, i);
            if (next.length < stack.length) {
              channels.get(channel)?.onTruncated?.({
                channel,
                retainedEntries: next.length,
                droppedEntries: stack.length - next.length,
              });
            }
            return next;
          }
        }
      }
      return stack;
    },
  };
}
