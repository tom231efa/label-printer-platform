#!/usr/bin/env node
/**
 * Static architecture guard for `frontend/color-editor/src/`:
 * 1. Enforces the module layering and forbidden dependency directions.
 * 2. Enforces the 800-line ceiling on every .ts, .tsx, and .css file.
 *
 * Exits with code 1 and prints every violation (file, line, rule, detail) when any rule fails.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const DEFAULT_MAX_LINES = 800;

export const SHARED_MONO_LAYER = "shared-mono";

export const KNOWN_LAYERS = Object.freeze([
  "model",
  SHARED_MONO_LAYER,
  "store",
  "assets",
  "ui",
  "canvas",
  "features",
  "host",
  "app",
  "i18n",
  "root",
]);

export const PLANNED_FEATURE_DOMAINS = Object.freeze([
  "crop-modal",
  "inspector",
  "print-dialog",
  "ribbon",
  "shell",
  "color-mode",
  "layers",
  "status-bar",
  "data-merge",
  "sequence",
  "layouts",
  "fonts",
  "insert-tools",
  "library",
]);

const CHECKED_EXTENSIONS = new Set([".ts", ".tsx", ".css"]);
const JS_TS_EXTENSIONS = new Set([".ts", ".tsx"]);

const MODEL_ALLOWED_EXTERNAL = new Set(["colord"]);
const TEST_FILE_RE = /\.test\.tsx?$/;

const MODEL_FORBIDDEN_DOM_GLOBALS = new Set([
  "window",
  "document",
  "navigator",
  "localStorage",
  "sessionStorage",
  "HTMLElement",
  "HTMLCanvasElement",
  "CanvasRenderingContext2D",
  "ImageBitmap",
  "XMLHttpRequest",
]);

const FRAMEWORK_PACKAGES = new Set([
  "react",
  "react-dom",
  "konva",
  "react-konva",
  "zustand",
  "immer",
  "react-colorful",
  "react-easy-crop",
  "happy-dom",
]);

/**
 * Strips // comments, block comments, and string/template contents while preserving
 * exact line breaks so line numbers stay accurate. Also returns a comments-only-stripped
 * string so import/export specifiers remain intact.
 */
function stripComments(source) {
  const out = [];
  let i = 0;
  const n = source.length;
  let quote = null;

  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];

    if (quote) {
      out.push(ch);
      if (ch === "\\" && i + 1 < n) {
        out.push(next);
        i += 2;
        continue;
      }
      if (ch === quote) {
        quote = null;
      }
      i++;
      continue;
    }

    if (ch === "/" && next === "/") {
      out.push(" ", " ");
      i += 2;
      while (i < n && source[i] !== "\n") {
        out.push(" ");
        i++;
      }
      continue;
    }

    if (ch === "/" && next === "*") {
      out.push(" ", " ");
      i += 2;
      while (i < n && !(source[i] === "*" && source[i + 1] === "/")) {
        out.push(source[i] === "\n" ? "\n" : " ");
        i++;
      }
      if (i < n) {
        out.push(" ", " ");
        i += 2;
      }
      continue;
    }

    if (ch === '"' || ch === "'" || ch === "`") {
      quote = ch;
    }
    out.push(ch);
    i++;
  }

  return out.join("");
}

/**
 * Replaces string and template literal contents (preserving newlines) with spaces so identifier
 * scans never trigger on text literals.
 */
function stripStrings(commentFreeSource) {
  const out = [];
  let i = 0;
  const n = commentFreeSource.length;

  while (i < n) {
    const ch = commentFreeSource[i];
    if (ch === '"' || ch === "'") {
      const q = ch;
      out.push(" ");
      i++;
      while (i < n) {
        const c = commentFreeSource[i];
        if (c === "\\" && i + 1 < n) {
          out.push(" ", commentFreeSource[i + 1] === "\n" ? "\n" : " ");
          i += 2;
          continue;
        }
        out.push(c === "\n" ? "\n" : " ");
        i++;
        if (c === q) break;
      }
      continue;
    }
    if (ch === "`") {
      out.push(" ");
      i++;
      let depth = 0;
      while (i < n) {
        const c = commentFreeSource[i];
        if (c === "\\" && i + 1 < n) {
          out.push(" ", commentFreeSource[i + 1] === "\n" ? "\n" : " ");
          i += 2;
          continue;
        }
        if (depth === 0 && c === "$" && commentFreeSource[i + 1] === "{") {
          depth = 1;
          out.push(" ", " ");
          i += 2;
          continue;
        }
        if (depth > 0) {
          if (c === "{") depth++;
          else if (c === "}") depth--;
          out.push(depth === 0 ? " " : c);
          i++;
          continue;
        }
        out.push(c === "\n" ? "\n" : " ");
        i++;
        if (c === "`") break;
      }
      continue;
    }
    out.push(ch);
    i++;
  }

  return out.join("");
}

