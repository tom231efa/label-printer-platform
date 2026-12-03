// Device discovery: searches an address range and adds what it finds.
import { createAsyncGuard } from './print-configuration.js';
import { command, esc, icon, info, noticeSource, setFormError, tip } from './ui.js';

// How each kind of result is offered. `auto` results are added by "添加全部".
const SUPPORT = {
  device: { text: '支持', tone: 'good', auto: true },
  official: { text: '支持', tone: 'good', auto: true },
  standard: { text: 'IPP', tone: 'good', auto: true },
  raw: { text: 'RAW', tone: '', auto: true },
  local_agent: { text: '需代理', tone: 'off', auto: false },
  unidentified: { text: '未识别', tone: 'off', auto: false },
};
const RANGE_TIP = '网段、IP 范围或单地址，逗号分隔';
const SUPPORT_TIP = '支持：直连同步耗材；其余按网络或代理打印';

/** Printer fields for a discovery result, ready for POST /api/printers. */
export function printerFromFound(found) {
  return {
    name: `${found.model || (found.adapter === 'ipp' ? 'IPP' : 'RAW')} ${found.address}`.trim(),
    manufacturer: found.manufacturer || '', model: found.model || '', location: '', adapter: found.adapter, endpoint: found.endpoint,
    web_url: null, media_width_mm: found.media_width_mm ?? null, enabled: true,
  };
}
export const canAdd = (found) => !!found.adapter && !found.existing;
export const addedByDefault = (found) => canAdd(found) && SUPPORT[found.support]?.auto === true;

const SUPPORT_RANK = { device: 0, official: 1, standard: 2, raw: 3, local_agent: 4, unidentified: 5 };
function ipv4Key(addr) {
  const parts = String(addr || '').trim().split('.');
  if (parts.length !== 4) return null;
  const nums = parts.map((p) => (/^\d{1,3}$/.test(p) ? Number(p) : NaN));
  return nums.every((n) => Number.isInteger(n) && n >= 0 && n <= 255) ? nums : null;
}

/** Sorts discovery results by support level first, then numerically by IPv4 address. */
export function sortDiscoveredDevices(list) {
  return [...(Array.isArray(list) ? list : [])].sort((a, b) => {
    const ra = SUPPORT_RANK[a?.support] ?? 9, rb = SUPPORT_RANK[b?.support] ?? 9;
    if (ra !== rb) return ra - rb;
    const ia = ipv4Key(a?.address), ib = ipv4Key(b?.address);
    if (ia && ib) {
      for (let i = 0; i < 4; i++) if (ia[i] !== ib[i]) return ia[i] - ib[i];
      return 0;
    }
    return String(a?.address || '').localeCompare(String(b?.address || ''));
  });
}

function formatDiscoveryAddSummary(remainingDetails) {
  return {
    message: remainingDetails.length === 1 ? '添加设备失败' : `${remainingDetails.length} 台添加失败`,
    tone: 'error',
  };
}

/** Builds a concise toast descriptor with per-object `discovery-add:*` failure and clear sources. */
export function summarizeDiscoveryAddToast({ savedCount = 0, failed = [], savedSources = [] } = {}) {
  const failedSources = failed.map((item) => item.source).filter(Boolean);
  const failedSet = new Set(failedSources);
  const clearedSources = [...new Set(savedSources.filter((src) => src && !failedSet.has(src)))];
  if (!savedCount) {
    if (!failed.length) return null;
    return {
      message: failed.length === 1 ? '添加设备失败' : `${failed.length} 台添加失败`,
      options: {
        tone: 'error',
        ...(failedSources.length === 1 ? { source: failedSources[0] } : {}),
        sources: failedSources,
        details: failed,
        formatBatchSummary: formatDiscoveryAddSummary,
      },
    };
  }
  if (failed.length) {
    return {
      message: `已添 ${savedCount} 台，${failed.length} 台失败`,
      options: {
        tone: 'warn',
        ...(failedSources.length === 1 ? { source: failedSources[0] } : {}),
        sources: failedSources,
        ...(clearedSources.length ? { clearsSources: clearedSources } : {}),
        details: failed,
        formatBatchSummary: formatDiscoveryAddSummary,
      },
    };
  }
  return {
    message: `已添加 ${savedCount} 台设备`,
    options: {
      tone: 'success',
      ...(clearedSources.length === 1 ? { source: clearedSources[0] } : {}),
      clearsSources: clearedSources,
    },
  };
}

