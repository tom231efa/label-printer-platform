import { t } from "../i18n/index.ts";

export const MAX_ASSET_UPLOAD_BYTES = 10 * 1024 * 1024;
const ASSET_ID_RE = /^sha256_[0-9a-f]{64}$/;
const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export function isValidAssetId(assetId: string): boolean {
  return ASSET_ID_RE.test(assetId);
}

export function isValidUuid(id: string): boolean {
  return UUID_RE.test(id);
}

function stripControlChars(text: string): string {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    out += code < 0x20 || code === 0x7f ? " " : text[i];
  }
  return out;
}

export function generateUuid(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i++) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  const b6 = bytes[6] ?? 0;
  const b8 = bytes[8] ?? 0;
  bytes[6] = (b6 & 0x0f) | 0x40;
  bytes[8] = (b8 & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

export function base64ToBytes(base64: string): Uint8Array<ArrayBuffer> {
  if (typeof Buffer !== "undefined" && typeof atob !== "function") {
    const buf = Buffer.from(base64, "base64");
    const out = new Uint8Array(new ArrayBuffer(buf.length));
    out.set(buf);
    return out;
  }
  const binary = atob(base64);
  const out = new Uint8Array(new ArrayBuffer(binary.length));
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

export function utf8ByteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

export function normalizeResourceName(raw: string, fallback = t("shell.untitled")): string {
  const cleaned = stripControlChars(raw).trim();
  const base = cleaned.length > 0 ? cleaned : fallback;
  if (utf8ByteLength(base) <= 200) return base;
  let truncated = "";
  for (const ch of base) {
    const next = truncated + ch;
    if (utf8ByteLength(next) > 200) break;
    truncated = next;
  }
  return truncated.trim() || fallback;
}
