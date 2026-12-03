import { spawn } from "node:child_process";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { build, type Plugin } from "vite";
import { describe, expect, it } from "vitest";

const VIRTUAL_ENTRY_ID = "virtual:unified-mono-bridge-parity-entry";
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

interface ParityFixtureResult {
  readonly id: string;
  readonly pass: boolean;
  readonly dimensionMismatch: boolean;
  readonly baselineSize: { width: number; height: number };
  readonly candidateSize: { width: number; height: number };
  readonly baselineNonWhitePixels: number;
  readonly candidateNonWhitePixels: number;
  readonly baselineWarnings: string[];
  readonly candidateWarnings: string[];
  readonly baselineRgbaSha256: string;
  readonly candidateRgbaSha256: string;
  readonly rgbaDiff: {
    readonly equal: boolean;
    readonly diffPixels: number;
    readonly diffBytes: number;
    readonly maxChannelDelta: number;
    readonly firstDiff: unknown;
  } | null;
}

interface ParitySuiteSummary {
  readonly total: number;
  readonly passed: number;
  readonly failed: number;
  readonly fixtureCount: number;
  readonly results: ParityFixtureResult[];
}

async function bundleMonoBridgeForChromium(): Promise<string> {
  const pkgRoot = resolve(import.meta.dirname, "../../..");
  const webRoot = resolve(pkgRoot, "../../web");
  const migratePath = resolve(pkgRoot, "src/model/migrate-v1.ts");
  const rendererPath = resolve(pkgRoot, "src/canvas/mono-bridge/mono-document-renderer.ts");
  const sharedMonoPath = resolve(pkgRoot, "src/shared-mono/index.ts");

  const entrySource = [
    `import { migrateV1ToV3 } from ${JSON.stringify(migratePath)};`,
    `import { renderUnifiedMonoDocument } from ${JSON.stringify(rendererPath)};`,
    `import { editorSymbols } from ${JSON.stringify(sharedMonoPath)};`,
    "globalThis.__UNIFIED_MONO_BRIDGE__ = {",
    "  migrateV1ToV3,",
    "  renderUnifiedMonoDocument,",
    "  SYMBOL_PACKS: editorSymbols.SYMBOL_PACKS,",
    "  buildSymbolLibrary: editorSymbols.buildSymbolLibrary,",
    "};",
  ].join("\n");

  const virtualPlugin: Plugin = {
    name: "virtual-mono-bridge-parity",
    resolveId(id) {
      if (id === VIRTUAL_ENTRY_ID) return RESOLVED_VIRTUAL_ID;
      return null;
    },
    load(id) {
      if (id === RESOLVED_VIRTUAL_ID) return entrySource;
      return null;
    },
  };

  const output = await build({
    configFile: false,
    logLevel: "silent",
    root: pkgRoot,
    plugins: [virtualPlugin],
    resolve: {
      alias: {
        "@mono": webRoot,
      },
    },
    build: {
      write: false,
      minify: false,
      sourcemap: false,
      target: "es2022",
      rolldownOptions: {
        input: VIRTUAL_ENTRY_ID,
        output: {
          format: "es",
          codeSplitting: false,
        },
      },
    },
  });

  const outputs = Array.isArray(output) ? output : [output];
  for (const item of outputs) {
    if ("output" in item) {
      for (const chunk of item.output) {
        if (chunk.type === "chunk" && chunk.isEntry) {
          return chunk.code;
        }
      }
    }
  }
  throw new Error("Failed to build in-memory mono-bridge bundle for pixel-parity test");
}

