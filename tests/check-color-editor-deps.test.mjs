import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { checkColorEditorDeps } from "../scripts/check-color-editor-deps.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SCRIPT_PATH = path.join(REPO_ROOT, "scripts", "check-color-editor-deps.mjs");
const REAL_SRC_ROOT = path.join(REPO_ROOT, "frontend", "color-editor", "src");

function withTempTree(files, fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "color-editor-deps-test-"));
  try {
    for (const [relPath, content] of Object.entries(files)) {
      const abs = path.join(dir, relPath);
      fs.mkdirSync(path.dirname(abs), { recursive: true });
      fs.writeFileSync(abs, content, "utf8");
    }
    return fn(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function runCli(rootDir) {
  return spawnSync(process.execPath, [SCRIPT_PATH, "--root", rootDir], {
    encoding: "utf8",
  });
}

test("current repository frontend/color-editor/src passes all architecture checks", () => {
  const result = checkColorEditorDeps(REAL_SRC_ROOT);
  assert.equal(result.ok, true, JSON.stringify(result.violations, null, 2));
  assert.ok(result.checkedFiles >= 8);

  const cli = runCli(REAL_SRC_ROOT);
  assert.equal(cli.status, 0, cli.stderr);
});

test("allows valid top-down DAG imports and ignores comments, strings, and property keys", () => {
  withTempTree(
    {
      "model/schema.ts": [
        "// Mentions window, document, fetch, and location only inside comments.",
        'export const note = "document.cookie window.location fetch()";',
        "export interface Result { document: string; location?: string; }",
        "export function wrap(v: string): Result { return { document: v }; }",
      ].join("\n"),
      "store/editor-store.ts":
        'import { create } from "zustand";\nimport { wrap } from "../model/schema.ts";\nexport const s = [create, wrap];\n',
      "assets/catalog.ts":
        'import { wrap } from "../model/schema.ts";\nexport const catalog = wrap("ok");\n',
      "ui/IconButton.tsx":
        'import type { Result } from "../model/schema.ts";\nexport const btn = (r: Result) => r.document;\n',
      "canvas/export-renderer.ts":
        'import { s } from "../store/editor-store.ts";\nimport { catalog } from "../assets/catalog.ts";\nexport const render = () => [s, catalog];\n',
      "features/print-dialog/PrintDialog.tsx":
        'import { render } from "../../canvas/export-renderer.ts";\nimport { btn } from "../../ui/IconButton.tsx";\nimport { s } from "../../store/editor-store.ts";\nexport const dlg = () => [render, btn, s];\n',
      "features/inspector/TextInspector.tsx":
        'import { helper } from "./helper.ts";\nexport const inspect = () => helper();\n',
      "features/inspector/helper.ts": "export const helper = () => 1;\n",
      "host/api-client.ts":
        'import { s } from "../store/editor-store.ts";\nexport const ping = () => fetch("/api/overview", { headers: { c: document.cookie, h: location.hash } });\nexport { s };\n',
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, true, JSON.stringify(res.violations, null, 2));
    },
  );
});

test("blocks model/ from importing frameworks, upper layers, or referencing DOM globals", () => {
  withTempTree(
    {
      "model/bad-react.ts": 'import React from "react";\nexport const x = React;\n',
      "model/bad-konva.ts": 'import Konva from "konva";\nexport const k = Konva;\n',
      "model/bad-zustand.ts": 'import { create } from "zustand";\nexport const z = create;\n',
      "model/bad-layer.ts": 'import { s } from "../store/editor-store.ts";\nexport const y = s;\n',
      "model/bad-dynamic.ts":
        'export const load = () => import("konva");\nexport { s } from "../store/editor-store.ts";\n',
      "model/bad-dom.ts":
        "export const w = window.innerWidth;\nexport const d = document.createElement('div');\nexport const g = globalThis.document;\n",
      "store/editor-store.ts": "export const s = 1;\n",
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, false);
      const files = new Set(res.violations.map((v) => v.file));
      assert.ok(files.has("model/bad-react.ts"));
      assert.ok(files.has("model/bad-konva.ts"));
      assert.ok(files.has("model/bad-zustand.ts"));
      assert.ok(files.has("model/bad-layer.ts"));
      assert.ok(files.has("model/bad-dynamic.ts"));
      assert.ok(files.has("model/bad-dom.ts"));
      assert.ok(res.violations.every((v) => v.rule === "model-no-framework-or-dom"));

      const cli = runCli(dir);
      assert.notEqual(cli.status, 0);
      assert.match(cli.stderr, /model-no-framework-or-dom/);
      assert.match(cli.stderr, /model\/bad-dom\.ts/);
    },
  );
});

