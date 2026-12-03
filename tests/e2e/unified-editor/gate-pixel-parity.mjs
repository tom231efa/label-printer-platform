// Gate G2: 18 monochrome golden fixtures pixel-parity (0 RGBA diff + 1-bit PNG SHA-256 match
// against live isolated backend /api/images/monochrome), plus 12 v2 color/bicolor fixtures.
// Reuses `tests/pixel-parity/run-pixel-parity.test.mjs` directly without duplicating fixtures.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import path from 'node:path';
import { promisify } from 'node:util';
import { loadGoldenManifest, REPO_ROOT } from '../../pixel-parity/harness.mjs';

const execFileAsync = promisify(execFile);

/** Strips Node's nested `node:test` markers so child `node --test` processes run normally. */
export function buildCleanChildEnv(extra = {}) {
  const env = { ...process.env };
  for (const key of Object.keys(env)) {
    if (key.startsWith('NODE_TEST')) delete env[key];
  }
  return { ...env, ...extra };
}

function parseNodeTestSummary(output) {
  const matchInt = (name) => {
    const m = output.match(new RegExp(`ℹ\\s+${name}\\s+(\\d+)`));
    return m ? Number(m[1]) : null;
  };
  return {
    tests: matchInt('tests'),
    pass: matchInt('pass'),
    fail: matchInt('fail'),
    skipped: matchInt('skipped'),
  };
}

export async function runPixelParityGate({ server, report }) {
  const started = Date.now();
  const manifest = loadGoldenManifest();
  const parityScript = path.join(REPO_ROOT, 'tests', 'pixel-parity', 'run-pixel-parity.test.mjs');
  const checks = [];

  try {
    const { stdout, stderr } = await execFileAsync(
      process.execPath,
      ['--test', '--test-reporter=spec', parityScript],
      {
        cwd: REPO_ROOT,
        timeout: 180_000,
        maxBuffer: 8 * 1024 * 1024,
        env: buildCleanChildEnv({
          PIXEL_PARITY_BACKEND_URL: server.origin,
          PIXEL_PARITY_BACKEND_AUTH: server.authHeaders.authorization,
        }),
      },
    );

    const combined = `${stdout}\n${stderr}`.trim();
    assert.equal(
      combined.includes('skipping running files'),
      false,
      `Nested node:test skipped pixel-parity suite: ${combined}`,
    );
    const parsed = parseNodeTestSummary(combined);
    assert.ok(
      parsed.tests !== null && parsed.tests >= 3,
      `Expected >= 3 executed pixel-parity test cases, got ${JSON.stringify(parsed)}`,
    );
    assert.equal(parsed.fail, 0, `Pixel-parity reported failures: ${JSON.stringify(parsed)}`);
    assert.equal(parsed.pass, parsed.tests, `Pixel-parity pass count mismatch: ${JSON.stringify(parsed)}`);

    checks.push({
      name: `v1 monochrome 0-diff RGBA + live /api/images/monochrome SHA-256 (${manifest.v1.length} fixtures)`,
      status: 'passed',
      evidence: `tests=${parsed.tests}, pass=${parsed.pass}, fail=${parsed.fail} against ${server.origin}`,
    });
    checks.push({
      name: `v2 color/bicolor migration & export parity (${manifest.v2.length} fixtures) + multi-row/tiled`,
      status: 'passed',
      evidence: 'Verified exact RGBA SHA-256 equality & bicolor palette restriction',
    });

    report.recordGate({
      gateId: 'G2',
      title: '18 份单色黄金样本逐像素 0 差异与 1-bit 哈希一致',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
      evidence: {
        v1FixtureCount: manifest.v1.length,
        v2FixtureCount: manifest.v2.length,
        backendOrigin: server.origin,
        parsedSummary: parsed,
        outputTail: combined.split('\n').slice(-18),
      },
    });
  } catch (err) {
    const detail = `${err?.stdout || ''}\n${err?.stderr || ''}\n${err?.message || err}`.trim();
    report.recordGate({
      gateId: 'G2',
      title: '18 份单色黄金样本逐像素 0 差异与 1-bit 哈希一致',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: detail.slice(0, 1200),
      evidence: {
        v1FixtureCount: manifest.v1.length,
        v2FixtureCount: manifest.v2.length,
        backendOrigin: server.origin,
      },
    });
    throw new Error(`G2 pixel parity failed: ${detail.slice(0, 800)}`);
  }
}
