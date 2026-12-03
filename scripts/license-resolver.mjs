/**
 * SPDX expression parsing, permissive choice resolution, component license/notice
 * file discovery, and deduplicated notice bundling.
 */
import fs from "node:fs";
import path from "node:path";
import { SPDX_STANDARD_LICENSES } from "./spdx-standard-licenses.mjs";

export const LICENSE_PRIORITY = Object.freeze([
  "MIT",
  "MIT-0",
  "0BSD",
  "ISC",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "Zlib",
  "BSL-1.0",
  "Apache-2.0",
  "Apache-2.0 WITH LLVM-exception",
  "Unicode-3.0",
  "Unlicense",
  "CC0-1.0",
]);

export const STANDARD_FALLBACK_NOTE = "未随源码附带，使用标准文本";

const CODE_EXTENSIONS = new Set([
  ".rs",
  ".c",
  ".h",
  ".cc",
  ".cpp",
  ".go",
  ".js",
  ".mjs",
  ".cjs",
  ".ts",
  ".tsx",
  ".py",
  ".pl",
  ".sh",
  ".json",
  ".toml",
  ".yaml",
  ".yml",
  ".cmake",
]);

export function compareAscii(a, b) {
  if (a < b) return -1;
  if (a > b) return 1;
  return 0;
}

export function normalizeText(raw) {
  return raw
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .split("\n")
    .map((line) => line.replace(/[ \t]+$/g, ""))
    .join("\n")
    .trim();
}

function tokenizeSpdx(expr) {
  const tokens = [];
  let i = 0;
  while (i < expr.length) {
    const ch = expr[i];
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    if (ch === "(" || ch === ")" || ch === "/") {
      tokens.push(ch);
      i++;
      continue;
    }
    let start = i;
    while (i < expr.length && !/[\s()/]/.test(expr[i])) i++;
    tokens.push(expr.slice(start, i));
  }
  return tokens;
}

export function parseSpdxExpression(raw) {
  const expr = String(raw || "").trim();
  if (!expr) throw new Error("Empty SPDX license expression");
  const tokens = tokenizeSpdx(expr);
  let pos = 0;

  function parseOr() {
    let left = parseAnd();
    while (pos < tokens.length && (tokens[pos] === "OR" || tokens[pos] === "/")) {
      pos++;
      const right = parseAnd();
      left = { type: "OR", items: [...(left.type === "OR" ? left.items : [left]), right] };
    }
    return left;
  }

  function parseAnd() {
    let left = parseAtom();
    while (pos < tokens.length && tokens[pos] === "AND") {
      pos++;
      const right = parseAtom();
      left = { type: "AND", items: [...(left.type === "AND" ? left.items : [left]), right] };
    }
    return left;
  }

  function parseAtom() {
    if (pos >= tokens.length) throw new Error(`Unexpected end of SPDX expression: ${expr}`);
    if (tokens[pos] === "(") {
      pos++;
      const inner = parseOr();
      if (tokens[pos] !== ")") throw new Error(`Missing ')' in SPDX expression: ${expr}`);
      pos++;
      return inner;
    }
    const id = tokens[pos++];
    if (pos + 1 < tokens.length && tokens[pos] === "WITH") {
      pos++;
      const exc = tokens[pos++];
      return { type: "ID", id: `${id} WITH ${exc}` };
    }
    return { type: "ID", id };
  }

  const ast = parseOr();
  if (pos !== tokens.length) {
    throw new Error(`Unexpected token '${tokens[pos]}' in SPDX expression: ${expr}`);
  }
  return ast;
}

function licenseRank(id) {
  const idx = LICENSE_PRIORITY.indexOf(id);
  return idx >= 0 ? idx : LICENSE_PRIORITY.length + 100;
}