test("blocks ui/ from importing store/ or host/", () => {
  withTempTree(
    {
      "store/editor-store.ts": "export const s = 1;\n",
      "host/bridge.ts": "export const h = 1;\n",
      "ui/BadStoreButton.tsx": 'import { s } from "../store/editor-store.ts";\nexport const a = s;\n',
      "ui/BadHostButton.tsx": 'import { h } from "../host/bridge.ts";\nexport const b = h;\n',
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, false);
      assert.equal(res.violations.length, 2);
      assert.ok(res.violations.every((v) => v.rule === "ui-no-store-or-host"));
    },
  );
});

test("blocks canvas/ from importing host/ or calling fetch()", () => {
  withTempTree(
    {
      "host/api-client.ts": "export const upload = () => {};\n",
      "canvas/BadCanvas.tsx":
        'import { upload } from "../host/api-client.ts";\nexport const f = () => fetch("/api/x");\nexport { upload };\n',
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, false);
      const rules = new Set(res.violations.map((v) => v.rule));
      assert.ok(rules.has("canvas-no-host"));
      assert.ok(rules.has("no-direct-network-or-browser-auth"));
    },
  );
});

test("blocks cross-domain imports inside features/ and non-export imports from canvas/", () => {
  withTempTree(
    {
      "canvas/StageCanvas.tsx": "export const Stage = () => null;\n",
      "features/sidebar/Sidebar.tsx": "export const Sidebar = () => null;\n",
      "features/inspector/Inspector.tsx": [
        'import { Sidebar } from "../sidebar/Sidebar.tsx";',
        'import { Stage } from "../../canvas/StageCanvas.tsx";',
        "export const Inspector = () => [Sidebar, Stage];",
      ].join("\n"),
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, false);
      const rules = new Set(res.violations.map((v) => v.rule));
      assert.ok(rules.has("features-no-cross-domain"));
      assert.ok(rules.has("features-canvas-export-only"));
    },
  );
});

test("blocks fetch(), location, and document.cookie outside host/", () => {
  withTempTree(
    {
      "features/ribbon/Ribbon.tsx": [
        "export const a = () => fetch('/api/jobs');",
        "export const b = () => location.hash;",
        "export const c = () => document.cookie;",
      ].join("\n"),
      "store/print-slice.ts": "export const p = () => window.location.href;\n",
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, false);
      assert.equal(res.violations.length, 4);
      assert.ok(res.violations.every((v) => v.rule === "no-direct-network-or-browser-auth"));
    },
  );
});

test("blocks store/ and assets/ from reverse dependencies on upper layers", () => {
  withTempTree(
    {
      "canvas/StageCanvas.tsx": "export const Stage = () => null;\n",
      "store/bad-store.ts": 'import { Stage } from "../canvas/StageCanvas.tsx";\nexport const x = Stage;\n',
      "assets/bad-asset.ts": 'import { x } from "../store/bad-store.ts";\nexport const y = x;\n',
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, false);
      const rules = new Set(res.violations.map((v) => v.rule));
      assert.ok(rules.has("store-layer-boundary"));
      assert.ok(rules.has("assets-layer-boundary"));
    },
  );
});

test("enforces the 800-line ceiling on .ts, .tsx, and .css files", () => {
  const lines800 = Array.from({ length: 800 }, (_, i) => `export const v${i} = ${i};`).join("\n");
  const lines801Ts = `${lines800}\nexport const overflow = 801;\n`;
  const lines801Css = Array.from({ length: 801 }, (_, i) => `.c${i} { color: red; }`).join("\n");

  withTempTree(
    {
      "model/ok-800.ts": `${lines800}\n`,
      "ui/too-long.tsx": lines801Ts,
      "ui/too-long.css": lines801Css,
    },
    (dir) => {
      const res = checkColorEditorDeps(dir);
      assert.equal(res.ok, false);
      assert.equal(res.violations.length, 2);
      assert.ok(res.violations.every((v) => v.rule === "max-file-lines"));
      const files = new Set(res.violations.map((v) => v.file));
      assert.ok(!files.has("model/ok-800.ts"));
      assert.ok(files.has("ui/too-long.tsx"));
      assert.ok(files.has("ui/too-long.css"));

      const cli = runCli(dir);
      assert.notEqual(cli.status, 0);
      assert.match(cli.stderr, /max-file-lines/);
      assert.match(cli.stderr, /ui\/too-long\.css/);
    },
  );
});
