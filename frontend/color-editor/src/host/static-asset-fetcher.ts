import {
  createUnifiedSymbolLoader,
  createUnifiedTemplateLoader,
  type UnifiedSymbolLoader,
  type UnifiedTemplateLoader,
} from "../assets/unified-catalog.ts";
import { t } from "../i18n/index.ts";
import { type HostHttpError, isAuthError } from "./bridge.ts";
import type * as T from "./unified-host-types.ts";

const VERSIONED_COLOR_EDITOR_RE = /\/assets\/([A-Za-z0-9_-]+)\/color-editor(?:\/|$)/;
const VERSIONED_ASSET_PREFIX_RE = /^\/assets\/([A-Za-z0-9_-]+)$/;
const STATIC_JSON_NAME_RE = /^\/(?:assets\/[A-Za-z0-9_-]+\/)?[A-Za-z0-9][A-Za-z0-9._-]*\.json$/;

export type FetchLike = (input: string, init?: RequestInit) => Promise<Response>;

export interface StaticAssetFetcherOptions {
  readonly bridge?: T.UnifiedEditorHostBridge;
  readonly fetchImpl?: FetchLike;
  readonly onUnauthorized?: () => void;
}

export interface UnifiedAssetLoadersOptions extends StaticAssetFetcherOptions {
  readonly basePath?: string;
  readonly moduleUrl?: string;
}

export interface UnifiedAssetLoaders {
  readonly basePath: string;
  readonly fetchText: T.StaticAssetTextFetcher;
  readonly templateLoader: UnifiedTemplateLoader;
  readonly symbolLoader: UnifiedSymbolLoader;
}

function hasControlChars(value: string): boolean {
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) return true;
  }
  return false;
}

/**
 * Resolves the backend static asset prefix (`"/assets/<version>"` or `""` for root `"/"`).
 * Backend serves `templates-*.json` and `symbols-*.json` at `GET /assets/{version}/{asset_name}`
 * and `GET /{asset_name}`.
 */
export function resolveStaticAssetBasePath(explicitBasePath?: string, moduleUrl?: string): string {
  if (typeof explicitBasePath === "string") {
    const trimmed = explicitBasePath.trim();
    if (!trimmed || trimmed === "/") return "";
    if (
      hasControlChars(trimmed) ||
      trimmed.includes("..") ||
      trimmed.includes("\\") ||
      trimmed.includes("://") ||
      trimmed.startsWith("//")
    ) {
      throw new Error(t("host.error.requestFailed"));
    }
    const normalized = `/${trimmed.replace(/^\/+/, "").replace(/\/+$/, "")}`;
    if (!VERSIONED_ASSET_PREFIX_RE.test(normalized)) {
      throw new Error(t("host.error.requestFailed"));
    }
    return normalized;
  }

  const candidateUrl =
    moduleUrl ??
    (typeof import.meta !== "undefined" && typeof import.meta.url === "string"
      ? import.meta.url
      : "");
  if (!candidateUrl) return "";

  let pathname = candidateUrl;
  try {
    pathname = new URL(candidateUrl, "http://127.0.0.1").pathname;
  } catch {
    // Keep raw string when running in a non-URL harness.
  }
  const match = VERSIONED_COLOR_EDITOR_RE.exec(pathname);
  return match?.[1] ? `/assets/${match[1]}` : "";
}

/** Validates and normalizes a same-origin static JSON asset path served by `src/web_assets.rs`. */
export function normalizeStaticAssetPath(assetPath: string): string {
  const trimmed = assetPath.trim();
  if (
    !trimmed ||
    hasControlChars(trimmed) ||
    trimmed.includes("..") ||
    trimmed.includes("\\") ||
    trimmed.includes("?") ||
    trimmed.includes("#") ||
    trimmed.includes("://") ||
    trimmed.startsWith("//")
  ) {
    throw new Error(t("host.error.requestFailed"));
  }
  const withLeadingSlash = trimmed.startsWith("/") ? trimmed : `/${trimmed}`;
  if (!STATIC_JSON_NAME_RE.test(withLeadingSlash)) {
    throw new Error(t("host.error.requestFailed"));
  }
  return withLeadingSlash;
}

function makeHttpError(message: string, status: number): HostHttpError {
  const error = new Error(message) as HostHttpError;
  error.http = status;
  error.status = status;
  return error;
}

/** Creates a `StaticAssetTextFetcher` for `templates-*.json` and `symbols-*.json` in `host/`. */
export function createStaticAssetTextFetcher(
  options: StaticAssetFetcherOptions = {},
): T.StaticAssetTextFetcher {
  return async (assetPath: string): Promise<string> => {
    const normalized = normalizeStaticAssetPath(assetPath);
    if (options.bridge?.fetchStaticText) {
      return options.bridge.fetchStaticText(normalized);
    }

    const fetchFn: FetchLike | null =
      options.fetchImpl ??
      (typeof globalThis.fetch === "function" ? globalThis.fetch.bind(globalThis) : null);

    if (fetchFn) {
      const response = await fetchFn(normalized, {
        method: "GET",
        credentials: "same-origin",
        redirect: "error",
        headers: { Accept: "application/json, text/plain" },
      });
      if (!response.ok) {
        if (response.status === 401) options.onUnauthorized?.();
        throw makeHttpError(
          `${t("host.error.requestFailed")} (${String(response.status)})`,
          response.status,
        );
      }
      return response.text();
    }

    if (options.bridge?.apiBinary) {
      try {
        const blob = await options.bridge.apiBinary(normalized, { method: "GET" });
        return await blob.text();
      } catch (error) {
        if (isAuthError(error)) options.onUnauthorized?.();
        throw error;
      }
    }

    throw new Error(t("host.error.requestFailed"));
  };
}

/** Wires `createUnifiedTemplateLoader` & `createUnifiedSymbolLoader` with host static fetching. */
export function createUnifiedAssetLoaders(
  options: UnifiedAssetLoadersOptions = {},
): UnifiedAssetLoaders {
  const basePath = resolveStaticAssetBasePath(
    options.basePath ?? options.bridge?.staticAssetBasePath,
    options.moduleUrl,
  );
  const fetchText = createStaticAssetTextFetcher(options);
  return {
    basePath,
    fetchText,
    templateLoader: createUnifiedTemplateLoader({ fetchText, basePath }),
    symbolLoader: createUnifiedSymbolLoader({ fetchText, basePath }),
  };
}