function evaluateSpdx(node) {
  if (node.type === "ID") {
    return { selected: [node.id], hadChoice: false };
  }
  if (node.type === "AND") {
    const selected = [];
    let hadChoice = false;
    for (const child of node.items) {
      const res = evaluateSpdx(child);
      hadChoice = hadChoice || res.hadChoice;
      for (const id of res.selected) {
        if (!selected.includes(id)) selected.push(id);
      }
    }
    return { selected, hadChoice };
  }
  const branches = node.items.map(evaluateSpdx);
  branches.sort((a, b) => {
    const aMax = Math.max(...a.selected.map(licenseRank));
    const bMax = Math.max(...b.selected.map(licenseRank));
    if (aMax !== bMax) return aMax - bMax;
    if (a.selected.length !== b.selected.length) return a.selected.length - b.selected.length;
    return compareAscii(a.selected.join(" AND "), b.selected.join(" AND "));
  });
  return { selected: branches[0].selected, hadChoice: true };
}

export function resolveSpdxChoice(declared) {
  const ast = parseSpdxExpression(declared);
  const { selected, hadChoice } = evaluateSpdx(ast);
  return {
    declared: declared.trim(),
    chosen: selected,
    chosenExpression: selected.join(" AND "),
    hadChoice,
  };
}

function isStubPointerFile(text) {
  if (text.length > 350) return false;
  if (/permission is hereby granted|redistribution and use|apache license|this software is provided/i.test(text)) {
    return false;
  }
  return (
    /^(?:[A-Za-z0-9._+-]+(?:\s+(?:OR|AND|\/)\s+[A-Za-z0-9._+-]+)*)$/i.test(text) ||
    /dual-licensed|distributed under the following|licensed under either|terms of either|terms of any/i.test(text)
  );
}

function filenameMatchesLicense(filename, spdxId) {
  const base = filename.toLowerCase();
  const id = spdxId.toLowerCase();
  if (id === "mit") return /mit/.test(base) && !/mit[-_]?0/.test(base);
  if (id === "mit-0") return /mit[-_]?0/.test(base);
  if (id === "0bsd") return /0bsd/.test(base);
  if (id === "apache-2.0") return /apache/.test(base) && !/llvm/.test(base);
  if (id === "apache-2.0 with llvm-exception") return /llvm/.test(base);
  if (id === "isc") return /\bisc\b|[-_.]isc/.test(base);
  if (id === "bsd-3-clause") return /bsd|whatwg|httprouter/.test(base);
  if (id === "bsd-2-clause") return /bsd/.test(base);
  if (id === "zlib") return /zlib/.test(base);
  if (id === "bsl-1.0") return /boost|bsl/.test(base);
  if (id === "unicode-3.0") return /unicode/.test(base);
  if (id === "unlicense") return /unlicense/.test(base);
  if (id === "cc0-1.0") return /cc0/.test(base);
  return false;
}

function contentMatchesLicense(text, spdxId) {
  const id = spdxId.toLowerCase();
  if (id === "mit") {
    return /Permission is hereby granted, free of charge/i.test(text) && /above copyright notice/i.test(text);
  }
  if (id === "mit-0") {
    return (
      /Permission is hereby granted, free of charge/i.test(text) &&
      !/above copyright notice/i.test(text)
    );
  }
  if (id === "0bsd") {
    return (
      /Permission to use, copy, modify, and\/or distribute/i.test(text) &&
      !/above copyright notice/i.test(text)
    );
  }
  if (id === "isc") {
    return (
      /Permission to use, copy, modify, and\/?or distribute/i.test(text) &&
      /above copyright notice/i.test(text)
    );
  }
  if (id === "apache-2.0" || id === "apache-2.0 with llvm-exception") {
    return /Apache License\s+Version 2\.0/i.test(text);
  }
  if (id === "bsd-3-clause") {
    return (
      /Redistribution and use in source and binary forms/i.test(text) &&
      /Neither the name of|endorse or promote products/i.test(text)
    );
  }
  if (id === "bsd-2-clause") {
    return (
      /Redistribution and use in source and binary forms/i.test(text) &&
      !/endorse or promote products/i.test(text)
    );
  }
  if (id === "zlib") return /This software is provided 'as-is'/i.test(text);
  if (id === "bsl-1.0") return /Boost Software License/i.test(text);
  if (id === "unicode-3.0") return /UNICODE LICENSE V3|Unicode, Inc/i.test(text);
  if (id === "unlicense") return /unencumbered software released into the public domain/i.test(text);
  if (id === "cc0-1.0") return /CC0 1\.0 Universal|Creative Commons/i.test(text);
  return false;
}