function buildNativeHarnessRunnerSource(harnessUrl: string): string {
  return `
import { createPixelParitySession, loadV1GoldenFixtures } from ${JSON.stringify(harnessUrl)};

async function readStdin() {
  const chunks = [];
  for await (const chunk of process.stdin) {
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString("utf8");
}

const bundleCode = await readStdin();
const fixtures = loadV1GoldenFixtures();
const session = await createPixelParitySession({
  backendOrigin: process.env.PIXEL_PARITY_BACKEND_URL || null,
});

try {
  await session.page.addScriptTag({ type: "module", content: bundleCode });
  await session.page.waitForFunction(() => Boolean(globalThis.__UNIFIED_MONO_BRIDGE__));

  const summary = await session.runV1ParitySuite(
    async (fixture, helpers) =>
      helpers.renderCandidateInPage(
        async ({ docInput, optsInput, catalog }) => {
          const bridge = globalThis.__UNIFIED_MONO_BRIDGE__;
          const api = async (url, method = "GET", body = null) => {
            const res = await fetch(url, {
              method,
              headers: body ? { "content-type": "application/json" } : undefined,
              body: body ? JSON.stringify(body) : undefined,
            });
            const data = await res.json();
            if (!res.ok) throw new Error(data?.error || "HTTP " + String(res.status));
            return data;
          };
          let cachedSymbols = globalThis.__UNIFIED_SYMBOL_LIB_PROMISE__ || null;
          const loadSymbolLibrary = () => {
            if (!cachedSymbols) {
              cachedSymbols = Promise.all(
                bridge.SYMBOL_PACKS.map(async (name) => {
                  const res = await fetch("/web/symbols-" + name + ".json");
                  if (!res.ok) throw new Error("HTTP " + String(res.status) + " for " + name);
                  return res.text();
                }),
              ).then((texts) => bridge.buildSymbolLibrary(texts.map((text) => JSON.parse(text))));
              globalThis.__UNIFIED_SYMBOL_LIB_PROMISE__ = cachedSymbols;
            }
            return cachedSymbols;
          };

          const v3Doc = bridge.migrateV1ToV3(docInput);
          const result = await bridge.renderUnifiedMonoDocument(v3Doc, {
            api,
            loadSymbolLibrary,
            row: optsInput.row || {},
            sequence: optsInput.sequence ?? v3Doc.sequence ?? null,
            index: typeof optsInput.index === "number" ? optsInput.index : 0,
            now: new Date(String(optsInput.now || "2026-04-15T09:30:00Z")),
            draft: Boolean(optsInput.draft ?? false),
            feed_dpi:
              typeof optsInput.feed_dpi === "number" ? optsInput.feed_dpi : v3Doc.canvas.dpi,
            head_dpi:
              typeof optsInput.head_dpi === "number" ? optsInput.head_dpi : v3Doc.canvas.dpi,
            dots_per_mm: typeof optsInput.dots_per_mm === "number" ? optsInput.dots_per_mm : null,
            mirror_output:
              typeof optsInput.mirror_output === "boolean"
                ? optsInput.mirror_output
                : v3Doc.mirror_output,
            barcodeTypes: catalog,
            encodePng: true,
          });

          const ctx = result.canvas.getContext("2d", { willReadFrequently: true });
          if (!ctx) throw new Error("2d context unavailable");
          const imageData = ctx.getImageData(0, 0, result.width, result.height);
          const bytes = new Uint8Array(
            imageData.data.buffer,
            imageData.data.byteOffset,
            imageData.data.byteLength,
          );
          let binary = "";
          const chunk = 0x8000;
          for (let i = 0; i < bytes.length; i += chunk) {
            binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
          }
          return {
            width: result.width,
            height: result.height,
            feed_dpi: result.feed_dpi,
            head_dpi: result.head_dpi,
            warnings: result.warnings || [],
            pngBase64: result.png_base64,
            rgbaBase64: btoa(binary),
          };
        },
        {
          docInput: fixture.doc,
          optsInput: fixture.renderOptions,
          catalog: helpers.barcodeTypes,
        },
      ),
    { verifyMonochrome: Boolean(process.env.PIXEL_PARITY_BACKEND_URL) },
  );

  process.stdout.write(JSON.stringify({ ...summary, fixtureCount: fixtures.length }));
} finally {
  await session.close();
}
`;
}

function runParitySuiteInNativeNode(bundleCode: string): Promise<ParitySuiteSummary> {
  const harnessPath = resolve(import.meta.dirname, "../../../../../tests/pixel-parity/harness.mjs");
  const runnerSource = buildNativeHarnessRunnerSource(pathToFileURL(harnessPath).href);

  return new Promise((resolvePromise, rejectPromise) => {
    const child = spawn(process.execPath, ["--input-type=module", "-e", runnerSource], {
      cwd: resolve(import.meta.dirname, "../../../../.."),
      stdio: ["pipe", "pipe", "pipe"],
      env: process.env,
    });
    const stdoutChunks: Buffer[] = [];
    const stderrChunks: Buffer[] = [];
    child.stdout.on("data", (chunk: Buffer) => stdoutChunks.push(chunk));
    child.stderr.on("data", (chunk: Buffer) => stderrChunks.push(chunk));
    child.on("error", rejectPromise);
    child.on("close", (code) => {
      const stdout = Buffer.concat(stdoutChunks).toString("utf8");
      const stderr = Buffer.concat(stderrChunks).toString("utf8");
      if (code !== 0) {
        rejectPromise(
          new Error(`Pixel-parity runner exited with code ${String(code)}:\n${stderr || stdout}`),
        );
        return;
      }
      try {
        resolvePromise(JSON.parse(stdout) as ParitySuiteSummary);
      } catch (error) {
        rejectPromise(
          new Error(`Failed to parse parity runner JSON: ${String(error)}\n${stdout}\n${stderr}`),
        );
      }
    });
    child.stdin.end(bundleCode, "utf8");
  });
}

describe("mono-bridge 18 golden v1 monochrome pixel-parity (zero RGBA diff)", () => {
  it("matches legacy web/editor-canvas.js pixel-for-pixel across all 18 v1 golden fixtures", async () => {
    const bundleCode = await bundleMonoBridgeForChromium();
    const summary = await runParitySuiteInNativeNode(bundleCode);

    expect(summary.fixtureCount).toBe(18);
    expect(summary.total).toBe(18);
    expect(summary.failed).toBe(0);
    for (const item of summary.results) {
      expect(item.dimensionMismatch, `${item.id}: dimension mismatch`).toBe(false);
      expect(item.candidateWarnings, `${item.id}: unexpected warnings`).toEqual([]);
      expect(item.candidateNonWhitePixels, `${item.id}: blank render`).toBeGreaterThan(0);
      expect(
        item.rgbaDiff?.diffPixels,
        `${item.id}: firstDiff=${JSON.stringify(item.rgbaDiff?.firstDiff)}`,
      ).toBe(0);
      expect(item.rgbaDiff?.diffBytes, `${item.id}: non-zero byte diff`).toBe(0);
      expect(item.candidateRgbaSha256, `${item.id}: RGBA SHA-256 mismatch`).toBe(
        item.baselineRgbaSha256,
      );
      expect(item.pass, `${item.id}: parity failed`).toBe(true);
    }
  }, 60_000);
});