export function mountDiscovery({ api, toast, refresh, syncPrinters, openManual }) {
  const dialog = document.getElementById('discovery-dialog');
  const asyncGuard = createAsyncGuard();
  let devices = [], searching = false, adding = false;
  const field = (id) => dialog.querySelector(`#${id}`);

  function renderResults(summary = '') {
    const pending = devices.filter(addedByDefault);
    field('discovery-summary').textContent = summary;
    const addAllBtn = field('discovery-add-all');
    addAllBtn.hidden = pending.length < 2;
    addAllBtn.disabled = adding;
    addAllBtn.querySelector('span').textContent = adding ? '添加中…' : `全部添加（${pending.length}）`;
    field('discovery-results').innerHTML = devices.length ? `<table class="grid"><thead><tr><th>设备</th><th>地址</th><th>接入 ${info(SUPPORT_TIP)}</th><th class="actions-cell"></th></tr></thead><tbody>${devices.map((d, index) => {
      const kind = SUPPORT[d.support] || SUPPORT.unidentified;
      const action = d.existing ? `<span class="muted"${tip(`已添加为“${d.existing.name}”`)}>已添加</span>` : d.adapter ? command({ icon: 'add', text: '添加', attrs: `data-discovery-add="${index}"${adding ? ' disabled' : ''}` }) : '';
      return `<tr><td class="identity"><strong>${esc(`${d.manufacturer} ${d.model}`.trim() || '未说明型号')}</strong>${d.reported && d.reported.toLowerCase() !== `${d.manufacturer} ${d.model}`.toLowerCase() ? `<span class="sub">${esc(d.reported)}</span>` : ''}</td>
        <td data-label="地址" class="mono">${esc(d.address)}</td>
        <td data-label="接入"><span class="status ${kind.tone}"${tip(d.note)}>${esc(kind.text)}</span></td>
        <td class="actions-cell">${action}</td></tr>`;
    }).join('')}</tbody></table>` : '';
  }

  async function search() {
    const range = field('discovery-range').value.trim();
    if (!range || searching) return;
    const isCurrent = asyncGuard.begin('search');
    const button = field('discovery-search');
    searching = true; button.disabled = true; button.classList.add('spinning');
    setFormError(field('discovery-error'), ''); devices = []; renderResults('正在查找…');
    try {
      const result = await api('/api/discovery', 'POST', { range });
      if (!isCurrent()) return;
      devices = sortDiscoveredDevices(result.devices);
      renderResults(devices.length ? `在 ${result.scanned} 个地址中找到 ${devices.length} 台设备` : `已查找 ${result.scanned} 个地址，未发现设备`);
    } catch (error) {
      if (isCurrent()) { renderResults(''); setFormError(field('discovery-error'), error); }
    } finally {
      if (isCurrent()) { searching = false; button.disabled = false; button.classList.remove('spinning'); }
    }
  }

  async function add(items) {
    if (adding || !items.length) return;
    adding = true;
    renderResults(field('discovery-summary').textContent);
    const saved = [], failed = [];
    const savedSources = [];
    try {
      for (const item of items) {
        const itemSource = noticeSource('discovery-add', item?.address || item?.model || 'device');
        try {
          saved.push(await api('/api/printers', 'POST', printerFromFound(item)));
          item.existing = { id: saved.at(-1).id, name: saved.at(-1).name };
          if (itemSource) savedSources.push(itemSource);
        } catch (error) {
          failed.push({
            source: itemSource,
            title: item.address || item.model || '设备',
            detail: error.message,
            tone: 'error',
          });
        }
      }
    } finally {
      adding = false;
    }
    renderResults(field('discovery-summary').textContent);
    setFormError(field('discovery-error'), failed.map((item) => `${item.title}：${item.detail}`).join('\n'));
    const summaryToast = summarizeDiscoveryAddToast({
      savedCount: saved.length,
      failed,
      savedSources,
    });
    if (!saved.length) {
      if (summaryToast) toast(summaryToast.message, summaryToast.options);
      return;
    }
    await refresh();
    if (!failed.length && !devices.some(canAdd)) dialog.close();
    if (summaryToast) toast(summaryToast.message, summaryToast.options);
    await syncPrinters(saved.map((p) => p.id), { quiet: true });
  }

  async function open() {
    asyncGuard.invalidateAll();
    const isCurrentOpen = asyncGuard.begin('open');
    searching = false; adding = false; devices = [];
    dialog.innerHTML = `<form id="discovery-form"><div class="dialog-head"><h2>查找设备</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
      <label for="discovery-range">网段 ${info(RANGE_TIP)}</label>
      <div class="inline-field"><input id="discovery-range" spellcheck="false" autocomplete="off" placeholder="192.168.1.0/24" list="discovery-ranges"><datalist id="discovery-ranges"></datalist>
        <button id="discovery-search" class="primary" type="submit">${icon('search')}<span>查找</span></button></div>
      <div class="discovery-bar"><div id="discovery-summary" class="sub" role="status"></div><button id="discovery-add-all" class="primary" type="button" hidden>${icon('add')}<span></span></button></div>
      <div id="discovery-results" class="discovery-results"></div>
      <div id="discovery-error" class="form-message" role="alert"></div>
      <div class="form-actions"><button type="button" id="discovery-manual">手动添加</button></div></form>`;
    field('discovery-form').onsubmit = (event) => { event.preventDefault(); search(); };
    field('discovery-add-all').onclick = () => add(devices.filter(addedByDefault));
    field('discovery-manual').onclick = () => { dialog.close(); openManual(); };
    dialog.showModal();
    field('discovery-range').focus();
    try {
      const { ranges } = await api('/api/discovery');
      if (!isCurrentOpen() || !dialog.open) return;
      field('discovery-ranges').innerHTML = ranges.map((range) => `<option value="${esc(range)}"></option>`).join('');
      // With a network already known the search starts by itself.
      if (ranges.length && !field('discovery-range').value) { field('discovery-range').value = ranges[0]; search(); }
      else if (!ranges.length) field('discovery-summary').textContent = '请填写设备网段';
    } catch (error) { if (isCurrentOpen() && dialog.open) setFormError(field('discovery-error'), error); }
  }

  dialog.addEventListener('close', () => {
    asyncGuard.invalidateAll();
    searching = false;
  });
  dialog.addEventListener('click', (event) => {
    if (event.target.closest('[data-close-dialog]')) { asyncGuard.invalidateAll(); searching = false; dialog.close(); return; }
    const button = event.target.closest('[data-discovery-add]');
    if (button && !button.disabled) { button.disabled = true; add([devices[Number(button.dataset.discoveryAdd)]]); }
  });
  return { open };
}
