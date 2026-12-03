export type DecodedImageSource = HTMLImageElement | ImageBitmap | HTMLCanvasElement;

export type AssetImageSource = Blob | DecodedImageSource | ImageData;

export type AssetImageLoader = (assetId: string, signal?: AbortSignal) => Promise<AssetImageSource>;

export interface DecodedImageEntry {
  readonly assetId: string;
  readonly source: DecodedImageSource;
  readonly width: number;
  readonly height: number;
  readonly estimatedBytes: number;
}

interface InternalCacheRecord extends DecodedImageEntry {
  readonly objectUrl: string | null;
  readonly closableBitmap: ImageBitmap | null;
}

export interface ImageCacheOptions {
  readonly maxEntries?: number;
  readonly maxBytes?: number;
  readonly decodeBlob?: (blob: Blob) => Promise<{
    source: DecodedImageSource;
    width: number;
    height: number;
    objectUrl?: string | null;
  }>;
  readonly revokeObjectUrl?: (url: string) => void;
}

export interface ImageCacheStats {
  readonly entries: number;
  readonly estimatedBytes: number;
  readonly maxEntries: number;
  readonly maxBytes: number;
}

const DEFAULT_MAX_ENTRIES = 64;
const DEFAULT_MAX_BYTES = 96 * 1024 * 1024;

function isImageBitmap(value: unknown): value is ImageBitmap {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as ImageBitmap).close === "function" &&
    typeof (value as ImageBitmap).width === "number" &&
    typeof (value as ImageBitmap).height === "number"
  );
}

function isImageData(value: unknown): value is ImageData {
  return (
    typeof value === "object" &&
    value !== null &&
    "data" in value &&
    (value as ImageData).data instanceof Uint8ClampedArray &&
    typeof (value as ImageData).width === "number" &&
    typeof (value as ImageData).height === "number"
  );
}

function defaultDecodeBlob(blob: Blob): Promise<{
  source: DecodedImageSource;
  width: number;
  height: number;
  objectUrl: string | null;
}> {
  if (typeof URL === "undefined" || typeof Image === "undefined") {
    return Promise.reject(new Error("IMAGE_DECODE_UNSUPPORTED"));
  }
  const objectUrl = URL.createObjectURL(blob);
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.decoding = "async";
    img.onload = () => {
      resolve({
        source: img,
        width: img.naturalWidth || img.width || 1,
        height: img.naturalHeight || img.height || 1,
        objectUrl,
      });
    };
    img.onerror = () => {
      URL.revokeObjectURL(objectUrl);
      reject(new Error("IMAGE_DECODE_FAILED"));
    };
    img.src = objectUrl;
  });
}

function imageDataToCanvas(data: ImageData): HTMLCanvasElement {
  if (typeof document === "undefined") {
    throw new Error("IMAGE_DECODE_UNSUPPORTED");
  }
  const canvas = document.createElement("canvas");
  canvas.width = data.width;
  canvas.height = data.height;
  const ctx = canvas.getContext("2d");
  if (ctx) {
    ctx.putImageData(data, 0, 0);
  }
  return canvas;
}

function normalizeSourceDimensions(source: DecodedImageSource): { width: number; height: number } {
  if ("naturalWidth" in source) {
    return {
      width: source.naturalWidth || source.width || 1,
      height: source.naturalHeight || source.height || 1,
    };
  }
  return { width: source.width || 1, height: source.height || 1 };
}

/**
 * Bounded LRU cache for decoded image assets outside Zustand/Immer.
 * Always revokes ObjectURLs and closes ImageBitmaps on eviction or disposal.
 */
export class ImageCache {
  private readonly maxEntries: number;
  private readonly maxBytes: number;
  private readonly decodeBlobFn: NonNullable<ImageCacheOptions["decodeBlob"]>;
  private readonly revokeUrlFn: (url: string) => void;
  private readonly entries = new Map<string, InternalCacheRecord>();
  private readonly inflight = new Map<string, Promise<DecodedImageEntry>>();
  private readonly clearListeners = new Set<() => void>();
  private clearVersion = 0;
  private totalBytes = 0;

  constructor(options: ImageCacheOptions = {}) {
    this.maxEntries = Math.max(1, options.maxEntries ?? DEFAULT_MAX_ENTRIES);
    this.maxBytes = Math.max(1024, options.maxBytes ?? DEFAULT_MAX_BYTES);
    this.decodeBlobFn = options.decodeBlob ?? defaultDecodeBlob;
    this.revokeUrlFn =
      options.revokeObjectUrl ??
      ((url: string) => {
        if (typeof URL !== "undefined" && typeof URL.revokeObjectURL === "function") {
          URL.revokeObjectURL(url);
        }
      });
  }

  get size(): number {
    return this.entries.size;
  }

  getClearVersion = (): number => this.clearVersion;

