import { createHash } from "node:crypto";
import { describe, expect, it } from "vitest";
import {
  createDefaultDocument,
  createDefaultImageFilter,
  createDefaultImageObject,
  createDefaultTextObject,
} from "./schema.ts";
import {
  cloneDocument,
  computeDocumentFingerprint,
  deserializeDocument,
  extractAssetReferences,
  serializeDocument,
  sha256Hex,
} from "./serialize.ts";

describe("serialization, fingerprinting, and asset references", () => {
  it("matches standard SHA-256 test vectors and Node crypto across ASCII and UTF-8", () => {
    // NIST FIPS 180-4 standard test vectors
    expect(sha256Hex("")).toBe("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    expect(sha256Hex("abc")).toBe(
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    );

    const utf8Sample = "手工烘焙 · 50×85 mm 🍓";
    const expected = createHash("sha256").update(utf8Sample, "utf8").digest("hex");
    expect(sha256Hex(utf8Sample)).toBe(expected);
  });

  it("round-trips documents losslessly and produces identical output regardless of key order", () => {
    const doc = createDefaultDocument({ colorMode: "full_color", widthMm: 50, lengthMm: 85 });
    doc.objects.push(
      createDefaultTextObject("txt_01", { content: "手工烘焙", bold: true }),
      createDefaultImageObject("img_01", "sha256_abc123", 1200, 800),
    );

    const encoded = serializeDocument(doc);
    const decoded = deserializeDocument(encoded);
    expect(decoded.ok).toBe(true);
    if (decoded.ok) {
      expect(decoded.document).toEqual(doc);
      expect(serializeDocument(decoded.document)).toBe(encoded);
      expect(computeDocumentFingerprint(decoded.document)).toBe(computeDocumentFingerprint(doc));
    }

    // Reordering keys in top-level and nested objects yields identical serialization & fingerprint
    const reordered = {
      print_prefs: doc.print_prefs,
      objects: doc.objects,
      frame: doc.frame,
      background: { color: "#FFFFFF", kind: "color" as const },
      canvas: {
        reference_dpi: doc.canvas.reference_dpi,
        bleed_mm: doc.canvas.bleed_mm,
        margin_mm: {
          left: doc.canvas.margin_mm.left,
          bottom: doc.canvas.margin_mm.bottom,
          right: doc.canvas.margin_mm.right,
          top: doc.canvas.margin_mm.top,
        },
        margin_preset: doc.canvas.margin_preset,
        orientation: doc.canvas.orientation,
        auto_length: doc.canvas.auto_length,
        length_mm: doc.canvas.length_mm,
        width_mm: doc.canvas.width_mm,
      },
      color_mode: doc.color_mode,
      schema_version: doc.schema_version,
    };
    expect(serializeDocument(reordered)).toBe(encoded);
    expect(computeDocumentFingerprint(reordered)).toBe(computeDocumentFingerprint(doc));

    // Any content mutation changes the fingerprint
    const mutated = cloneDocument(doc);
    mutated.canvas.length_mm = 90;
    expect(computeDocumentFingerprint(mutated)).not.toBe(computeDocumentFingerprint(doc));
  });

  it("reports JSON syntax errors and validation failures cleanly on deserialize", () => {
    const badJson = deserializeDocument("{not valid json");
    expect(badJson).toEqual({ ok: false, error: "JSON_SYNTAX_ERROR", issues: [] });

    const badDoc = deserializeDocument(JSON.stringify({ schema_version: 1 }));
    expect(badDoc.ok).toBe(false);
    if (!badDoc.ok) {
      expect(badDoc.error).toBe("VALIDATION_FAILED");
      expect(badDoc.issues.some((i) => i.code === "SCHEMA_VERSION_UNSUPPORTED")).toBe(true);
    }
  });

  it("extracts deduplicated, sorted external asset references from background and image objects", () => {
    const doc = createDefaultDocument();
    expect(extractAssetReferences(doc)).toEqual([]);

    doc.background = {
      kind: "image",
      asset_id: "sha256_bg_001",
      fit: "cover",
      crop_rect: { x: 0, y: 0, w: 1, h: 1 },
      filter: createDefaultImageFilter(),
      opacity: 1,
    };
    doc.objects.push(
      createDefaultImageObject("img_1", "sha256_z_last", 400, 400),
      createDefaultImageObject("img_2", "sha256_a_first", 400, 400),
      createDefaultImageObject("img_3", "sha256_bg_001", 400, 400),
      createDefaultTextObject("txt_1", { content: "No asset here" }),
    );

    expect(extractAssetReferences(doc)).toEqual([
      "sha256_a_first",
      "sha256_bg_001",
      "sha256_z_last",
    ]);
  });
});