function walkNestedSrcNotices(rootDir) {
  const srcDir = path.join(rootDir, "src");
  if (!fs.existsSync(srcDir) || !fs.statSync(srcDir).isDirectory()) return [];
  const results = [];
  function walk(dir, relBase) {
    const entries = fs.readdirSync(dir, { withFileTypes: true });
    entries.sort((a, b) => compareAscii(a.name, b.name));
    for (const ent of entries) {
      if (ent.name.startsWith(".") || ent.name === "tests" || ent.name === "benches") continue;
      const full = path.join(dir, ent.name);
      const rel = `${relBase}/${ent.name}`;
      if (ent.isDirectory()) {
        if (fs.existsSync(path.join(full, "Cargo.toml"))) continue;
        walk(full, rel);
      } else if (ent.isFile()) {
        const ext = path.extname(ent.name).toLowerCase();
        if (CODE_EXTENSIONS.has(ext)) continue;
        if (/^(?:licen[cs]e|copying|notice|copyright)/i.test(ent.name)) {
          results.push({
            relPath: rel,
            text: normalizeText(fs.readFileSync(full, "utf8")),
          });
        }
      }
    }
  }
  walk(srcDir, "src");
  return results;
}

export function resolveComponentDocuments(component) {
  const choice = resolveSpdxChoice(component.declaredLicense);
  const dir = component.dir;
  const topFiles = [];
  if (dir && fs.existsSync(dir) && fs.statSync(dir).isDirectory()) {
    const names = fs.readdirSync(dir).sort(compareAscii);
    const seenNames = new Set();
    for (const name of names) {
      if (!/^(?:licen[cs]e|copying|notice|copyright|unlicense)/i.test(name)) continue;
      const full = path.join(dir, name);
      if (!fs.statSync(full).isFile()) continue;
      seenNames.add(name);
      topFiles.push({
        relPath: name,
        text: normalizeText(fs.readFileSync(full, "utf8")),
      });
    }
    if (component.licenseFile && !seenNames.has(component.licenseFile)) {
      const full = path.join(dir, component.licenseFile);
      if (fs.existsSync(full) && fs.statSync(full).isFile()) {
        topFiles.push({
          relPath: component.licenseFile,
          text: normalizeText(fs.readFileSync(full, "utf8")),
        });
      }
    }
  }

  const noticeFiles = topFiles.filter((f) => /^notice/i.test(f.relPath));
  const copyrightFiles = topFiles.filter((f) => /^copyright/i.test(f.relPath));
  const thirdPartyFiles = topFiles.filter((f) => /third[_-]?party/i.test(f.relPath));
  const licenseCandidates = topFiles.filter(
    (f) =>
      !/^notice/i.test(f.relPath) &&
      !/^copyright/i.test(f.relPath) &&
      !/third[_-]?party/i.test(f.relPath),
  );
  const substantiveCandidates = licenseCandidates.filter((f) => !isStubPointerFile(f.text));
  const pool = substantiveCandidates.length > 0 ? substantiveCandidates : licenseCandidates;

  const docs = [];
  const usedPaths = new Set();
  const usedFallbackLicenses = [];

  for (const spdxId of choice.chosen) {
    let matched = pool.find(
      (f) => filenameMatchesLicense(f.relPath, spdxId) && contentMatchesLicense(f.text, spdxId),
    );
    if (!matched) {
      matched = pool.find((f) => filenameMatchesLicense(f.relPath, spdxId));
    }
    if (!matched) {
      matched = pool.find((f) => contentMatchesLicense(f.text, spdxId));
    }
    if (!matched && pool.length === 1 && !isStubPointerFile(pool[0].text)) {
      matched = pool[0];
    }

    if (matched) {
      if (!usedPaths.has(matched.relPath)) {
        usedPaths.add(matched.relPath);
        const label =
          choice.chosen.length > 1 && pool.length === 1
            ? `${choice.chosenExpression} (${matched.relPath})`
            : `${spdxId} (${matched.relPath})`;
        docs.push({
          kind: "license",
          spdxId,
          source: "bundled",
          relPath: matched.relPath,
          label,
          text: matched.text,
        });
      }
    } else {
      const standardText = SPDX_STANDARD_LICENSES[spdxId];
      if (!standardText) {
        throw new Error(
          `Component ${component.name}@${component.version} lacks a bundled license file for ${spdxId}, and no standard SPDX text is embedded`,
        );
      }
      usedFallbackLicenses.push(spdxId);
      docs.push({
        kind: "license",
        spdxId,
        source: "standard-spdx",
        relPath: null,
        label: `${spdxId}（${STANDARD_FALLBACK_NOTE}）`,
        text: normalizeText(standardText),
      });
    }
  }

  for (const nf of noticeFiles) {
    if (!nf.text || usedPaths.has(nf.relPath)) continue;
    usedPaths.add(nf.relPath);
    docs.push({
      kind: "notice",
      spdxId: null,
      source: "bundled",
      relPath: nf.relPath,
      label: `NOTICE (${nf.relPath})`,
      text: nf.text,
    });
  }

  for (const cf of copyrightFiles) {
    if (!cf.text || usedPaths.has(cf.relPath)) continue;
    usedPaths.add(cf.relPath);
    docs.push({
      kind: "copyright",
      spdxId: null,
      source: "bundled",
      relPath: cf.relPath,
      label: `COPYRIGHT (${cf.relPath})`,
      text: cf.text,
    });
  }

  for (const tp of thirdPartyFiles) {
    if (!tp.text || usedPaths.has(tp.relPath)) continue;
    usedPaths.add(tp.relPath);
    docs.push({
      kind: "third-party",
      spdxId: null,
      source: "bundled",
      relPath: tp.relPath,
      label: `THIRD-PARTY (${tp.relPath})`,
      text: tp.text,
    });
  }

  if (dir && fs.existsSync(dir)) {
    for (const nested of walkNestedSrcNotices(dir)) {
      if (!nested.text || usedPaths.has(nested.relPath)) continue;
      if (docs.some((d) => d.text === nested.text)) continue;
      usedPaths.add(nested.relPath);
      docs.push({
        kind: "embedded-third-party",
        spdxId: null,
        source: "bundled",
        relPath: nested.relPath,
        label: `EMBEDDED (${nested.relPath})`,
        text: nested.text,
      });
    }
  }

  return {
    ...component,
    ...choice,
    docs,
    usedFallbackLicenses,
    noticeFiles: noticeFiles.map((f) => f.relPath),
  };
}

