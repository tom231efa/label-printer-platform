/**
 * Platform font library HTTP wrapper confined to `host/`.
 *
 * Uses raw binary uploads (`application/octet-stream`) and binary downloads (`ArrayBuffer`)
 * so fonts load via `new FontFace(family, arrayBuffer)` under `font-src 'self'` CSP without
 * ever creating `blob:` URLs or base64-expanding 15 MB binaries.
 */
import { t } from "../i18n/index.ts";
import { isValidAssetId } from "./encoding.ts";
import type {
  PlatformFontListResponse,
  PlatformFontSummary,
  PlatformFontsApi,
  PlatformFontUploadResponse,
} from "./unified-host-types.ts";

export const MAX_PLATFORM_FONT_UPLOAD_BYTES = 15 * 1024 * 1024;

export interface PlatformFontsApiDeps {
  readonly requestJson: <R>(path: string, init?: RequestInit) => Promise<R>;
  readonly requestBinary: (path: string, init?: RequestInit) => Promise<Blob>;
}

function byteLengthOf(input: ArrayBuffer | Uint8Array | Blob): number {
  if (input instanceof Blob) return input.size;
  return input.byteLength;
}

function toUploadBody(input: ArrayBuffer | Uint8Array | Blob): BodyInit {
  if (input instanceof Blob) return input;
  if (input instanceof ArrayBuffer) return input;
  return new Uint8Array(input.buffer, input.byteOffset, input.byteLength).slice();
}

export function createPlatformFontsApi(deps: PlatformFontsApiDeps): PlatformFontsApi {
  return {
    async listPlatformFonts(options) {
      return deps.requestJson<PlatformFontListResponse>(
        "/api/editor/fonts",
        options?.signal ? { signal: options.signal } : undefined,
      );
    },

    async uploadPlatformFont(bytes, options) {
      const size = byteLengthOf(bytes);
      if (size <= 0) throw new Error(t("uFonts.err.fileEmpty"));
      if (size > MAX_PLATFORM_FONT_UPLOAD_BYTES) throw new Error(t("uFonts.err.fileTooLarge"));
      const params = new URLSearchParams();
      if (options?.fileName?.trim()) params.set("file_name", options.fileName.trim());
      if (options?.family?.trim()) params.set("family", options.family.trim());
      const qs = params.toString();
      const path = qs ? `/api/editor/fonts?${qs}` : "/api/editor/fonts";
      return deps.requestJson<PlatformFontUploadResponse>(path, {
        method: "POST",
        headers: { "Content-Type": "application/octet-stream" },
        body: toUploadBody(bytes),
        ...(options?.signal ? { signal: options.signal } : {}),
      });
    },

    async fetchPlatformFontBytes(fontId, signal) {
      if (!isValidAssetId(fontId)) throw new Error(t("host.error.requestFailed"));
      const blob = await deps.requestBinary(
        `/api/editor/fonts/${encodeURIComponent(fontId)}`,
        signal ? { signal } : undefined,
      );
      if (typeof blob.arrayBuffer === "function") {
        return blob.arrayBuffer();
      }
      return new Promise<ArrayBuffer>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => {
          if (reader.result instanceof ArrayBuffer) resolve(reader.result);
          else reject(new Error(t("uFonts.err.loadFailed")));
        };
        reader.onerror = () => reject(new Error(t("uFonts.err.loadFailed")));
        reader.readAsArrayBuffer(blob);
      });
    },

    async renamePlatformFont(fontId, family) {
      if (!isValidAssetId(fontId)) throw new Error(t("host.error.requestFailed"));
      return deps.requestJson<PlatformFontSummary>(
        `/api/editor/fonts/${encodeURIComponent(fontId)}`,
        {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ family }),
        },
      );
    },

    async deletePlatformFont(fontId) {
      if (!isValidAssetId(fontId)) throw new Error(t("host.error.requestFailed"));
      await deps.requestJson<null>(`/api/editor/fonts/${encodeURIComponent(fontId)}`, {
        method: "DELETE",
      });
    },
  };
}