function lineOfIndex(text, index) {
  let line = 1;
  for (let i = 0; i < index; i++) {
    if (text[i] === "\n") line++;
  }
  return line;
}

function countLines(content) {
  if (content.length === 0) return 0;
  const trimmed = content.endsWith("\n") ? content.slice(0, -1) : content;
  if (trimmed.length === 0) return 1;
  return trimmed.split("\n").length;
}

function isTypeOnlyClause(clause) {
  if (!clause) return false;
  const trimmed = clause.trim();
  if (/^type\b/.test(trimmed)) return true;
  const braced = trimmed.match(/^\{([\s\S]*)\}$/);
  if (!braced) return false;
  const items = braced[1]
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
  return items.length > 0 && items.every((item) => /^type\s+/.test(item));
}

function extractImportSpecifiers(commentFreeSource) {
  const results = [];
  const fromRe = /\b(?:import|export)\s+([^"'`;=]*?)\s+from\s+["']([^"']+)["']/g;
  let match;
  while ((match = fromRe.exec(commentFreeSource)) !== null) {
    results.push({
      specifier: match[2],
      line: lineOfIndex(commentFreeSource, match.index),
      isTypeOnly: isTypeOnlyClause(match[1]),
    });
  }

  for (const re of [
    /\bimport\s+["']([^"']+)["']/g,
    /\bimport\s*\(\s*["']([^"']+)["']\s*\)/g,
    /\brequire\s*\(\s*["']([^"']+)["']\s*\)/g,
  ]) {
    while ((match = re.exec(commentFreeSource)) !== null) {
      results.push({
        specifier: match[1],
        line: lineOfIndex(commentFreeSource, match.index),
        isTypeOnly: false,
      });
    }
  }
  return results;
}

function normalizePosix(p) {
  return p.split(path.sep).join("/");
}

function packageRootName(specifier) {
  if (specifier.startsWith("node:")) return specifier;
  if (specifier.startsWith("@")) {
    const parts = specifier.split("/");
    return parts.length >= 2 ? `${parts[0]}/${parts[1]}` : specifier;
  }
  return specifier.split("/")[0];
}

function classifySourceFile(relPosix) {
  const segments = relPosix.split("/");
  if (segments.length === 1) {
    return { layer: "root", featureDomain: null, isTest: TEST_FILE_RE.test(relPosix) };
  }
  const layer = segments[0];
  const featureDomain = layer === "features" && segments.length >= 3 ? segments[1] : null;
  return { layer, featureDomain, isTest: TEST_FILE_RE.test(relPosix) };
}

function resolveRelativeTarget(srcRoot, fileAbs, specifier) {
  const resolved = path.resolve(path.dirname(fileAbs), specifier);
  const rel = normalizePosix(path.relative(srcRoot, resolved));
  if (rel.startsWith("..")) {
    return { outsideSrc: true, rel, layer: "outside", featureDomain: null, stem: rel };
  }
  const withoutExt = rel.replace(/\.(?:tsx?|jsx?|mjs|cjs|css)$/, "");
  const segments = withoutExt.split("/");
  const layer = segments.length === 1 ? "root" : segments[0];
  const featureDomain = layer === "features" && segments.length >= 2 ? segments[1] : null;
  return { outsideSrc: false, rel, layer, featureDomain, stem: withoutExt };
}

function isOutsideWebTarget(relPosix) {
  return relPosix.startsWith("..") && /(?:^|\/)web(?:\/|$)/.test(relPosix);
}

function isAllowedFeatureCanvasTarget(stem) {
  return stem === "canvas/export-renderer" || stem === "canvas/export" || stem.startsWith("canvas/export/");
}

function resolveExistingSourceFile(srcRoot, fileAbs, specifier) {
  const base = path.resolve(path.dirname(fileAbs), specifier);
  const candidates = [
    base,
    `${base}.ts`,
    `${base}.tsx`,
    path.join(base, "index.ts"),
    path.join(base, "index.tsx"),
  ];
  for (const candidate of candidates) {
    if (!fs.existsSync(candidate) || !fs.statSync(candidate).isFile()) continue;
    const rel = normalizePosix(path.relative(srcRoot, candidate));
    if (!rel.startsWith("..") && JS_TS_EXTENSIONS.has(path.extname(candidate)) && !candidate.endsWith(".d.ts")) {
      return rel;
    }
  }
  return null;
}

function scanCircularDependencies(runtimeGraph, violations) {
  const state = new Map();
  const stack = [];
  const reported = new Set();

  function dfs(node) {
    state.set(node, 1);
    stack.push(node);
    for (const edge of runtimeGraph.get(node) ?? []) {
      const next = edge.target;
      const nextState = state.get(next) ?? 0;
      if (nextState === 1) {
        const startIdx = stack.indexOf(next);
        const cycle = [...stack.slice(startIdx), next];
        const key = cycle.slice(0, -1).sort().join("|");
        if (!reported.has(key)) {
          reported.add(key);
          violations.push({
            file: node,
            line: edge.line,
            rule: "no-circular-dependency",
            detail: `Circular runtime import detected: ${cycle.join(" -> ")}`,
          });
        }
      } else if (nextState === 0 && runtimeGraph.has(next)) {
        dfs(next);
      }
    }
    stack.pop();
    state.set(node, 2);
  }

  for (const node of [...runtimeGraph.keys()].sort()) {
    if ((state.get(node) ?? 0) === 0) dfs(node);
  }
}

function prevNonWsChar(text, idx) {
  for (let i = idx - 1; i >= 0; i--) {
    const c = text[i];
    if (c !== " " && c !== "\t" && c !== "\r" && c !== "\n") {
      return c;
    }
  }
  return "";
}

function nextNonWsToken(text, idx) {
  let i = idx;
  while (i < text.length && (text[i] === " " || text[i] === "\t")) i++;
  return text.slice(i, i + 2);
}

/**
 * Checks whether an identifier occurrence at [start, end) is a property key (e.g. `{ document: x }`
 * or interface field `document?: Foo`) rather than a global reference.
 */
function isPropertyKeyOrMember(code, start, end) {
  const prev = prevNonWsChar(code, start);
  if (prev === ".") return true;

  const next = nextNonWsToken(code, end);
  const followedByColon = next.startsWith(":") || next.startsWith("?:");
  if (followedByColon && prev !== "?") {
    return true;
  }
  return false;
}

function scanModelDomGlobals(codeNoStrings, relPath, violations) {
  // Check explicit globalThis.<dom> first
  const globalThisRe = /\bglobalThis\s*\.\s*([A-Za-z_$][A-Za-z0-9_$]*)/g;
  let gm;
  while ((gm = globalThisRe.exec(codeNoStrings)) !== null) {
    if (MODEL_FORBIDDEN_DOM_GLOBALS.has(gm[1])) {
      violations.push({
        file: relPath,
        line: lineOfIndex(codeNoStrings, gm.index),
        rule: "model-no-framework-or-dom",
        detail: `model/ must not access browser global "globalThis.${gm[1]}"`,
      });
    }
  }

  const identRe = /\b([A-Za-z_$][A-Za-z0-9_$]*)\b/g;
  let m;
  while ((m = identRe.exec(codeNoStrings)) !== null) {
    const name = m[1];
    if (!MODEL_FORBIDDEN_DOM_GLOBALS.has(name)) continue;
    if (isPropertyKeyOrMember(codeNoStrings, m.index, m.index + name.length)) continue;
    violations.push({
      file: relPath,
      line: lineOfIndex(codeNoStrings, m.index),
      rule: "model-no-framework-or-dom",
      detail: `model/ must not reference browser/DOM global "${name}"`,
    });
  }
}

function scanNetworkAndBrowserAuth(codeNoStrings, relPath, violations) {
  const checks = [
    {
      re: /\b(?:window|globalThis)\s*\.\s*fetch\b/g,
      detail: 'Direct "fetch" call is only allowed inside host/',
    },
    {
      re: /\bfetch\s*\(/g,
      filter: (match) => prevNonWsChar(codeNoStrings, match.index) !== ".",
      detail: 'Direct "fetch()" call is only allowed inside host/',
    },
    {
      re: /\bXMLHttpRequest\b/g,
      filter: (match) => !isPropertyKeyOrMember(codeNoStrings, match.index, match.index + 14),
      detail: 'Direct "XMLHttpRequest" usage is only allowed inside host/',
    },
    {
      re: /\bdocument\s*\.\s*cookie\b/g,
      detail: 'Reading or writing "document.cookie" is only allowed inside host/',
    },
    {
      re: /\b(?:window|globalThis)\s*\.\s*location\b/g,
      detail: 'Accessing "location" is only allowed inside host/',
    },
    {
      re: /\blocation\b/g,
      filter: (match) => !isPropertyKeyOrMember(codeNoStrings, match.index, match.index + 8),
      detail: 'Accessing global "location" is only allowed inside host/',
    },
  ];

  for (const check of checks) {
    let m;
    while ((m = check.re.exec(codeNoStrings)) !== null) {
      if (check.filter && !check.filter(m)) continue;
      violations.push({
        file: relPath,
        line: lineOfIndex(codeNoStrings, m.index),
        rule: "no-direct-network-or-browser-auth",
        detail: check.detail,
      });
    }
  }
}

function checkImports(fileMeta, relPath, fileAbs, srcRoot, imports, violations) {
  const { layer, featureDomain, isTest } = fileMeta;

  for (const imp of imports) {
    const { specifier, line } = imp;
    const fail = (rule, detail) => violations.push({ file: relPath, line, rule, detail });

    if (!specifier.startsWith(".")) {
      const pkg = packageRootName(specifier);
      if (layer === "model") {
        const allowedInTest = isTest && (pkg === "vitest" || pkg.startsWith("node:"));
        if (!MODEL_ALLOWED_EXTERNAL.has(pkg) && !allowedInTest) {
          fail("model-no-framework-or-dom", `model/ must not import "${specifier}"`);
        }
      } else if (layer === "ui" && (pkg === "zustand" || pkg === "konva" || pkg === "react-konva")) {
        fail("ui-no-store-or-host", `ui/ must stay stateless and must not import "${specifier}"`);
      } else if (
        layer === "store" &&
        (pkg === "react" || pkg === "react-dom" || pkg === "konva" || pkg === "react-konva")
      ) {
        fail("store-layer-boundary", `store/ must not import UI/canvas package "${specifier}"`);
      } else if (layer === SHARED_MONO_LAYER && FRAMEWORK_PACKAGES.has(pkg)) {
        fail("shared-mono-layer-boundary", `shared-mono/ must stay framework-free and must not import "${specifier}"`);
      } else if (layer === "assets" && FRAMEWORK_PACKAGES.has(pkg)) {
        fail("assets-layer-boundary", `assets/ must not import framework package "${specifier}"`);
      }
      continue;
    }

    const target = resolveRelativeTarget(srcRoot, fileAbs, specifier);

    if (layer === SHARED_MONO_LAYER) {
      if (target.outsideSrc) {
        if (!isOutsideWebTarget(target.rel)) {
          fail("shared-mono-layer-boundary", `shared-mono/ may only bridge modules under web/, got "${specifier}" (${target.rel})`);
        }
      } else if (![SHARED_MONO_LAYER, "model"].includes(target.layer)) {
        fail("shared-mono-layer-boundary", `shared-mono/ may only import from shared-mono/, model/, or web/, got "${specifier}"`);
      }
      continue;
    }

    if (target.outsideSrc && !isTest) {
      const rule = layer === "model" ? "model-no-framework-or-dom" : "no-direct-outside-src";
      fail(rule, `${layer}/ must not import outside src/ directly ("${specifier}"); bridge shared web/ logic via shared-mono/`);
      continue;
    }

    if (layer === "model" && target.layer !== "model") {
      fail("model-no-framework-or-dom", `model/ may only import from model/, got "${specifier}" (${target.rel})`);
    } else if (layer === "ui" && ["store", "host", "canvas", "features", "app", "root"].includes(target.layer)) {
      fail("ui-no-store-or-host", `ui/ must not import from ${target.layer}/ ("${specifier}")`);
    } else if (layer === "canvas" && ["host", "features", "app", "root"].includes(target.layer)) {
      fail("canvas-no-host", `canvas/ must not import from ${target.layer}/ ("${specifier}")`);
    } else if (layer === "features") {
      if (
        target.layer === "features" &&
        featureDomain !== null &&
        target.featureDomain !== null &&
        featureDomain !== target.featureDomain
      ) {
        fail("features-no-cross-domain", `features/${featureDomain}/ must not import from features/${target.featureDomain}/ ("${specifier}")`);
      } else if (target.layer === "canvas" && !isAllowedFeatureCanvasTarget(target.stem)) {
        fail("features-canvas-export-only", `features/ may only import canvas/export-renderer or canvas/export/*, got "${specifier}"`);
      } else if (target.layer === "root" || target.layer === "app") {
        fail("features-no-cross-domain", `features/ must not import ${target.layer}/ ("${specifier}")`);
      }
    } else if (layer === "store" && ["canvas", "features", "ui", "host", "assets", "app", "root"].includes(target.layer)) {
      fail("store-layer-boundary", `store/ may only import from store/, model/, and shared-mono/, got "${specifier}"`);
    } else if (layer === "assets" && ["store", "canvas", "features", "ui", "host", "app", "root"].includes(target.layer)) {
      fail("assets-layer-boundary", `assets/ may only import from assets/, model/, and shared-mono/, got "${specifier}"`);
    } else if (layer === "host" && ["features", "ui", "app", "root"].includes(target.layer)) {
      fail("host-layer-boundary", `host/ must not import from ${target.layer}/ ("${specifier}")`);
    } else if (layer === "app" && target.layer === "root") {
      fail("app-layer-boundary", `app/ must not import root entry ("${specifier}")`);
    }
  }
}

function collectFiles(dir, result = []) {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  entries.sort((a, b) => a.name.localeCompare(b.name));
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectFiles(full, result);
    } else if (entry.isFile() && CHECKED_EXTENSIONS.has(path.extname(entry.name))) {
      result.push(full);
    }
  }
  return result;
}

