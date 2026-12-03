// Devices page: list, add / edit dialog and the details panel.
import { ADAPTER_TEXT, count, emptyState, formatDate, isNative, modelOf, models, printerDeviceIssues, printerFields, printerStatusBadge, reportedWidth, tapeWidthText } from './app-common.js';
import { canCancelQl2Printer, canDeviceSettingsPrinter, canTapeFeedPrinter, channelIconInfo, isAgentEndpoint, printerChannels } from './agent-helpers.js';
import { channelLinkButtonHtml, mountChannelLink } from './channel-link.js';
import { matchPrinter } from './audit-format.js';
import {
  cleanSupplyFamily,
  cleanSupplyName,
  filterModelTable,
  filterPrinterKinds,
  filterSupplyCatalogue,
  formatDeviceFormats,
  formatModelWidths,
  formatTextColorCaption,
  modelStatusInfo,
  printerIssuesList,
} from './catalog-filter.js';
import { setIssues } from './issues.js';
import { canOpenPrinterInEditor, editorRouteForPrinter } from './editor-routing.js';
import { command, confirmBox, esc, icon, info, noticeSource, setFormError, showMenu, switchRow, tip } from './ui.js';
import { hasDeviceSettings, mountDeviceSettingsDialog } from './device-settings.js';
import { createAsyncGuard } from './print-configuration.js';
import { KIND_TEXT, describeColours, describeLook, lookOfCombination, lookOfPrinter, supplies, supplyArt } from './supply-art.js';

const $ = (id) => document.getElementById(id);
const AUTO_KIND = 'auto';
// The generic connections. Every model of the server's model table is offered next to them.
const GENERIC = {
  ipp: { adapter: 'ipp', label: 'IPP 网络打印机', short: 'IPP' },
  raw_tcp: { adapter: 'raw_tcp', label: 'RAW 网络打印', short: 'RAW', port: 9100 },
};
const KIND_TIPS = {
  auto: '填设备 IP，自动识别机型',
  brother_raster: '填设备 IP，自动读耗材',
  brother_ql: '填设备 IP，自动读耗材',
  brother_ql2: '填设备 IP，自动读耗材与余量',
  brother_fbpl: '填设备 IP，打印时设尺寸',
  brother_tdrj: '填设备 IP，打印时选纸张',
  brother_vc500w: '填设备 IP，自动读耗材与余量',
  epson_labelworks: '填设备 IP，自动读耗材',
  ipp: '填完整 IPP 地址',
  raw_tcp: '发送专用打印文件',
};
function formatVc500wRemain(inches) {
  if (!Number.isFinite(inches) || inches < 0) return '';
  const cm = inches * 2.54;
  return cm >= 100 ? `${(cm / 100).toFixed(2)} m` : `${Math.round(cm)} cm`;
}
/** Options of the "类型" list: optional "自动", one group per manufacturer, the generic connections last. */
function kindOptions(all, selected, { includeAuto = false } = {}) {
  const autoOption = includeAuto ? `<option value="${AUTO_KIND}" ${selected === AUTO_KIND ? 'selected' : ''}>自动</option>` : '';
  const option = ([value, item]) => `<option value="${esc(value)}" ${value === selected ? 'selected' : ''}>${esc(item.label)}</option>`;
  const entries = Object.entries(all), makers = [...new Set(entries.map(([, item]) => item.manufacturer).filter(Boolean))];
  return autoOption + makers.map((maker) => `<optgroup label="${esc(maker)}">${entries.filter(([, item]) => item.manufacturer === maker).map(option).join('')}</optgroup>`).join('') + entries.filter(([, item]) => !item.manufacturer).map(option).join('');
}
const kindKey = (adapter, model) => Object.hasOwn(GENERIC, adapter) ? adapter : `${adapter}/${model}`;
/** Everything the "类型" list offers: network-capable native models by manufacturer, then generic connections. */
function kinds() {
  const native = models().filter((m) => m.native && !m.requires_local_agent).map((m) => [kindKey(m.adapter, m.model), { adapter: m.adapter, label: `${m.manufacturer} ${m.model}`, manufacturer: m.manufacturer, model: m.model, widths: m.widths, widths_mm: m.widths_mm, width: m.default_width, port: m.port, size_bounds: m.size_bounds, media_model: m.media_model, proven: m.proof === 'device' }]);
  return Object.fromEntries([...native, ...Object.entries(GENERIC)]);
}
function safeWebUrl(value) {
  try { const url = new URL(value); return ['http:', 'https:'].includes(url.protocol) && !url.username && !url.password ? url.href : ''; } catch { return ''; }
}
function hostOf(endpoint) { try { return new URL(endpoint).hostname.replace(/^\[|\]$/g, ''); } catch { return ''; } }
function portOf(endpoint) { try { return new URL(endpoint).port; } catch { return ''; } }

