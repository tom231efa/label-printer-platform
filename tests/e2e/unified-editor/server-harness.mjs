// Isolated backend server lifecycle, authentication, mock printer registration,
// and legacy v1/v2 seed helpers for the unified-editor cutover gate suite.
import { execFileSync, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startMockPrinterFleet } from './mock-printers.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');

function withToolPath(env = process.env) {
  const localBin = path.join(os.homedir(), '.local', 'bin');
  const current = env.PATH || '';
  return {
    ...env,
    PATH: current.includes(localBin) ? current : `${localBin}:${current}`,
  };
}

/** Allocates an ephemeral free TCP port on `127.0.0.1`. */
async function allocateFreePort() {
  const srv = net.createServer();
  await new Promise((resolve, reject) => {
    srv.once('error', reject);
    srv.listen(0, '127.0.0.1', resolve);
  });
  const { port } = srv.address();
  await new Promise((resolve) => srv.close(() => resolve()));
  return port;
}

/** Ensures `frontend/color-editor/dist/manifest.json` and the Rust server binary exist. */
export function ensureServerBinary() {
  if (process.env.UNIFIED_GATE_BIN && existsSync(process.env.UNIFIED_GATE_BIN)) {
    return process.env.UNIFIED_GATE_BIN;
  }

  const env = withToolPath({
    ...process.env,
    CARGO_INCREMENTAL: '0',
    CARGO_PROFILE_DEV_DEBUG: '0',
    CARGO_PROFILE_TEST_DEBUG: '0',
    LP_REQUIRE_COLOR_EDITOR: '1',
  });

  const distManifest = path.join(REPO_ROOT, 'frontend', 'color-editor', 'dist', 'manifest.json');
  if (!existsSync(distManifest)) {
    execFileSync('pnpm', ['--dir', 'frontend/color-editor', 'install', '--frozen-lockfile', '--ignore-scripts'], {
      cwd: REPO_ROOT,
      env,
      stdio: 'pipe',
    });
    execFileSync('pnpm', ['--dir', 'frontend/color-editor', 'run', 'build'], {
      cwd: REPO_ROOT,
      env,
      stdio: 'pipe',
    });
  }

  const candidates = [
    path.join(REPO_ROOT, 'target', 'debug', 'label-printer-platform'),
    path.join(REPO_ROOT, 'target', 'release', 'label-printer-platform'),
  ];
  const distMtime = statSync(distManifest).mtimeMs;
  const forceRebuild = process.env.UNIFIED_GATE_REBUILD === '1';

  if (!forceRebuild) {
    for (const candidate of candidates) {
      if (existsSync(candidate) && statSync(candidate).mtimeMs >= distMtime) {
        return candidate;
      }
    }
  }

  execFileSync('cargo', ['build', '--offline', '--bin', 'label-printer-platform'], {
    cwd: REPO_ROOT,
    env,
    stdio: 'pipe',
  });
  const built = candidates[0];
  if (!existsSync(built)) {
    throw new Error(`Expected built backend binary at ${built}`);
  }
  return built;
}

async function waitForHealthz(origin, child, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  let lastError = null;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error(`Backend process exited prematurely with code ${child.exitCode}`);
    }
    try {
      const res = await fetch(`${origin}/healthz`);
      if (res.ok) return;
      lastError = `HTTP ${res.status}`;
    } catch (err) {
      lastError = String(err?.message || err);
    }
    await new Promise((resolve) => setTimeout(resolve, 120));
  }
  throw new Error(`Timed out waiting for ${origin}/healthz (${lastError})`);
}

/**
 * Starts a fully isolated backend instance backed by a temporary SQLite database,
 * random ephemeral port, random admin token, and loopback simulated printers.
 * Never touches port 18088 or any host service/database.
 */
