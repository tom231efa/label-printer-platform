import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import type { UnifiedDocument } from "./unified-schema.ts";
import { extractUnifiedAssetReferences, validateUnifiedDocument } from "./unified-validate.ts";

interface V3ManifestEntry {
  file: string;
  source_kind: string;
  source_id: string;
  transform: string;
  color_mode: string;
  object_count: number;
  group_count: number;
  asset_references: string[];
}

interface V3Manifest {
  schema_version: number;
  generator: string;
  count: number;
  fixtures: V3ManifestEntry[];
}

interface V3InvalidManifestEntry {
  id: string;
  file: string;
  reason: string;
  expected_frontend_codes: string[];
}

interface V3InvalidManifest {
  schema_version: number;
  count: number;
  fixtures: V3InvalidManifestEntry[];
}

const REPO_ROOT = path.resolve(process.cwd(), "../..");
const FIXTURE_ROOT = path.join(REPO_ROOT, "tests", "fixtures", "unified-editor");
const V3_DIR = path.join(FIXTURE_ROOT, "v3");
const V3_INVALID_DIR = path.join(FIXTURE_ROOT, "v3-invalid");
const GENERATOR_SCRIPT = path.join(FIXTURE_ROOT, "generate-v3-fixtures.mjs");
const REGEN_CMD = "node tests/fixtures/unified-editor/generate-v3-fixtures.mjs";

function listJsonFiles(rootDir: string, prefix = ""): string[] {
  const out: string[] = [];
  for (const dirent of fs.readdirSync(rootDir, { withFileTypes: true })) {
    const rel = prefix ? `${prefix}/${dirent.name}` : dirent.name;
    const abs = path.join(rootDir, dirent.name);
    if (dirent.isDirectory()) out.push(...listJsonFiles(abs, rel));
    else if (dirent.isFile() && dirent.name.endsWith(".json")) out.push(rel);
  }
  return out.sort();
}

describe("unified v3 frontend/backend contract fixtures", () => {
  it("matches freshly generated v3 fixtures byte-for-byte", () => {
    try {
      execFileSync(process.execPath, [GENERATOR_SCRIPT, "--check"], {
        cwd: REPO_ROOT,
        encoding: "utf8",
        stdio: "pipe",
      });
    } catch (err) {
      const stderr = err instanceof Error && "stderr" in err ? String(err.stderr) : String(err);
      throw new Error(
        `Committed v3 contract fixtures drifted from generator output. Re-run:\n  ${REGEN_CMD}\n\n${stderr}`,
      );
    }
  });

  it("validates every committed v3 fixture and matches manifest asset_references", () => {
    const manifest = JSON.parse(
      fs.readFileSync(path.join(V3_DIR, "manifest.json"), "utf8"),
    ) as V3Manifest;

    expect(manifest.schema_version).toBe(3);
    expect(manifest.fixtures.length).toBe(manifest.count);
    expect(manifest.count).toBeGreaterThanOrEqual(150);

    const diskFiles = listJsonFiles(V3_DIR).filter((f) => f !== "manifest.json");
    const manifestFiles = manifest.fixtures.map((f) => f.file).sort();
    expect(diskFiles).toEqual(manifestFiles);

    for (const entry of manifest.fixtures) {
      const doc = JSON.parse(
        fs.readFileSync(path.join(V3_DIR, entry.file), "utf8"),
      ) as UnifiedDocument;
      const result = validateUnifiedDocument(doc);
      expect(result.issues, `Fixture ${entry.file} failed frontend validation`).toEqual([]);
      expect(result.valid).toBe(true);
      expect(doc.color_mode).toBe(entry.color_mode);
      expect(doc.objects.length).toBe(entry.object_count);
      expect(doc.groups.length).toBe(entry.group_count);
      expect(extractUnifiedAssetReferences(doc)).toEqual(entry.asset_references);
    }
  });

  it("rejects every invalid v3 contract fixture with its expected frontend error codes", () => {
    const manifest = JSON.parse(
      fs.readFileSync(path.join(V3_INVALID_DIR, "manifest.json"), "utf8"),
    ) as V3InvalidManifest;

    expect(manifest.fixtures.length).toBe(manifest.count);
    expect(manifest.count).toBeGreaterThanOrEqual(40);

    const diskFiles = listJsonFiles(V3_INVALID_DIR).filter((f) => f !== "manifest.json");
    const manifestFiles = manifest.fixtures.map((f) => f.file).sort();
    expect(diskFiles).toEqual(manifestFiles);

    for (const entry of manifest.fixtures) {
      const doc: unknown = JSON.parse(
        fs.readFileSync(path.join(V3_INVALID_DIR, entry.file), "utf8"),
      );
      const result = validateUnifiedDocument(doc);
      expect(result.valid, `Invalid fixture ${entry.file} unexpectedly passed`).toBe(false);
      const codes = new Set<string>(result.issues.map((i) => i.code));
      for (const expectedCode of entry.expected_frontend_codes) {
        expect(
          codes.has(expectedCode),
          `Invalid fixture ${entry.file} missing expected code ${expectedCode}; got ${JSON.stringify([...codes])}`,
        ).toBe(true);
      }
    }
  });

  it("ignores unknown extra fields consistently with backend forward-compatibility policy", () => {
    const sample = JSON.parse(
      fs.readFileSync(path.join(V3_DIR, "synthetic/full-contract-v3.json"), "utf8"),
    ) as Record<string, unknown>;
    const augmented = {
      ...sample,
      future_top_level_flag: true,
      canvas: { ...(sample.canvas as Record<string, unknown>), future_canvas_hint: "v4" },
      objects: (sample.objects as Record<string, unknown>[]).map((obj, i) =>
        i === 0 ? { ...obj, future_object_meta: { tag: "experimental" } } : obj,
      ),
    };
    expect(validateUnifiedDocument(augmented).issues).toEqual([]);
  });
});