export function mountPrinters({ api, state, toast, printerById, refresh, syncPrinters, pageError, agentNameByEndpoint, onEditLabel }) {
  const dialog = $('printer-dialog'), panel = $('printer-panel'), backdrop = $('printer-panel-backdrop');
  let panelId = null, lastRenderKey = '', lastPanelKey = '';
  const feeding = new Set();
  const rollKindGuard = createAsyncGuard();
  const deviceSettingsDialog = mountDeviceSettingsDialog({ api, toast, onUpdated: refresh });
  const channelLink = mountChannelLink({ api, toast, pageError, refresh, openPanel, onBusyChange: () => { if (panelId) renderPanel(); } });

  const FIND_TIP = '按网段查找设备';
  const AGENT_TIP = '安装代理接入设备';
  const SUPPLY_TIP = '耗材配色与规格';
  const TABLE_TIP = '支持机型与带宽';
  $('printer-actions').innerHTML = `${command({ icon: 'search', text: '查找设备', tipText: FIND_TIP, attrs: 'data-action="find-printers"', className: 'primary' })}${command({ icon: 'link', text: '新增代理', tipText: AGENT_TIP, attrs: 'data-action="add-agent"' })}${command({ icon: 'add', text: '手动添加', attrs: 'data-action="add-printer"' })}${command({ icon: 'table', text: '机型表', tipText: TABLE_TIP, attrs: 'data-action="model-table"' })}${command({ icon: 'roll', text: '耗材表', tipText: SUPPLY_TIP, attrs: 'data-action="supply-table"' })}`;

  function addressText(p) {
    if (!isAgentEndpoint(p?.endpoint)) return hostOf(p?.endpoint) || p?.endpoint || '';
    const name = agentNameByEndpoint?.(p.endpoint);
    return name ? `代理 · ${name}` : '代理';
  }
  function detailAddressText(p) {
    return isAgentEndpoint(p?.endpoint) ? addressText(p) : (p?.endpoint || '');
  }

  function channelIconsHtml(p) {
    const chs = printerChannels(p);
    if (!chs.length) return '';
    return `<span class="channel-icons">${chs.map((ch) => {
      const meta = channelIconInfo(ch, chs.length);
      return `<span class="channel-icon is-${meta.state}"${tip(meta.tipText)} aria-label="${esc(meta.tipText)}">${icon(meta.iconName)}</span>`;
    }).join('')}</span>`;
  }

  function addressCellHtml(p) {
    if (!isAgentEndpoint(p?.endpoint)) return esc(addressText(p));
    return `<span class="agent-address">${channelIconsHtml(p)}<span>${esc(addressText(p))}</span></span>`;
  }

  function statusTip(p) {
    const lines = [p.last_seen ? `上次同步 ${formatDate(p.last_seen)}` : '尚未同步'];
    if (p.last_error) lines.push(p.last_error);
    if (p.adapter === 'raw_tcp' && Array.isArray(p.capabilities?.warnings)) lines.push(...p.capabilities.warnings);
    return lines.join('\n');
  }
  function mediaCell(p) {
    if (!isNative(p)) return '<span class="muted">—</span>';
    const cap = p.capabilities || {}, reported = reportedWidth(p), look = lookOfPrinter(p);
    if (p.adapter === 'brother_fbpl') {
      const bounds = modelOf(p)?.size_bounds;
      const statusText = p.supply?.kind_name || (bounds ? `自由尺寸（最宽 ${bounds.max_width_mm} mm）` : '自由尺寸');
      return `<span class="supply-cell">${esc(statusText)}</span>`;
    }
    if (p.adapter === 'brother_tdrj') {
      const hw = modelOf(p)?.tdrj_hardware;
      const statusText = cap.loaded_media?.display_name || p.supply?.kind_name || (hw ? `按纸张规格（最宽 ${hw.max_width_mm} mm）` : '按纸张规格');
      return `<span class="supply-cell">${esc(statusText)}</span>`;
    }
    if (p.adapter === 'brother_ql') {
      const display = cap.loaded_media?.kind === 'no_media'
        ? (cap.loaded_media.display_name || '未装耗材')
        : (cap.loaded_media?.display_name || (Number.isFinite(p.media_width_mm) ? `连续卷 ${tapeWidthText(p)} mm` : '待同步'));
      const rollKind = p.roll_media_kind || cap.roll_media_kind;
      const suffix = rollKind === 'dk_2251_bicolor' && !display.includes('黑红')
        ? ' · 黑红'
        : rollKind === 'dk_2205_mono'
          ? ' · 黑白'
          : '';
      const art = look ? `<span class="supply-chip"${tip(`${display}${suffix}`)}>${supplyArt(look, { width: 48 })}</span>` : '';
      return `<span class="supply-cell">${art}${esc(`${display}${suffix}`)}</span>`;
    }
    if (p.adapter === 'brother_vc500w') {
      const roll = cap.loaded_roll || {};
      const display = roll.present === false
        ? (roll.display_name || '未装标签卷')
        : (roll.display_name || (Number.isFinite(p.media_width_mm) ? `${tapeWidthText(p)} mm 彩色连续卷` : '待同步'));
      const remainText = formatVc500wRemain(roll.remain_inches ?? cap.remain_inches);
      const low = Boolean(roll.low_media_warning || cap.low_media_warning);
      const suffix = remainText ? ` · 余 ${remainText}` : '';
      const art = look ? `<span class="supply-chip"${tip(`${display}${suffix}`)}>${supplyArt(look, { width: 48 })}</span>` : '';
      return `<span class="supply-cell">${art}${low ? `<span class="status warn"${tip('余量低，请备卷')}>${esc(`${display}${suffix}`)}</span>` : esc(`${display}${suffix}`)}</span>`;
    }
    if (p.adapter === 'brother_ql2') {
      const loaded = cap.loaded_media, chip = cap.media_chip;
      const base = loaded?.kind === 'no_media'
        ? (loaded.display_name || '未装标签卷')
        : (loaded?.display_name || (Number.isFinite(p.media_width_mm) ? `连续卷 ${tapeWidthText(p)} mm` : '待同步'));
      const rem = Number.isFinite(cap.remaining_percent) ? `余量 ${Number(cap.remaining_percent.toFixed(1))}%` : '';
      const display = [base, rem].filter(Boolean).join(' · ');
      const tipLines = [
        chip?.product_name_mm ? `芯片：${chip.product_name_mm}` : base,
        look ? describeColours(look) : '',
        chip?.total_length_mm > 0 ? `卷长 ${chip.total_length_mm >= 1000 ? `${Number((chip.total_length_mm / 1000).toFixed(2))} m` : `${chip.total_length_mm} mm`}` : '',
        rem,
      ].filter(Boolean).join('\n');
      const art = look ? `<span class="supply-chip"${tip(tipLines)}>${supplyArt(look, { width: 48 })}</span>` : '';
      return `<span class="supply-cell"${tip(tipLines)}>${art}${esc(display)}</span>`;
    }
    const name = (cap.media_type_name && cap.media_type_name !== 'Unknown' ? cap.media_type_name : '') || look?.kindName || '';
    const mismatch = reported && reported !== p.media_width_mm;
    const shownWidth = mismatch ? tapeWidthText(p, reported) : tapeWidthText(p);
    const text = `${shownWidth} mm${name ? ` · ${name}` : ''}`;
    const art = look ? `<span class="supply-chip"${tip(describeLook(look))}>${supplyArt(look, { width: 48 })}</span>` : '';
    return `<span class="supply-cell">${art}${mismatch ? `<span class="status warn"${tip(`与登记 ${tapeWidthText(p)} mm 不符`)}>${esc(text)}</span>` : esc(text)}</span>`;
  }
  function render() {
    const query = state.search;
    const renderKey = JSON.stringify([state.printers, query, state.printers.map((p) => addressText(p))]);
    if (renderKey !== lastRenderKey) {
      lastRenderKey = renderKey;
      const rows = state.printers.filter((p) => matchPrinter({ ...p, location: [p.location, addressText(p)].filter(Boolean).join(' ') }, query));
      $('printer-total').textContent = `${count(rows.length)} 台${query ? ` / 共 ${count(state.printers.length)} 台` : ''}`;
      if (!rows.length) {
        $('printer-list').innerHTML = emptyState(state.printers.length ? '无匹配设备' : '', state.printers.length ? '' : command({ icon: 'search', text: '查找设备', tipText: FIND_TIP, attrs: 'data-action="find-printers"', className: 'primary' }));
      } else {
        $('printer-list').innerHTML = `<table class="grid"><thead><tr><th>设备</th><th>状态</th><th>耗材</th><th>地址</th><th class="actions-cell"></th></tr></thead><tbody>${rows.map((p) => `<tr data-printer-row="${esc(p.id)}">
          <td class="identity"><button type="button" class="link strong" data-printer-command="details" data-id="${esc(p.id)}">${esc(p.name)}</button><span class="sub">${esc(p.manufacturer)} ${esc(p.model)}${p.location ? ` · ${esc(p.location)}` : ''}</span></td>
          <td data-label="状态"><div class="status-row">${printerStatusBadge(p, statusTip(p))}<span class="issue-host" data-printer-issues="${esc(p.id)}"></span></div></td>
          <td data-label="耗材">${mediaCell(p)}</td>
          <td data-label="地址"${isAgentEndpoint(p.endpoint) ? '' : ' class="mono"'}>${addressCellHtml(p)}</td>
          <td class="actions-cell"><div class="row-actions">${canOpenPrinterInEditor(p) ? command({ icon: 'label', tipText: p.enabled ? '编辑标签' : '已停用', attrs: `data-printer-command="edit-label" data-id="${esc(p.id)}"${p.enabled ? '' : ' disabled'}` }) : ''}${command({ icon: 'more', tipText: '更多', attrs: `data-printer-command="menu" data-id="${esc(p.id)}"` })}</div></td></tr>`).join('')}</tbody></table>`;
        for (const p of rows) {
          const host = $('printer-list').querySelector(`[data-printer-issues="${CSS.escape(p.id)}"]`);
          setIssues(host, printerIssuesList(p));
        }
      }
    }
    if (panelId) renderPanel();
  }

  function renderPanel() {
    const p = printerById(panelId);
    if (!p) { closePanel(); return; }
    const panelKey = JSON.stringify([p, feeding.has(p.id), channelLink.isBusy(p.id)]);
    if (panelKey === lastPanelKey) return;
    lastPanelKey = panelKey;
    const cap = p.capabilities || {}, native = isNative(p);
    const formatsText = formatDeviceFormats(p);
    const modelInfo = modelOf(p);
    const maxCopies = modelInfo?.copies_max;
    const copies = p.adapter === 'ipp' ? (cap.copies_max ? count(cap.copies_max) : '未知') : native ? `最多 ${Number.isInteger(maxCopies) ? maxCopies : 1000} 张` : '由文件决定';
    const reported = native ? reportedWidth(p) : null;
    const mediaRow = p.adapter === 'brother_fbpl'
      ? ['尺寸范围', modelInfo?.size_bounds ? `宽 ${modelInfo.size_bounds.min_width_mm}–${modelInfo.size_bounds.max_width_mm} × 长 ${modelInfo.size_bounds.min_length_mm}–${modelInfo.size_bounds.max_length_mm} mm` : '自由尺寸']
      : p.adapter === 'brother_tdrj'
        ? ['纸张范围', modelInfo?.tdrj_hardware ? `最宽 ${modelInfo.tdrj_hardware.max_width_mm} mm（${modelInfo.tdrj_hardware.linerless ? '无底纸' : '标准 / 自定义'}）` : '标准 / 自定义']
        : p.adapter === 'brother_ql'
          ? ['当前耗材', cap.loaded_media?.kind === 'no_media' ? (cap.loaded_media.display_name || '未装耗材') : (cap.loaded_media?.display_name || (Number.isFinite(p.media_width_mm) ? `连续卷 ${tapeWidthText(p)} mm` : '待同步'))]
          : p.adapter === 'brother_ql2'
            ? ['当前耗材', cap.loaded_media?.kind === 'no_media' ? (cap.loaded_media.display_name || '未装标签卷') : (cap.loaded_media?.display_name || (Number.isFinite(p.media_width_mm) ? `连续卷 ${tapeWidthText(p)} mm` : '待同步'))]
          : p.adapter === 'brother_vc500w'
            ? ['当前耗材', cap.loaded_roll?.present === false ? (cap.loaded_roll.display_name || '未装标签卷') : (cap.loaded_roll?.display_name || (Number.isFinite(p.media_width_mm) ? `${tapeWidthText(p)} mm 彩色连续卷` : '待同步'))]
            : ['带宽', native ? `${tapeWidthText(p, reported || p.media_width_mm)} mm` : Array.isArray(cap.media) && cap.media.length ? cap.media.join('、') : '—'];
    const rows = [
      ['连接', isAgentEndpoint(p.endpoint) ? { html: `<span class="agent-address">${channelIconsHtml(p)}<span>代理</span>${channelLinkButtonHtml(p, { busy: channelLink.isBusy(p.id) })}</span>` } : (ADAPTER_TEXT[p.adapter] || p.adapter)],
      [isAgentEndpoint(p.endpoint) ? '代理' : '地址', detailAddressText(p)],
      ...(formatsText ? [['格式', formatsText]] : []),
      ['份数', copies],
      mediaRow,
      ['上次同步', formatDate(p.last_seen)],
    ];
    const look = native && !['brother_fbpl', 'brother_tdrj'].includes(p.adapter) ? lookOfPrinter(p) : null;
    const insertAt = rows.length - 1;
    if (p.adapter === 'brother_fbpl' && p.supply?.kind_name) rows.splice(insertAt, 0, ['耗材状态', p.supply.kind_name]);
    else if (p.adapter === 'brother_tdrj' && cap.loaded_media?.display_name) rows.splice(insertAt, 0, ['上次纸张', cap.loaded_media.display_name]);
    else if (p.adapter === 'brother_ql2') {
      const ql2Facts = [];
      if (Number.isFinite(cap.remaining_percent)) ql2Facts.push(['剩余卷量', `${Number(cap.remaining_percent.toFixed(1))}%`]);
      if (cap.media_chip?.product_name_mm) ql2Facts.push(['芯片规格', cap.media_chip.product_name_mm]);
      const chipColor = look ? describeColours(look) : '';
      if (chipColor) ql2Facts.push(['耗材颜色', cap.loaded_media?.two_color_detected ? (p.color_capability === 'bicolor_black_red' ? `${chipColor}（黑红）` : `${chipColor}（黑白）`) : chipColor]);
      if (cap.media_chip?.total_length_mm > 0) {
        const len = cap.media_chip.total_length_mm;
        ql2Facts.push(['标称卷长', len >= 1000 ? `${Number((len / 1000).toFixed(2))} m` : `${len} mm`]);
      }
      if (ql2Facts.length) rows.splice(insertAt, 0, ...ql2Facts);
    } else if (p.adapter === 'brother_vc500w') {
      const remainText = formatVc500wRemain(cap.loaded_roll?.remain_inches ?? cap.remain_inches);
      const low = Boolean(cap.loaded_roll?.low_media_warning || cap.low_media_warning);
      if (remainText) rows.splice(insertAt, 0, ['剩余长度', low ? `${remainText}（余量低）` : remainText]);
      if (Number.isFinite(cap.crossweb_dpi) && cap.crossweb_dpi > 0) rows.splice(rows.length - 1, 0, ['实际分辨率', `${cap.crossweb_dpi} dpi`]);
    } else if (p.adapter === 'brother_ql') {
      const rollKind = p.roll_media_kind || cap.roll_media_kind;
      if (rollKind === 'dk_2251_bicolor') rows.splice(insertAt, 0, ['标签卷', '黑红卷']);
      else if (rollKind === 'dk_2205_mono') rows.splice(insertAt, 0, ['标签卷', '黑白卷']);
      else if (p.roll_media_confirmable) rows.splice(insertAt, 0, ['标签卷', '待确认']);
    } else if (look) rows.splice(insertAt, 0, ['耗材', describeLook(look)]);
    if (cap.device_model) rows.push(['识别型号', cap.device_model]);
    if (cap.device_activity) rows.push(['当前状态', cap.device_activity]);
    const panelIssues = [];
    const issueCtx = { deviceName: p.name || '', deviceState: cap.device_state?.label || '' };
    if (p.last_error) panelIssues.push({ text: p.last_error, severity: 'error', ...issueCtx });
    panelIssues.push(...printerDeviceIssues(p));
    if (p.adapter === 'brother_vc500w' && (cap.loaded_roll?.low_media_warning || cap.low_media_warning)) {
      panelIssues.push({ text: '余量低，请备卷', severity: 'warn', ...issueCtx });
    }
    if (reported && reported !== p.media_width_mm) {
      panelIssues.push({ text: '装载与登记带宽不符', severity: 'warn', ...issueCtx });
    }
    if (!cap.device_state && Array.isArray(cap.warnings)) {
      for (const warning of cap.warnings) panelIssues.push({ text: warning, severity: 'warn', ...issueCtx });
    }
    const canFeed = canTapeFeedPrinter(p), canCancelQl2 = canCancelQl2Printer(p), busyFeed = feeding.has(p.id), canDeviceSettings = canDeviceSettingsPrinter(p, hasDeviceSettings(modelInfo));
    const rollKind = p.roll_media_kind || cap.roll_media_kind || 'unknown';
    const qlConfirmBar = p.adapter === 'brother_ql' && p.roll_media_confirmable
      ? `<div class="command-bar">
          <button type="button" class="${rollKind === 'dk_2251_bicolor' ? 'primary' : ''}" data-printer-command="roll-bicolor" data-id="${esc(p.id)}">黑红卷</button>
          <button type="button" class="${rollKind === 'dk_2205_mono' ? 'primary' : ''}" data-printer-command="roll-mono" data-id="${esc(p.id)}">黑白卷</button>
        </div>`
      : '';
    panel.innerHTML = `<div class="panel-head"><div><h2>${esc(p.name)}</h2><span class="sub">${esc(p.manufacturer)} ${esc(p.model)}</span></div>${command({ icon: 'close', tipText: '关闭', attrs: 'data-printer-command="close-panel"' })}</div>
      <div class="panel-body"><div class="status-row">${printerStatusBadge(p, statusTip(p))}<span id="printer-panel-issues" class="issue-host"></span></div>
      <div class="command-bar">${canOpenPrinterInEditor(p) ? command({ icon: 'label', text: '编辑标签', tipText: p.enabled ? '编辑标签' : '已停用', className: 'primary', attrs: `data-printer-command="edit-label" data-id="${esc(p.id)}"${p.enabled ? '' : ' disabled'}` }) : ''}${canDeviceSettings ? command({ icon: 'tune', text: '设备设置', tipText: '设备设置', attrs: `data-printer-command="device-settings" data-id="${esc(p.id)}"` }) : ''}${canFeed ? command({ icon: 'feed', text: '传送标签带', tipText: '送带不裁切', attrs: `data-printer-command="tape-feed" data-id="${esc(p.id)}"${busyFeed ? ' disabled' : ''}` }) + command({ icon: 'cut', text: '传送裁切标签带', tipText: '送带并全切', attrs: `data-printer-command="tape-feed-cut" data-id="${esc(p.id)}"${busyFeed ? ' disabled' : ''}` }) : ''}${canCancelQl2 ? command({ icon: 'close', text: '取消打印', tipText: '取消当前打印', attrs: `data-printer-command="ql2-cancel" data-id="${esc(p.id)}"${busyFeed ? ' disabled' : ''}` }) : ''}${command({ icon: 'edit', text: '编辑设备', tipText: '编辑设备', attrs: `data-printer-command="edit" data-id="${esc(p.id)}"` })}</div>
      ${qlConfirmBar}
      ${look ? `<div class="supply-figure">${supplyArt(look, { width: 200 })}</div>` : ''}
      <dl class="facts">${rows.map(([key, value]) => `<dt>${esc(key)}</dt><dd>${value && typeof value === 'object' && 'html' in value ? value.html : esc(value)}</dd>`).join('')}</dl></div>`;
    setIssues($('printer-panel-issues'), panelIssues);
  }
  function openPanel(id) { panelId = id; if (backdrop) backdrop.hidden = false; panel.hidden = false; renderPanel(); }
  function closePanel() { panelId = null; lastPanelKey = ''; if (backdrop) backdrop.hidden = true; panel.hidden = true; panel.replaceChildren(); }
  backdrop?.addEventListener('click', closePanel);
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && panelId && !document.querySelector('dialog[open]')) closePanel();
  });

  function openDialog(p = null) {
    if (p && isAgentEndpoint(p.endpoint)) {
      const model = modelOf(p);
      const widths = Array.isArray(model?.widths) && model.widths.length ? model.widths : (Number.isFinite(p.media_width_mm) ? [p.media_width_mm] : []);
      dialog.innerHTML = `<form id="printer-form"><div class="dialog-head"><h2>编辑设备</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
        <dl class="facts agent-edit-facts"><dt>机型</dt><dd>${esc(`${p.manufacturer} ${p.model}`.trim())}</dd><dt>接入</dt><dd>${addressCellHtml(p)}</dd></dl>
        <label for="printer-name">名称</label><input id="printer-name" maxlength="100" required value="${esc(p.name || '')}">
        <div class="field-grid">
          ${widths.length ? `<div><label for="printer-media">带宽 mm</label><select id="printer-media">${widths.map((w) => `<option value="${w}"${w === p.media_width_mm ? ' selected' : ''}>${esc(tapeWidthText(model || p, w))}</option>`).join('')}</select></div>` : ''}
          <div><label for="printer-location">位置</label><input id="printer-location" maxlength="100" value="${esc(p.location || '')}"></div>
        </div>
        ${switchRow({ id: 'printer-enabled', label: '启用', checked: Boolean(p.enabled) })}
        <div id="printer-error" class="form-message" role="alert"></div>
        <div class="form-actions"><button type="button" data-close-dialog>取消</button><button class="primary" type="submit">保存</button></div></form>`;
      const field = (id) => dialog.querySelector(`#${id}`);
      field('printer-form').onsubmit = async (event) => {
        event.preventDefault();
        const button = event.submitter; button.disabled = true; setFormError(field('printer-error'), '');
        try {
          const name = field('printer-name').value.trim();
          if (!name) throw new Error('请填写名称');
          const mediaEl = field('printer-media');
          const body = {
            ...printerFields(p),
            name,
            location: field('printer-location').value.trim(),
            media_width_mm: mediaEl ? Number(mediaEl.value) : (p.media_width_mm ?? null),
            web_url: null,
            enabled: field('printer-enabled').checked,
          };
          const saved = await api(`/api/printers/${encodeURIComponent(p.id)}`, 'PUT', body);
          dialog.close();
          await refresh();
          if (saved.enabled) await syncPrinters([saved.id]); else toast('设备已保存', { tone: 'success', source: noticeSource('printer-save', saved.id) });
        } catch (error) { setFormError(field('printer-error'), error, { deviceName: p.name || '' }); }
        finally { button.disabled = false; }
      };
      dialog.showModal();
      field('printer-name').select();
      return;
    }
    const KINDS = kinds(), stored = p && kindKey(p.adapter, p.model), isAdd = !p;
    // A model that left the table keeps its entry so the device can still be opened and corrected.
    if (stored && !KINDS[stored]) KINDS[stored] = { adapter: p.adapter, label: `${p.manufacturer} ${p.model}`.trim(), manufacturer: p.manufacturer, model: p.model, widths: [p.media_width_mm], widths_mm: Number.isFinite(p.tape_width_mm) ? [p.tape_width_mm] : undefined, width: p.media_width_mm, port: Number(portOf(p.endpoint)) || 9100, proven: false };
    const kind = stored || (isAdd ? AUTO_KIND : Object.keys(KINDS)[0]);
    const showFilter = Object.keys(KINDS).length > 10;
    dialog.innerHTML = `<form id="printer-form"><div class="dialog-head"><h2>${p ? '编辑设备' : '添加设备'}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
      <label for="printer-kind">类型 <span id="printer-kind-info"></span></label>
      ${showFilter ? '<input id="printer-kind-filter" class="kind-filter-input" type="search" placeholder="筛选型号" autocomplete="off">' : ''}
      <select id="printer-kind">${kindOptions(KINDS, kind, { includeAuto: isAdd })}</select>
      <div id="printer-ip-field"><label for="printer-ip">IP 地址</label><input id="printer-ip" inputmode="decimal" spellcheck="false" autocomplete="off" placeholder="192.168.1.50" value="${esc(p ? hostOf(p.endpoint) : '')}"></div>
      <div id="printer-uri-field"><label for="printer-uri">IPP 地址</label><input id="printer-uri" spellcheck="false" autocomplete="off" placeholder="ipp://192.168.1.20/ipp/print" value="${esc(p?.adapter === 'ipp' ? p.endpoint : '')}"></div>
      <label for="printer-name">名称 ${info('留空自动命名')}</label><input id="printer-name" maxlength="100" value="${esc(p?.name || '')}">
      <details class="more"><summary>更多</summary>
        <div class="field-grid">
          <div id="printer-port-field"><label for="printer-port">端口</label><input id="printer-port" type="number" min="1" max="65535" value="${esc(p && p.adapter !== 'ipp' ? portOf(p.endpoint) : '9100')}"></div>
          <div id="printer-width-field"><label for="printer-media">带宽 mm ${info('添加后自动同步')}</label><select id="printer-media"></select></div>
          <div><label for="printer-location">位置</label><input id="printer-location" maxlength="100" value="${esc(p?.location || '')}"></div>
          <div id="printer-make-field"><label for="printer-manufacturer">厂商</label><input id="printer-manufacturer" maxlength="80" value="${esc(p?.manufacturer || '')}"></div>
          <div id="printer-model-field"><label for="printer-model">型号</label><input id="printer-model" maxlength="100" value="${esc(p?.model || '')}"></div>
          <div><label for="printer-web">管理页 ${info('设备管理页，须同 IP')}</label><input id="printer-web" type="url" spellcheck="false" value="${esc(p?.web_url || '')}"></div>
        </div>
        ${switchRow({ id: 'printer-enabled', label: '启用', checked: Boolean(p?.enabled ?? true) })}
      </details>
      <div id="printer-error" class="form-message" role="alert"></div>
      <div class="form-actions"><button type="button" data-close-dialog>取消</button><button class="primary" type="submit">${p ? '保存' : '添加'}</button></div></form>`;
    const field = (id) => dialog.querySelector(`#${id}`);
    function kindChanged() {
      const value = field('printer-kind').value;
      const submitBtn = dialog.querySelector('button[type=submit]');
      if (value === AUTO_KIND) {
        if (submitBtn) submitBtn.disabled = false;
        field('printer-kind-info').innerHTML = info(KIND_TIPS.auto);
        field('printer-ip-field').hidden = false; field('printer-uri-field').hidden = true;
        field('printer-port-field').hidden = true; field('printer-width-field').hidden = true;
        field('printer-make-field').hidden = true; field('printer-model-field').hidden = true;
        field('printer-media').innerHTML = '';
        return;
      }
      const item = KINDS[value], previous = field('printer-media').value || String(p?.media_width_mm || '');
      if (!item) {
        if (submitBtn) submitBtn.disabled = true;
        return;
      }
      if (submitBtn) submitBtn.disabled = false;
      const hasWidths = Array.isArray(item.widths) && item.widths.length > 0;
      field('printer-kind-info').innerHTML = info(KIND_TIPS[item.adapter]);
      field('printer-ip-field').hidden = item.adapter === 'ipp'; field('printer-uri-field').hidden = item.adapter !== 'ipp';
      field('printer-port-field').hidden = item.adapter !== 'raw_tcp'; field('printer-width-field').hidden = !hasWidths;
      field('printer-make-field').hidden = !!item.model; field('printer-model-field').hidden = !!item.model;
      field('printer-media').innerHTML = (hasWidths ? item.widths : []).map((width) => `<option value="${width}">${esc(tapeWidthText(item, width))}</option>`).join('');
      if (hasWidths) field('printer-media').value = item.widths.includes(Number(previous)) ? previous : String(item.width);
    }
    field('printer-kind-filter')?.addEventListener('input', () => {
      const q = field('printer-kind-filter').value;
      const includeAuto = isAdd && (!q.trim() || '自动'.includes(q.trim()));
      const filtered = filterPrinterKinds(KINDS, q);
      const keys = Object.keys(filtered);
      const prev = field('printer-kind').value;
      if (!keys.length && !includeAuto) {
        field('printer-kind').innerHTML = '<option value="" disabled selected>无匹配型号</option>';
      } else {
        const nextSel = includeAuto && prev === AUTO_KIND ? AUTO_KIND : (keys.includes(prev) ? prev : (includeAuto ? AUTO_KIND : keys[0]));
        field('printer-kind').innerHTML = kindOptions(filtered, nextSel, { includeAuto });
      }
      kindChanged();
    });
    field('printer-kind').onchange = kindChanged; kindChanged();
    field('printer-form').onsubmit = async (event) => {
      event.preventDefault();
      const button = event.submitter || dialog.querySelector('button[type=submit]');
      const idleLabel = p ? '保存' : '添加';
      button.disabled = true; setFormError(field('printer-error'), '');
      try {
        const selectedKind = field('printer-kind').value;
        let body;
        if (selectedKind === AUTO_KIND) {
          const ip = field('printer-ip').value.trim();
          if (!ip) throw new Error('请填写 IP 地址');
          button.textContent = '识别中…';
          body = {
            adapter: AUTO_KIND,
            address: ip,
            name: field('printer-name').value.trim(),
            location: field('printer-location').value.trim(),
            web_url: field('printer-web').value.trim() || null,
            enabled: field('printer-enabled').checked,
          };
        } else {
          const item = KINDS[selectedKind];
          if (!item) throw new Error('请选择设备类型');
          const adapter = item.adapter, ip = field('printer-ip').value.trim();
          if (adapter !== 'ipp' && !ip) throw new Error('请填写 IP 地址');
          const host = ip.includes(':') ? `[${ip}]` : ip, port = adapter === 'raw_tcp' ? field('printer-port').value : item.port;
          const endpoint = adapter === 'ipp' ? field('printer-uri').value.trim() : `tcp://${host}:${port}`;
          const model = item.model || field('printer-model').value.trim(), manufacturer = item.manufacturer || field('printer-manufacturer').value.trim();
          const hasWidths = Array.isArray(item.widths) && item.widths.length > 0;
          body = { name: field('printer-name').value.trim() || `${model || item.short} ${ip || hostOf(endpoint)}`.trim(), manufacturer, model, location: field('printer-location').value.trim(), adapter, endpoint, web_url: field('printer-web').value.trim() || null, media_width_mm: hasWidths ? Number(field('printer-media').value) : null, enabled: field('printer-enabled').checked };
        }
        const saved = await api(p ? `/api/printers/${encodeURIComponent(p.id)}` : '/api/printers', p ? 'PUT' : 'POST', body);
        dialog.close();
        await refresh();
        if (saved.enabled) await syncPrinters([saved.id]); else toast('设备已保存', { tone: 'success', source: noticeSource('printer-save', saved.id) });
      } catch (error) { setFormError(field('printer-error'), error, p ? { deviceName: p.name || '' } : null); }
      finally { button.disabled = false; button.textContent = idleLabel; }
    };
    dialog.showModal();
    field(p ? 'printer-name' : 'printer-ip').focus();
  }
  dialog.addEventListener('click', (event) => { if (event.target.closest('[data-close-dialog]')) dialog.close(); });

  /** The model table for the community: searchable & filterable by manufacturer and support status. */
  function openModelTable() {
    const all = models();
    const makers = [...new Set(all.map((m) => m.manufacturer).filter(Boolean))];
    const wide = $('discovery-dialog');
    wide.innerHTML = `<div class="dialog-head"><h2>机型表</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
      <div class="catalog-filters">
        <input id="model-table-search" type="search" placeholder="搜索机型或宽度" autocomplete="off">
        <select id="model-table-maker" aria-label="品牌"><option value="">全部品牌</option>${makers.map((mk) => `<option value="${esc(mk)}">${esc(mk)}</option>`).join('')}</select>
        <select id="model-table-status" aria-label="状态"><option value="">全部状态</option><option value="supported">支持</option><option value="local_agent">代理</option><option value="unsupported">暂不支持</option></select>
        <span id="model-table-count" class="muted"></span>
      </div>
      <div id="model-table-results" class="discovery-results model-table"></div>`;
    const renderModelRows = () => {
      const filtered = filterModelTable(all, {
        query: wide.querySelector('#model-table-search')?.value || '',
        maker: wide.querySelector('#model-table-maker')?.value || '',
        status: wide.querySelector('#model-table-status')?.value || '',
      }, tapeWidthText);
      wide.querySelector('#model-table-count').textContent = `${count(filtered.length)} / ${count(all.length)} 款`;
      const container = wide.querySelector('#model-table-results');
      if (!filtered.length) { container.innerHTML = emptyState('无匹配机型'); return; }
      const rows = filtered.map((m) => {
        const st = modelStatusInfo(m);
        const w = formatModelWidths(m, tapeWidthText);
        return `<tr><td class="identity"><strong>${esc(`${m.manufacturer} ${m.model}`)}</strong><span class="sub">${esc(m.series || m.family || '')}</span></td>
          <td data-label="耗材 / 带宽"${tip(w.tip)}>${esc(w.text)}${w.note ? `<span class="sub">${esc(w.note)}</span>` : ''}</td>
          <td data-label="状态"><span class="status ${st.tone}"${tip(st.note)}>${esc(st.text)}</span></td></tr>`;
      }).join('');
      container.innerHTML = `<table class="grid"><thead><tr><th>机型</th><th>耗材 / 带宽</th><th>状态</th></tr></thead><tbody>${rows}</tbody></table>`;
    };
    for (const sel of ['#model-table-search', '#model-table-maker', '#model-table-status']) {
      wide.querySelector(sel)?.addEventListener(sel.includes('search') ? 'input' : 'change', renderModelRows);
    }
    renderModelRows();
    wide.showModal();
  }

  /** The consumables of the official editors, searchable & filterable with cleaned labels. */
  function openSupplyTable() {
    const wide = $('discovery-dialog');
    const allMakers = supplies().manufacturers.filter((maker) => maker.tape_colors.length || maker.media.length);
    const makerNames = [...new Set(allMakers.map((m) => m.manufacturer).filter(Boolean))];
    const kindKeys = [...new Set(allMakers.flatMap((m) => [...(m.combinations || []).map((c) => c.kind), ...(m.media || []).map((item) => item.kind)]).filter(Boolean))];
    const supplyNote = supplies().note || '';
    wide.innerHTML = `<div class="dialog-head"><h2>耗材表${supplyNote ? ` ${info(supplyNote)}` : ''}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
      <div class="catalog-filters">
        <input id="supply-table-search" type="search" placeholder="搜索颜色、类型或机型" autocomplete="off">
        <select id="supply-table-maker" aria-label="品牌"><option value="">全部品牌</option>${makerNames.map((mk) => `<option value="${esc(mk)}">${esc(mk)}</option>`).join('')}</select>
        <select id="supply-table-kind" aria-label="耗材类型"><option value="">全部类型</option>${kindKeys.map((k) => `<option value="${esc(k)}">${esc(KIND_TEXT[k] || k)}</option>`).join('')}</select>
      </div>
      <div id="supply-table-results" class="discovery-results model-table supply-table"></div>`;
    const renderSection = (maker) => {
      const families = [...new Set(maker.combinations.map((c) => c.family))];
      const swatch = (look, name) => `<figure${tip(describeColours(look))}>${supplyArt(look, { width: 96 })}<figcaption>${esc(name)}</figcaption></figure>`;
      const white = maker.tape_colors.find((c) => c.rgb === '#ffffff') || null, black = maker.text_colors.find((c) => c.rgb === '#000000') || null;
      const distinct = (c, index, all) => all.findIndex((other) => other.rgb === c.rgb) === index;
      const tapeList = (maker.tape_colors_filtered || []).filter(distinct);
      const textList = (maker.text_colors_filtered || []).filter(distinct);
      const detected = `${tapeList.length ? `<h4>带色</h4><div class="supply-grid">${tapeList.map((c) => swatch({ kind: 'tape', widthMm: 12, tape: c, text: c.rgb === '#000000' ? white : black }, cleanSupplyName(c.name))).join('')}</div>` : ''}${textList.length ? `<h4>字色</h4><div class="supply-grid">${textList.map((c) => swatch({ kind: 'tape', widthMm: 12, tape: c.rgb === '#ffffff' ? maker.tape_colors.find((t) => t.rgb === '#000000') : white, text: c }, formatTextColorCaption(c.name))).join('')}</div>` : ''}`;
      const pairs = families.map((family) => `<h4>${esc(cleanSupplyFamily(family))}</h4><div class="supply-grid">${maker.combinations.filter((c) => c.family === family).map((c) => {
        const look = lookOfCombination(maker, c, c.kind === 'ribbon' ? 24 : 12);
        const tapeLabel = cleanSupplyName(look.tape?.name || '—');
        const textLabel = look.text?.name ? formatTextColorCaption(look.text.name) : '';
        return `<figure${tip(`${KIND_TEXT[c.kind] || c.kind} · ${describeColours(look)}`)}>${supplyArt(look, { width: 96 })}<figcaption>${esc(tapeLabel)}<span class="sub">${esc(textLabel)}</span></figcaption></figure>`;
      }).join('')}</div>`).join('');
      const plain = { tape: white, text: black };
      const media = maker.media.map((m) => `<tr><td class="identity"><span class="supply-cell">${supplyArt({ kind: m.kind, widthMm: m.width_mm, centerHoleMm: m.center_hole_no_print_mm ?? null, ...plain }, { width: 60, sample: '' })}<strong>${esc(m.name)}</strong></span></td><td data-label="类型">${esc(KIND_TEXT[m.kind] || m.kind)}</td><td data-label="适用机型" class="sub">${esc(m.models.join('、'))}</td><td data-label="状态">${m.native_models.length ? `<span class="status good"${tip(m.native_models.join('、'))}>${m.native_models.length === m.models.length ? '支持' : '部分机型'}</span>` : `<span class="status off"${tip('暂不支持')}>暂不支持</span>`}</td></tr>`).join('');
      return `<section><h3>${esc(maker.manufacturer)}</h3>${pairs}${detected}${media ? `<h4>耗材规格</h4><table class="grid"><thead><tr><th>耗材</th><th>类型</th><th>适用机型</th><th>状态</th></tr></thead><tbody>${media}</tbody></table>` : ''}</section>`;
    };
    const renderSupplies = () => {
      const filtered = filterSupplyCatalogue(allMakers, {
        query: wide.querySelector('#supply-table-search')?.value || '',
        maker: wide.querySelector('#supply-table-maker')?.value || '',
        kind: wide.querySelector('#supply-table-kind')?.value || '',
      }, KIND_TEXT);
      wide.querySelector('#supply-table-results').innerHTML = filtered.map(renderSection).join('') || emptyState('无匹配耗材');
    };
    for (const sel of ['#supply-table-search', '#supply-table-maker', '#supply-table-kind']) {
      wide.querySelector(sel)?.addEventListener(sel.includes('search') ? 'input' : 'change', renderSupplies);
    }
    renderSupplies();
    wide.showModal();
  }

  async function tapeFeed(p, cut) {
    if (p.adapter !== 'epson_labelworks' || feeding.has(p.id)) return;
    const label = cut ? '传送裁切标签带' : '传送标签带';
    const message = cut
      ? '送出一段标签带并全切'
      : '送出一段标签带，不裁切';
    if (!await confirmBox({ title: `${label}（${p.name}）？`, message, confirm: cut ? '传送并裁切' : '传送标签带' })) return;
    feeding.add(p.id);
    if (panelId === p.id) renderPanel();
    try {
      await api(`/api/printers/${encodeURIComponent(p.id)}/tape-feed`, 'POST', { cut });
      toast(`${p.name}：${label}完成`, { tone: 'success', source: noticeSource('tape-feed', p.id) });
      await refresh();
    } catch (error) { pageError(error.message); }
    finally {
      feeding.delete(p.id);
      if (panelId === p.id) renderPanel();
    }
  }
  async function cancelPrinterJob(p) {
    if (!canCancelQl2Printer(p) || feeding.has(p.id)) return;
    if (!await confirmBox({ title: `取消打印（${p.name}）？`, message: '中断当前打印并复位设备', confirm: '确认取消', danger: true })) return;
    feeding.add(p.id);
    if (panelId === p.id) renderPanel();
    try {
      await api(`/api/printers/${encodeURIComponent(p.id)}/cancel`, 'POST');
      toast(`${p.name}：已取消打印`, { tone: 'success', source: noticeSource('printer-cancel', p.id) });
      await refresh();
    } catch (error) { pageError(error.message); }
    finally {
      feeding.delete(p.id);
      if (panelId === p.id) renderPanel();
    }
  }
  async function toggle(p) {
    await api(`/api/printers/${encodeURIComponent(p.id)}`, 'PUT', { ...printerFields(p), enabled: !p.enabled });
    toast(p.enabled ? '设备已停用' : '设备已启用', { tone: 'success', source: noticeSource('printer-toggle', p.id) });
    await refresh();
    if (!p.enabled) await syncPrinters([p.id], { quiet: true });
  }
  async function remove(p) {
    if (!await confirmBox({ title: `删除设备“${p.name}”？`, message: '删除后不可恢复，任务保留', confirm: '删除', danger: true })) return;
    await api(`/api/printers/${encodeURIComponent(p.id)}`, 'DELETE');
    toast('设备已删除', { tone: 'success', source: noticeSource('printer-delete', p.id) });
    if (panelId === p.id) closePanel();
    await refresh();
  }
  function openPrinterInEditor(p) {
    closePanel();
    if (onEditLabel) onEditLabel(p);
    else if (typeof location !== 'undefined') location.hash = editorRouteForPrinter(p).hash;
  }
  function rowMenu(anchor, p) {
    const web = safeWebUrl(p.web_url), model = modelOf(p);
    showMenu(anchor, [
      ...(canOpenPrinterInEditor(p) ? [{ label: '编辑标签', icon: 'label', disabled: !p.enabled, run: () => openPrinterInEditor(p) }] : []),
      { label: '同步', icon: 'sync', disabled: Boolean(state.syncing?.has(p.id)), run: () => syncPrinters([p.id]).catch((error) => pageError(error.message)) },
      { label: '详情', icon: 'panel', run: () => openPanel(p.id) },
      ...(canDeviceSettingsPrinter(p, hasDeviceSettings(model)) ? [{ label: '设备设置', icon: 'tune', run: () => deviceSettingsDialog.open(p, model) }] : []),
      ...(canTapeFeedPrinter(p) ? [
        { label: '传送标签带', icon: 'feed', disabled: feeding.has(p.id), run: () => tapeFeed(p, false) },
        { label: '传送裁切标签带', icon: 'cut', disabled: feeding.has(p.id), run: () => tapeFeed(p, true) },
      ] : []),
      { label: '编辑设备', icon: 'edit', run: () => openDialog(p) },
      { label: p.enabled ? '停用' : '启用', icon: 'lock', run: () => toggle(p).catch((error) => pageError(error.message)) },
      ...(web ? [{ label: '管理页', icon: 'globe', run: () => window.open(web, '_blank', 'noopener,noreferrer') }] : []),
      '-',
      { label: '删除', icon: 'trash', danger: true, run: () => remove(p).catch((error) => pageError(error.message)) },
    ]);
  }
  async function setQlRollKind(p, rollKind) {
    const isCurrent = rollKindGuard.begin(`roll-kind:${p.id}`);
    try {
      await api(`/api/printers/${encodeURIComponent(p.id)}/roll-kind`, 'PUT', { roll_media_kind: rollKind });
      if (!isCurrent()) return;
      toast(rollKind === 'dk_2251_bicolor' ? '已确认黑红卷' : '已确认黑白卷', { tone: 'success', source: noticeSource('roll-kind', p.id) });
      await refresh();
    } catch (error) { if (isCurrent()) pageError(error.message); }
  }
  document.addEventListener('click', (event) => {
    const linkBtn = event.target.closest('[data-channel-link]');
    if (linkBtn && !linkBtn.disabled) { const lp = printerById(linkBtn.dataset.id); if (lp) channelLink.handleClick(linkBtn, lp); return; }
    const button = event.target.closest('[data-printer-command]');
    if (!button || button.disabled) return;
    const action = button.dataset.printerCommand, p = printerById(button.dataset.id);
    if (action === 'close-panel') closePanel();
    if (!p) return;
    if (action === 'edit-label') { if (p.enabled && canOpenPrinterInEditor(p)) openPrinterInEditor(p); return; }
    if (action === 'details') openPanel(p.id);
    if (action === 'menu') rowMenu(button, p);
    if (action === 'edit') openDialog(p);
    if (action === 'device-settings') deviceSettingsDialog.open(p, modelOf(p));
    if (action === 'tape-feed') tapeFeed(p, false);
    if (action === 'tape-feed-cut') tapeFeed(p, true);
    if (action === 'ql2-cancel') cancelPrinterJob(p);
    if (action === 'roll-bicolor') setQlRollKind(p, 'dk_2251_bicolor');
    if (action === 'roll-mono') setQlRollKind(p, 'dk_2205_mono');
  });
  return { render, openDialog, openModelTable, openSupplyTable, openPanel, closePanel };
}