export function checkColorEditorDeps(srcRoot, options = {}) {
  const maxLines = options.maxLines ?? DEFAULT_MAX_LINES;
  const resolvedRoot = path.resolve(srcRoot);
  if (!fs.existsSync(resolvedRoot) || !fs.statSync(resolvedRoot).isDirectory()) {
    return {
      ok: false,
      checkedFiles: 0,
      violations: [
        {
          file: resolvedRoot,
          line: 0,
          rule: "missing-source-root",
          detail: `Source directory does not exist: ${resolvedRoot}`,
        },
      ],
    };
  }

  const files = collectFiles(resolvedRoot);
  const violations = [];
  const runtimeGraph = new Map();

  for (const fileAbs of files) {
    const relPath = normalizePosix(path.relative(resolvedRoot, fileAbs));
    const content = fs.readFileSync(fileAbs, "utf8");
    const lineCount = countLines(content);

    if (lineCount > maxLines) {
      violations.push({
        file: relPath,
        line: lineCount,
        rule: "max-file-lines",
        detail: `File has ${lineCount} lines, exceeding the ${maxLines}-line limit`,
      });
    }

    const ext = path.extname(fileAbs);
    if (!JS_TS_EXTENSIONS.has(ext) || fileAbs.endsWith(".d.ts")) {
      continue;
    }

    const fileMeta = classifySourceFile(relPath);
    const commentFree = stripComments(content);
    const imports = extractImportSpecifiers(commentFree);
    checkImports(fileMeta, relPath, fileAbs, resolvedRoot, imports, violations);

    if (!fileMeta.isTest) {
      const edges = [];
      for (const imp of imports) {
        if (imp.isTypeOnly || !imp.specifier.startsWith(".")) continue;
        const resolvedRel = resolveExistingSourceFile(resolvedRoot, fileAbs, imp.specifier);
        if (resolvedRel && resolvedRel !== relPath) {
          edges.push({ target: resolvedRel, line: imp.line });
        }
      }
      runtimeGraph.set(relPath, edges);
    }

    const codeNoStrings = stripStrings(commentFree);
    if (fileMeta.layer === "model") {
      scanModelDomGlobals(codeNoStrings, relPath, violations);
    }
    if (fileMeta.layer !== "host" && !fileMeta.isTest) {
      scanNetworkAndBrowserAuth(codeNoStrings, relPath, violations);
    }
  }

  scanCircularDependencies(runtimeGraph, violations);

  return {
    ok: violations.length === 0,
    checkedFiles: files.length,
    violations,
  };
}

function parseCliArgs(argv) {
  let root = null;
  let maxLines = DEFAULT_MAX_LINES;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--root" && i + 1 < argv.length) {
      root = argv[++i];
    } else if (arg === "--max-lines" && i + 1 < argv.length) {
      maxLines = Number(argv[++i]);
    }
  }
  return { root, maxLines };
}

const isMain =
  process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMain) {
  const scriptDir = path.dirname(fileURLToPath(import.meta.url));
  const defaultRoot = path.resolve(scriptDir, "..", "frontend", "color-editor", "src");
  const { root, maxLines } = parseCliArgs(process.argv.slice(2));
  const targetRoot = root ? path.resolve(root) : defaultRoot;
  const result = checkColorEditorDeps(targetRoot, { maxLines });

  if (!result.ok) {
    for (const v of result.violations) {
      console.error(`[${v.rule}] ${v.file}:${v.line} - ${v.detail}`);
    }
    console.error(
      `Color editor dependency check failed: ${result.violations.length} violation(s) across ${result.checkedFiles} file(s).`,
    );
    process.exit(1);
  }
  console.log(
    `Color editor dependency check passed (${result.checkedFiles} file(s), 0 violations).`,
  );
}