export async function startIsolatedServer() {
  const binPath = ensureServerBinary();
  const fleet = await startMockPrinterFleet();
  const tempDir = mkdtempSync(path.join(os.tmpdir(), 'lp-unified-gate-'));
  const dbPath = path.join(tempDir, 'platform.db');
  const tokenPath = path.join(tempDir, 'admin.token');
  const adminToken = `gate-${randomBytes(24).toString('hex')}`;
  writeFileSync(tokenPath, `${adminToken}\n`, { mode: 0o600 });

  const port = await allocateFreePort();
  const listenAddr = `127.0.0.1:${port}`;
  const origin = `http://${listenAddr}`;
  const logs = [];

  const child = spawn(binPath, [], {
    cwd: REPO_ROOT,
    env: {
      ...process.env,
      LP_LISTEN: listenAddr,
      LP_DATABASE: dbPath,
      LP_ADMIN_TOKEN_FILE: tokenPath,
      LP_ALLOW_LOOPBACK: '1',
      LP_ALLOW_HTTP_LOGIN: '1',
      LP_ALLOWED_PORTS: fleet.allowedPortsCsv,
      LP_WORKERS: '2',
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });

  const captureLog = (streamName) => (chunk) => {
    const line = chunk.toString('utf8').trim();
    if (line) {
      logs.push(`[${streamName}] ${line}`);
      if (logs.length > 200) logs.shift();
    }
  };
  child.stdout?.on('data', captureLog('stdout'));
  child.stderr?.on('data', captureLog('stderr'));

  const authHeaders = {
    authorization: `Bearer ${adminToken}`,
  };

  async function apiJson(apiPath, { method = 'GET', body = undefined, headers = {} } = {}) {
    const res = await fetch(`${origin}${apiPath}`, {
      method,
      headers: {
        ...authHeaders,
        ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
        ...headers,
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
    const text = await res.text();
    let data = null;
    try {
      data = text ? JSON.parse(text) : null;
    } catch {
      data = { raw: text };
    }
    return { ok: res.ok, status: res.status, data };
  }

  async function registerAndProbePrinters() {
    const specs = [
      {
        key: 'vc',
        name: 'VC-500W 全彩模拟机',
        manufacturer: 'Brother',
        model: 'VC-500W',
        location: '测试机位 A',
        adapter: 'brother_vc500w',
        endpoint: fleet.vc.endpoint,
        web_url: null,
        media_width_mm: 50,
        enabled: true,
      },
      {
        key: 'ql',
        name: 'QL-820NWB 黑红模拟机',
        manufacturer: 'Brother',
        model: 'QL-820NWB',
        location: '测试机位 B',
        adapter: 'brother_ql',
        endpoint: fleet.ql.endpoint,
        web_url: null,
        media_width_mm: 62,
        enabled: true,
      },
      {
        key: 'pt',
        name: 'PT-P950NW 黑白模拟机',
        manufacturer: 'Brother',
        model: 'PT-P950NW',
        location: '测试机位 C',
        adapter: 'brother_raster',
        endpoint: fleet.pt.endpoint,
        web_url: null,
        media_width_mm: 24,
        enabled: true,
      },
      {
        key: 'pt12',
        name: 'PT-P950NW 12mm 模拟机',
        manufacturer: 'Brother',
        model: 'PT-P950NW',
        location: '测试机位 D',
        adapter: 'brother_raster',
        endpoint: fleet.pt12.endpoint,
        web_url: null,
        media_width_mm: 12,
        enabled: true,
      },
      {
        key: 'epson',
        name: 'LW-Z5000 模拟机',
        manufacturer: 'Epson',
        model: 'LW-Z5000',
        location: '测试机位 E',
        adapter: 'epson_labelworks',
        endpoint: fleet.epson.endpoint,
        web_url: null,
        media_width_mm: 24,
        enabled: true,
      },
      {
        key: 'ql2',
        name: 'QL-2150NWB 模拟机',
        manufacturer: 'Brother',
        model: 'QL-2150NWB',
        location: '测试机位 F',
        adapter: 'brother_ql2',
        endpoint: fleet.ql2.endpoint,
        web_url: null,
        media_width_mm: 62,
        enabled: true,
      },
      {
        key: 'tdrj',
        name: 'TD-4550DNWB 模拟机',
        manufacturer: 'Brother',
        model: 'TD-4550DNWB',
        location: '测试机位 G',
        adapter: 'brother_tdrj',
        endpoint: fleet.tdrj.endpoint,
        web_url: null,
        media_width_mm: null,
        enabled: true,
      },
      {
        key: 'fbpl',
        name: 'TD-4420TN 模拟机',
        manufacturer: 'Brother',
        model: 'TD-4420TN',
        location: '测试机位 H',
        adapter: 'brother_fbpl',
        endpoint: fleet.fbpl.endpoint,
        web_url: null,
        media_width_mm: null,
        enabled: true,
      },
    ];

    const registered = {};
    for (const spec of specs) {
      const { key, ...payload } = spec;
      const created = await apiJson('/api/printers', { method: 'POST', body: payload });
      if (!created.ok) {
        throw new Error(`Failed to register mock printer ${key}: ${created.status} ${JSON.stringify(created.data)}`);
      }
      const id = created.data.id;
      const probed = await apiJson(`/api/printers/${encodeURIComponent(id)}/probe`, { method: 'POST' });
      if (!probed.ok) {
        throw new Error(`Failed to probe mock printer ${key}: ${probed.status} ${JSON.stringify(probed.data)}`);
      }
      registered[key] = probed.data;
    }

    // Confirm QL-820NWB as 62 mm black/red roll initially so it provides bicolor_black_red capability.
    const qlId = registered.ql.id;
    const rollRes = await apiJson(`/api/printers/${encodeURIComponent(qlId)}/roll-kind`, {
      method: 'PUT',
      body: { roll_media_kind: 'dk_2251_bicolor' },
    });
    if (!rollRes.ok) {
      throw new Error(`Failed to set QL roll kind: ${rollRes.status} ${JSON.stringify(rollRes.data)}`);
    }
    registered.ql = { ...registered.ql, ...rollRes.data };
    return registered;
  }

  let closed = false;
  async function close() {
    if (closed) return;
    closed = true;
    if (child.exitCode === null) {
      child.kill('SIGTERM');
      await new Promise((resolve) => {
        const timer = setTimeout(() => {
          if (child.exitCode === null) child.kill('SIGKILL');
          resolve();
        }, 4000);
        child.once('exit', () => {
          clearTimeout(timer);
          resolve();
        });
      });
    }
    await fleet.close();
    rmSync(tempDir, { recursive: true, force: true });
  }

  try {
    await waitForHealthz(origin, child);
    const printers = await registerAndProbePrinters();
    return {
      origin,
      port,
      adminToken,
      authHeaders,
      tempDir,
      binPath,
      fleet,
      printers,
      apiJson,
      getLogs: () => [...logs],
      close,
    };
  } catch (err) {
    await close();
    const tail = logs.slice(-20).join('\n');
    throw new Error(`${err?.message || err}\nServer logs:\n${tail}`);
  }
}

/** Loads a fixture JSON file relative to `tests/fixtures/unified-editor/`. */
export function readUnifiedFixture(relPath) {
  const full = path.join(REPO_ROOT, 'tests', 'fixtures', 'unified-editor', relPath);
  return JSON.parse(readFileSync(full, 'utf8'));
}
