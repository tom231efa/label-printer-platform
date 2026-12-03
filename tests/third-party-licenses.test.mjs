import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  buildLicenseBundle,
  generateAll,
  renderThirdPartyLicensesMarkdown,
  renderThirdPartyNoticesText,
  resolveComponentDocuments,
  resolveSpdxChoice,
} from "../scripts/generate-third-party-licenses.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test("SPDX multi-choice expressions select MIT-compatible simplest license deterministically", () => {
  assert.deepEqual(resolveSpdxChoice("MIT OR Apache-2.0"), {
    declared: "MIT OR Apache-2.0",
    chosen: ["MIT"],
    chosenExpression: "MIT",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("Apache-2.0 / MIT"), {
    declared: "Apache-2.0 / MIT",
    chosen: ["MIT"],
    chosenExpression: "MIT",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("Unlicense OR MIT"), {
    declared: "Unlicense OR MIT",
    chosen: ["MIT"],
    chosenExpression: "MIT",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("CC0-1.0 OR MIT-0 OR Apache-2.0"), {
    declared: "CC0-1.0 OR MIT-0 OR Apache-2.0",
    chosen: ["MIT-0"],
    chosenExpression: "MIT-0",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("BSD-3-Clause OR Apache-2.0"), {
    declared: "BSD-3-Clause OR Apache-2.0",
    chosen: ["BSD-3-Clause"],
    chosenExpression: "BSD-3-Clause",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("Apache-2.0 OR BSL-1.0"), {
    declared: "Apache-2.0 OR BSL-1.0",
    chosen: ["BSL-1.0"],
    chosenExpression: "BSL-1.0",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("(Apache-2.0 OR MIT) AND BSD-3-Clause"), {
    declared: "(Apache-2.0 OR MIT) AND BSD-3-Clause",
    chosen: ["MIT", "BSD-3-Clause"],
    chosenExpression: "MIT AND BSD-3-Clause",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("ISC AND (Apache-2.0 OR ISC)"), {
    declared: "ISC AND (Apache-2.0 OR ISC)",
    chosen: ["ISC"],
    chosenExpression: "ISC",
    hadChoice: true,
  });
  assert.deepEqual(resolveSpdxChoice("MIT"), {
    declared: "MIT",
    chosen: ["MIT"],
    chosenExpression: "MIT",
    hadChoice: false,
  });
});

test("resolves bundled license files, SPDX-only fallback with authors, multi-choice, NOTICE, and deduplication", () => {
  const root = makeTempDir("lp-lic-test-");
  try {
    // Case 1: Component with bundled MIT license + Apache dual option (multi-choice).
    const dualDir = path.join(root, "dual-a");
    fs.mkdirSync(dualDir);
    const sharedMit = [
      "MIT License",
      "",
      "Copyright 2025 Example Author",
      "",
      'Permission is hereby granted, free of charge, to any person obtaining a copy of this software (the "Software").',
      "The above copyright notice and this permission notice shall be included in all copies.",
    ].join("\n");
    fs.writeFileSync(path.join(dualDir, "LICENSE"), "MIT OR Apache-2.0\n", "utf8");
    fs.writeFileSync(path.join(dualDir, "LICENSE-MIT"), `${sharedMit}\n`, "utf8");
    fs.writeFileSync(
      path.join(dualDir, "LICENSE-APACHE"),
      "Apache License\nVersion 2.0, January 2004\n",
      "utf8",
    );

    // Case 2: Second component with byte-identical MIT license text (must be deduplicated).
    const sameDir = path.join(root, "same-mit");
    fs.mkdirSync(sameDir);
    fs.writeFileSync(path.join(sameDir, "LICENSE"), `${sharedMit}\r\n`, "utf8");

    // Case 3: Component with NO bundled license file (only SPDX metadata + authors).
    const spdxOnlyDir = path.join(root, "spdx-only");
    fs.mkdirSync(spdxOnlyDir);
    fs.writeFileSync(path.join(spdxOnlyDir, "README.md"), "# Example\n", "utf8");

    // Case 4: Apache-2.0 component carrying a NOTICE file.
    const apacheDir = path.join(root, "apache-notice");
    fs.mkdirSync(apacheDir);
    fs.writeFileSync(
      path.join(apacheDir, "LICENSE"),
      "Apache License\nVersion 2.0, January 2004\nTERMS AND CONDITIONS\n",
      "utf8",
    );
    fs.writeFileSync(
      path.join(apacheDir, "NOTICE"),
      "Apache Notice Fixture\nIncludes work by Upstream Contributors.\n",
      "utf8",
    );

    const components = [
      {
        ecosystem: "rust",
        name: "apache-notice-crate",
        version: "1.0.0",
        scope: "服务端",
        declaredLicense: "Apache-2.0",
        licenseFile: null,
        authors: ["Apache Maintainer <a@example.org>"],
        sourceUrl: "https://example.org/apache-notice-crate",
        dir: apacheDir,
      },
      {
        ecosystem: "rust",
        name: "dual-a",
        version: "0.2.0",
        scope: "服务端 + 代理",
        declaredLicense: "MIT OR Apache-2.0",
        licenseFile: null,
        authors: ["Example Author <author@example.org>"],
        sourceUrl: "https://example.org/dual-a",
        dir: dualDir,
      },
      {
        ecosystem: "rust",
        name: "same-mit",
        version: "0.3.0",
        scope: "代理",
        declaredLicense: "MIT",
        licenseFile: null,
        authors: ["Example Author <author@example.org>"],
        sourceUrl: "https://example.org/same-mit",
        dir: sameDir,
      },
      {
        ecosystem: "rust",
        name: "spdx-only",
        version: "0.1.0",
        scope: "服务端",
        declaredLicense: "ISC OR Apache-2.0",
        licenseFile: null,
        authors: ["Fallback Author <fallback@example.org>"],
        sourceUrl: "https://example.org/spdx-only",
        dir: spdxOnlyDir,
      },
    ];

    const resolvedSpdxOnly = resolveComponentDocuments(components[3]);
    assert.deepEqual(resolvedSpdxOnly.chosen, ["ISC"]);
    assert.deepEqual(resolvedSpdxOnly.usedFallbackLicenses, ["ISC"]);
    assert.equal(resolvedSpdxOnly.docs.length, 1);
    assert.equal(resolvedSpdxOnly.docs[0].source, "standard-spdx");
    assert.match(resolvedSpdxOnly.docs[0].text, /ISC License/);

    const bundle = buildLicenseBundle(components);
    // dual-a and same-mit share 1 MIT block; apache-notice-crate adds 1 LICENSE + 1 NOTICE;
    // spdx-only adds 1 standard ISC block => 4 deduplicated blocks total.
    assert.equal(bundle.blocks.length, 4);
    assert.equal(bundle.fallbackComponents.length, 1);
    assert.equal(bundle.fallbackComponents[0].name, "spdx-only");
    assert.equal(bundle.apacheNoticeComponents.length, 1);
    assert.equal(bundle.apacheNoticeComponents[0].name, "apache-notice-crate");

    const notices = renderThirdPartyNoticesText(bundle);
    const noticesSecond = renderThirdPartyNoticesText(buildLicenseBundle(components));
    assert.equal(notices, noticesSecond);

    // Multi-choice explicitly records chosen license.
    assert.match(notices, /声明许可证：MIT OR Apache-2\.0\n  选用许可证：MIT（本项目自多选一中选用）/);
    // SPDX-only fallback records note and retains author info.
    assert.match(notices, /作者：Fallback Author <fallback@example\.org>/);
    assert.match(notices, /未随源码附带，使用标准文本/);
    assert.match(notices, /未随源码附带许可证文件而使用 SPDX 标准文本的组件：1 项/);
    // Shared MIT text lists both components in one deduplicated block.
    assert.match(notices, /适用组件（2）：dual-a 0\.2\.0, same-mit 0\.3\.0/);
    // Apache NOTICE file is preserved verbatim.
    assert.match(notices, /NOTICE \(NOTICE\)/);
    assert.match(notices, /Includes work by Upstream Contributors\./);

    const md = renderThirdPartyLicensesMarkdown(bundle);
    assert.match(md, /\[THIRD-PARTY-NOTICES\.txt\]\(THIRD-PARTY-NOTICES\.txt\)/);
    assert.match(md, /\| dual-a \| 0\.2\.0 \| 服务端 \+ 代理 \| MIT OR Apache-2\.0 \| MIT \|/);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("repository license generation is deterministic and matches committed files", () => {
  const hasFrontendModules = fs.existsSync(
    path.join(REPO_ROOT, "frontend", "color-editor", "node_modules"),
  );
  const first = generateAll({ repoRoot: REPO_ROOT, includeFrontend: hasFrontendModules });
  const second = generateAll({ repoRoot: REPO_ROOT, includeFrontend: hasFrontendModules });
  assert.equal(first.noticesText, second.noticesText);
  assert.equal(first.licensesMd, second.licensesMd);

  const committedNotices = fs.readFileSync(path.join(REPO_ROOT, "THIRD-PARTY-NOTICES.txt"), "utf8");
  const committedMd = fs.readFileSync(path.join(REPO_ROOT, "THIRD-PARTY-LICENSES.md"), "utf8");

  if (hasFrontendModules) {
    assert.equal(committedNotices, first.noticesText);
    assert.equal(committedMd, first.licensesMd);
  } else {
    for (const comp of first.bundle.components) {
      assert.ok(
        committedNotices.includes(`组件：${comp.name} ${comp.version}\n`),
        `missing ${comp.name} ${comp.version} in THIRD-PARTY-NOTICES.txt`,
      );
    }
  }
});