  subscribeClear = (listener: () => void): (() => void) => {
    this.clearListeners.add(listener);
    return () => {
      this.clearListeners.delete(listener);
    };
  };

  stats(): ImageCacheStats {
    return {
      entries: this.entries.size,
      estimatedBytes: this.totalBytes,
      maxEntries: this.maxEntries,
      maxBytes: this.maxBytes,
    };
  }

  peek(assetId: string): DecodedImageEntry | undefined {
    return this.entries.get(assetId);
  }

  get(assetId: string): DecodedImageEntry | undefined {
    const record = this.entries.get(assetId);
    if (!record) return undefined;
    // Refresh LRU recency by moving to end of Map insertion order
    this.entries.delete(assetId);
    this.entries.set(assetId, record);
    return record;
  }

  put(
    assetId: string,
    source: DecodedImageSource,
    options?: { width?: number; height?: number; objectUrl?: string | null },
  ): DecodedImageEntry {
    const existing = this.entries.get(assetId);
    if (existing) {
      this.releaseRecord(existing);
      this.entries.delete(assetId);
    }

    const dims = normalizeSourceDimensions(source);
    const width = Math.max(1, options?.width ?? dims.width);
    const height = Math.max(1, options?.height ?? dims.height);
    const estimatedBytes = width * height * 4;
    const record: InternalCacheRecord = {
      assetId,
      source,
      width,
      height,
      estimatedBytes,
      objectUrl: options?.objectUrl ?? null,
      closableBitmap: isImageBitmap(source) ? source : null,
    };

    this.entries.set(assetId, record);
    this.totalBytes += estimatedBytes;
    this.evictOverCapacity(assetId);
    return record;
  }

  async load(
    assetId: string,
    loader: AssetImageLoader,
    signal?: AbortSignal,
  ): Promise<DecodedImageEntry> {
    const cached = this.get(assetId);
    if (cached) return cached;

    const pending = this.inflight.get(assetId);
    if (pending) return pending;

    const startVersion = this.clearVersion;
    const promise = (async () => {
      const raw = await loader(assetId, signal);
      if (this.clearVersion !== startVersion) {
        if (isImageBitmap(raw)) raw.close();
        throw new Error("IMAGE_CACHE_CLEARED");
      }
      if (typeof Blob !== "undefined" && raw instanceof Blob) {
        const decoded = await this.decodeBlobFn(raw);
        if (this.clearVersion !== startVersion) {
          if (decoded.objectUrl) this.revokeUrlFn(decoded.objectUrl);
          if (isImageBitmap(decoded.source)) decoded.source.close();
          throw new Error("IMAGE_CACHE_CLEARED");
        }
        return this.put(assetId, decoded.source, {
          width: decoded.width,
          height: decoded.height,
          objectUrl: decoded.objectUrl ?? null,
        });
      }
      if (isImageData(raw)) {
        const canvas = imageDataToCanvas(raw);
        return this.put(assetId, canvas, { width: raw.width, height: raw.height });
      }
      return this.put(assetId, raw as DecodedImageSource);
    })();

    this.inflight.set(assetId, promise);
    try {
      return await promise;
    } finally {
      if (this.inflight.get(assetId) === promise) {
        this.inflight.delete(assetId);
      }
    }
  }

  evict(assetId: string): boolean {
    const record = this.entries.get(assetId);
    if (!record) return false;
    this.entries.delete(assetId);
    this.releaseRecord(record);
    return true;
  }

  pruneUnused(referencedIds: ReadonlySet<string>): number {
    let removed = 0;
    for (const [id, record] of this.entries) {
      if (!referencedIds.has(id)) {
        this.entries.delete(id);
        this.releaseRecord(record);
        removed += 1;
      }
    }
    return removed;
  }

  clear(): void {
    for (const record of this.entries.values()) {
      this.releaseRecord(record);
    }
    this.entries.clear();
    this.inflight.clear();
    this.totalBytes = 0;
    this.clearVersion += 1;
    for (const listener of this.clearListeners) {
      listener();
    }
  }

  private evictOverCapacity(keepAssetId: string): void {
    while (this.entries.size > this.maxEntries || this.totalBytes > this.maxBytes) {
      const oldestKey = this.entries.keys().next().value;
      if (oldestKey === undefined) break;
      if (oldestKey === keepAssetId && this.entries.size === 1) break;
      const candidateKey =
        oldestKey === keepAssetId ? Array.from(this.entries.keys())[1] : oldestKey;
      if (!candidateKey) break;
      this.evict(candidateKey);
    }
  }

  private releaseRecord(record: InternalCacheRecord): void {
    this.totalBytes = Math.max(0, this.totalBytes - record.estimatedBytes);
    if (record.objectUrl) {
      this.revokeUrlFn(record.objectUrl);
    }
    if (record.closableBitmap) {
      record.closableBitmap.close();
    }
  }
}