export function buildLicenseBundle(rawComponents) {
  const resolved = rawComponents.map(resolveComponentDocuments);
  const blockByText = new Map();
  const blocks = [];

  for (const comp of resolved) {
    comp.docRefs = [];
    for (const doc of comp.docs) {
      const dedupKey = `${doc.source}\0${doc.text}`;
      let block = blockByText.get(dedupKey);
      if (!block) {
        block = {
          id: "",
          kind: doc.kind,
          source: doc.source,
          label: doc.label,
          text: doc.text,
          components: [],
          componentSet: new Set(),
        };
        blockByText.set(dedupKey, block);
        blocks.push(block);
      }
      const compLabel = `${comp.name} ${comp.version}`;
      if (!block.componentSet.has(compLabel)) {
        block.componentSet.add(compLabel);
        block.components.push(compLabel);
      }
      comp.docRefs.push({ block, doc });
    }
  }

  blocks.sort((a, b) => {
    if (a.source !== b.source) return a.source === "bundled" ? -1 : 1;
    const ca = compareAscii(a.components[0] || "", b.components[0] || "");
    if (ca !== 0) return ca;
    const cl = compareAscii(a.label, b.label);
    if (cl !== 0) return cl;
    return compareAscii(a.text, b.text);
  });

  blocks.forEach((block, idx) => {
    block.id = `L${String(idx + 1).padStart(3, "0")}`;
    block.components.sort(compareAscii);
  });

  return {
    components: resolved,
    blocks,
    fallbackComponents: resolved.filter((c) => c.usedFallbackLicenses.length > 0),
    apacheNoticeComponents: resolved.filter(
      (c) => c.chosen.includes("Apache-2.0") && c.noticeFiles.length > 0,
    ),
  };
}
