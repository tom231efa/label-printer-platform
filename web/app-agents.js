// Local agents section inside the Devices page: agent list, install command dialog,
// per-agent device registration / Editor Lite retry, Wi-Fi Direct controls, rename, and uninstall.
import { count, emptyState, formatDate, models } from './app-common.js';
import {
  AGENT_TRANSPORTS,
  agentIdFromEndpoint,
  agentModelsForTransport,
  buildInstallCommands,
  channelIconInfo,
  formatAgentCapacity,
  formatAgentOs,
  groupAgentDialogRows,
  pendingAgentDeviceCount,
  transportIconMeta,
} from './agent-helpers.js';
import {
  agentCanCallWifiDirectApi,
  agentHasSelectedWifiDevice,
  agentSupportsWifiDirect,
  renderWifiDirectToolbarHtml,
  wifiDirectCredentialInfo,
  wifiDirectHostStatusInfo,
  wifiDirectRowActions,
  wifiDirectRowPrimaryAction,
} from './agent-wifi-direct.js';
import { mountAgentWifiDirect } from './agent-wifi-direct-ui.js';
import { command, confirmBox, copyBox, esc, icon, noticeSource, setFormError, showMenu, tip } from './ui.js';

const $ = (id) => document.getElementById(id);

function renderChannelsHtml(channels) {
  if (!Array.isArray(channels) || !channels.length) return '';
  return `<span class="channel-icons">${channels.map((ch) => {
    const meta = channelIconInfo(ch, channels.length);
    return `<span class="channel-icon is-${meta.state}"${tip(meta.tipText)} aria-label="${esc(meta.tipText)}">${icon(meta.iconName)}</span>`;
  }).join('')}</span>`;
}

function renderAgentTransportsHtml(agent) {
  const raw = Array.isArray(agent?.transports) ? agent.transports : [];
  const present = new Set(raw.filter((t) => AGENT_TRANSPORTS.includes(t)));
  if (agentSupportsWifiDirect(agent)) present.add('wifi_direct');
  const list = AGENT_TRANSPORTS.filter((t) => present.has(t));
  if (!list.length) return '';
  return `<span class="channel-icons">${list.map((t) => {
    const { iconName, label } = transportIconMeta(t);
    let cls = agent?.online ? 'is-standby' : 'is-offline';
    let tipText = label;
    if (t === 'wifi_direct' && agent?.online) {
      const host = wifiDirectHostStatusInfo(agent.wifi_direct_status, {
        online: true,
        supported: true,
      });
      if (!host.canConnect) {
        cls = 'is-offline';
        tipText = host.notice || label;
      } else if (!host.canScan) {
        tipText = host.scanTip || label;
      }
    }
    return `<span class="channel-icon ${cls}"${tip(tipText)} aria-label="${esc(tipText)}">${icon(iconName)}</span>`;
  }).join('')}</span>`;
}

function formatClock(ts) {
  return ts ? new Date(ts * 1000).toLocaleTimeString('zh-CN', { hour12: false }) : '';
}

function modelOptions(usbModels, selectedKey) {
  const makers = [...new Set(usbModels.map((m) => m.manufacturer).filter(Boolean))];
  const option = (m) => {
    const val = `${m.adapter}/${m.model}`;
    return `<option value="${esc(val)}"${val === selectedKey ? ' selected' : ''}>${esc(m.manufacturer)} ${esc(m.model)}</option>`;
  };
  return makers
    .map((maker) => `<optgroup label="${esc(maker)}">${usbModels.filter((m) => m.manufacturer === maker).map(option).join('')}</optgroup>`)
    .join('');
}

async function copyText(text, toast) {
  const opts = { tone: 'success', source: noticeSource('copy', 'agent-install') };
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      toast('已复制', opts);
      return;
    }
  } catch { /* fall through to execCommand / copyBox */ }
  try {
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.append(area);
    area.select();
    const ok = document.execCommand('copy');
    area.remove();
    if (ok) { toast('已复制', opts); return; }
  } catch { /* fall through to copyBox */ }
  await copyBox({ title: '复制命令', value: text });
}

export function mountAgents({ api, state, toast, refresh, pageError, onAgentsUpdated }) {
  const section = $('agent-section');
  const dialog = $('agent-dialog');
  let items = [];
  let installers = { linux: false, windows: false };
  let lastRenderKey = '';
  let lastSnapshot = '';
  let activeDevicesAgentId = null;
  let lastDialogRows = [];
  let dialogError = '';

  function agentById(id) {
    return items.find((a) => a.agent_id === id) || null;
  }

  function agentNameByEndpoint(endpoint) {
    const id = agentIdFromEndpoint(endpoint);
    return id ? (agentById(id)?.name || '') : '';
  }

  function setDialogError(message = '') {
    dialogError = message instanceof Error ? message.message : String(message || '');
    setFormError(dialog.querySelector('#agent-dialog-error'), message || '');
  }

  function rerenderActiveDevicesDialog() {
    if (!activeDevicesAgentId || !dialog.open) return;
    const current = agentById(activeDevicesAgentId);
    if (current) renderDevicesDialog(current); else dialog.close();
  }

  const wifiDirect = mountAgentWifiDirect({
    api,
    toast,
    refresh,
    reloadAgents: load,
    onDialogError: setDialogError,
    onStateChange: rerenderActiveDevicesDialog,
  });

  function resetCache() {
    items = [];
    installers = { linux: false, windows: false };
    lastRenderKey = '';
    lastSnapshot = '';
    activeDevicesAgentId = null;
    lastDialogRows = [];
    dialogError = '';
    wifiDirect.resetCache();
  }

  async function load() {
    const data = await api('/api/agents');
    const nextItems = Array.isArray(data?.items) ? data.items : [];
    const nextInstallers = data?.installers || { linux: false, windows: false };
    const snap = JSON.stringify([nextItems, nextInstallers]);
    items = nextItems;
    installers = nextInstallers;
    const changed = snap !== lastSnapshot;
    lastSnapshot = snap;
    if (state.view === 'printers') render();
    if (changed) onAgentsUpdated?.();
    if (activeDevicesAgentId && dialog.open) {
      const current = agentById(activeDevicesAgentId);
      if (current) renderDevicesDialog(current); else dialog.close();
    }
  }

  function render() {
    if (!section) return;
    const query = state.search;
    const key = JSON.stringify([items, query]);
    if (key === lastRenderKey) return;
    lastRenderKey = key;

    const rows = items.filter((a) => !query || [a.name, a.hostname, a.os, a.arch, a.agent_version]
      .some((v) => String(v || '').toLowerCase().includes(query)));
    const onlineCount = rows.filter((a) => a.online).length;
    const summary = `${count(rows.length)} 台${onlineCount ? ` · ${count(onlineCount)} 台在线` : ''}`;

    const body = !rows.length
      ? emptyState(
        items.length ? '无匹配代理' : '',
        items.length ? '' : command({ icon: 'add', text: '新增代理', attrs: 'data-action="add-agent"', className: 'primary' }),
      )
      : `<table class="grid"><thead><tr><th>代理</th><th>状态</th><th>系统</th><th>版本</th><th>设备</th><th>最近在线</th><th class="actions-cell"></th></tr></thead><tbody>${rows.map((a) => {
        const pending = a.online ? pendingAgentDeviceCount(a) : 0;
        const devList = Array.isArray(a.devices) ? a.devices : [];
        const hasWifiPwPending = a.online && devList.some((d) => !d.printer_id && d.transport === 'wifi_direct' && wifiDirectCredentialInfo(d.wifi_direct).needsPassword);
        const hasRegisteredWifiAuthFail = a.online && devList.some((d) => d.printer_id && d.transport === 'wifi_direct' && d.wifi_direct?.credential_state === 'auth_failed');
        const statusHtml = a.online
          ? '<span class="status good">在线</span>'
          : '<span class="status off">离线</span>';
        const pendingBadge = pending > 0
          ? `<button type="button" class="batch-badge" data-agent-command="devices" data-id="${esc(a.agent_id)}"${tip(hasWifiPwPending ? '点击配置设备' : '选择机型登记')}>${count(pending)} 台待${hasWifiPwPending ? '配置' : '登记'}</button>`
          : '';
        const authFailBadge = hasRegisteredWifiAuthFail
          ? `<button type="button" class="batch-badge is-error" data-agent-command="devices" data-id="${esc(a.agent_id)}"${tip('输入设备密码')}>连接密码错误</button>`
          : '';
        const noSelectionBadge = a.online && a.selection_configured === false
          ? `<span class="status warn"${tip('运行引导选择设备')}>未选设备</span>`
          : '';
        const capChips = formatAgentCapacity(a);
        const capHtml = capChips.length
          ? `<span class="agent-cap-list">${capChips.map((c) => `<span class="agent-cap${c.full ? ' is-full' : ''}"${tip(c.full ? '代理繁忙' : '可同时控制数')}>${esc(c.text)}</span>`).join('')}</span>`
          : '';
        const hostSub = a.hostname && a.hostname !== a.name ? `<span class="sub">${esc(a.hostname)}</span>` : '';
        const devText = `${count(a.printer_count)} 台${pending > 0 ? `（+${count(pending)}）` : ''}`;
        return `<tr data-agent-row="${esc(a.agent_id)}">
          <td class="identity"><div class="agent-address"><button type="button" class="link strong" data-agent-command="devices" data-id="${esc(a.agent_id)}">${esc(a.name)}</button>${renderAgentTransportsHtml(a)}</div>${hostSub}</td>
          <td data-label="状态"><div class="status-row">${statusHtml}${noSelectionBadge}${capHtml}${pendingBadge}${authFailBadge}</div></td>
          <td data-label="系统">${esc(formatAgentOs(a.os, a.arch))}</td>
          <td data-label="版本" class="mono">${esc(a.agent_version || '—')}</td>
          <td data-label="设备">${esc(devText)}</td>
          <td data-label="最近在线">${esc(formatDate(a.last_seen_at))}</td>
          <td class="actions-cell"><div class="row-actions">${command({ icon: 'more', tipText: '更多', attrs: `data-agent-command="menu" data-id="${esc(a.agent_id)}"` })}</div></td>
        </tr>`;
      }).join('')}</tbody></table>`;

    section.innerHTML = `<div class="section-head"><h2>代理</h2><span class="muted">${esc(summary)}</span></div><div class="card flush">${body}</div>`;
  }

  async function openAddDialog() {
    activeDevicesAgentId = null;
    dialog.innerHTML = `<div class="dialog-head"><h2>新增代理</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
      <div id="agent-install-body"><p class="muted">正在生成配对码…</p></div>
      <div id="agent-dialog-error" class="form-message" role="alert"></div>
      <div class="form-actions"><button type="button" id="agent-reissue" hidden>重新生成</button><button type="button" class="primary" data-close-dialog>关闭</button></div>`;
    if (!dialog.open) dialog.showModal();
    await issueAndRenderInstallCommands();
  }

  async function issueAndRenderInstallCommands() {
    const body = dialog.querySelector('#agent-install-body');
    const errEl = dialog.querySelector('#agent-dialog-error');
    const reissueBtn = dialog.querySelector('#agent-reissue');
    setFormError(errEl, '');
    if (reissueBtn) reissueBtn.disabled = true;
    try {
      const data = await api('/api/agents/pair-codes', 'POST');
      installers = data.installers || installers;
      const cmds = buildInstallCommands(location.origin, data.pair_code, installers);
      const blocks = [];
      if (cmds.linux) {
        blocks.push(`<div class="cmd-block"><div class="cmd-label">Linux</div><div class="cmd-copy-row"><code class="cmd-code">${esc(cmds.linux)}</code>${command({ icon: 'copy', tipText: '复制', attrs: 'data-copy-cmd="linux"' })}</div></div>`);
      }
      if (cmds.windows) {
        blocks.push(`<div class="cmd-block"><div class="cmd-label">Windows</div><div class="cmd-copy-row"><code class="cmd-code">${esc(cmds.windows)}</code>${command({ icon: 'copy', tipText: '复制', attrs: 'data-copy-cmd="windows"' })}</div></div>`);
      }
      const expireText = data.expires_at ? `配对码有效至 ${formatClock(data.expires_at)}` : '配对码一次性有效';
      body.innerHTML = blocks.length
        ? `${blocks.join('')}<p class="sub">运行后按提示选择设备</p><p class="sub agent-expire">${esc(expireText)}</p>`
        : `<p class="muted">未配置安装文件</p>`;
      body.dataset.linuxCmd = cmds.linux || '';
      body.dataset.windowsCmd = cmds.windows || '';
      if (reissueBtn) {
        reissueBtn.hidden = !blocks.length;
        reissueBtn.onclick = () => issueAndRenderInstallCommands();
      }
    } catch (error) {
      if (body) body.innerHTML = '';
      setFormError(errEl, error);
    } finally {
      if (reissueBtn) reissueBtn.disabled = false;
    }
  }

  function renderDevicesDialog(agent) {
    activeDevicesAgentId = agent.agent_id;
    const allModels = models();
    const grouped = groupAgentDialogRows(agent);
    lastDialogRows = grouped;
    const hostInfo = wifiDirectHostStatusInfo(agent.wifi_direct_status, {
      online: Boolean(agent.online),
      supported: agentCanCallWifiDirectApi(agent),
    });

    const allRows = grouped.map((entry, rowIdx) => {
      if (entry.kind === 'registered') {
        const wd = entry.wifi_direct_device;
        const cred = wd ? wifiDirectCredentialInfo(wd.wifi_direct) : null;
        const actions = wifiDirectRowActions(entry, agent);
        const subParts = [[entry.manufacturer, entry.model].filter(Boolean).join(' '), wd?.wifi_direct?.ssid || ''].filter(Boolean);
        let statusCell = `<span class="status ${entry.online ? 'good' : 'off'}">${entry.online ? '已登记' : '离线'}</span>`;
        if (cred?.state === 'auth_failed') statusCell = '<span class="status bad">连接密码错误</span>';
        else if (entry.status === 'agent_busy') statusCell = '<span class="status warn">代理繁忙</span>';
        let actionCell = '<span class="muted">自动同步</span>';
        if (cred?.state === 'auth_failed' && hostInfo.canConnect) {
          const extra = actions.filter((item) => item.kind !== 'password');
          actionCell = `<div class="row-actions"><button type="button" class="cmd primary" data-wifi-password-row="${rowIdx}">输入密码</button>${extra.length ? command({ icon: 'more', tipText: '更多', attrs: `data-wifi-row-menu="${rowIdx}"` }) : ''}</div>`;
        } else if (actions.length) {
          actionCell = `<div class="row-actions">${command({ icon: 'more', tipText: '更多', attrs: `data-wifi-row-menu="${rowIdx}"` })}</div>`;
        }
        return `<tr>
          <td class="identity"><div class="agent-address">${renderChannelsHtml(entry.channels)}<strong>${esc(entry.name)}</strong></div><span class="sub">${esc(subParts.join(' · '))}</span></td>
          <td data-label="状态">${statusCell}</td>
          <td class="actions-cell">${actionCell}</td>
        </tr>`;
      }
      if (entry.kind === 'detached') {
        const actions = wifiDirectRowActions(entry, agent);
        const actionCell = actions.length
          ? `<div class="row-actions">${command({ icon: 'more', tipText: '更多', attrs: `data-wifi-row-menu="${rowIdx}"` })}</div>`
          : '<span class="muted">已保留</span>';
        return `<tr>
          <td class="identity"><div class="agent-address">${renderChannelsHtml(entry.channels)}<strong>${esc(entry.name)}</strong></div><span class="sub">${esc([entry.manufacturer, entry.model].filter(Boolean).join(' '))}</span></td>
          <td data-label="状态"><span class="status off">已断开</span></td>
          <td class="actions-cell">${actionCell}</td>
        </tr>`;
      }
      const dev = entry.dev;
      if (entry.kind === 'editor_lite') {
        const err = dev.editor_lite_error ? `<span class="sub">${esc(dev.editor_lite_error)}</span>` : '';
        return `<tr>
          <td class="identity"><div class="agent-address">${renderChannelsHtml(entry.channels)}<strong>${esc(dev.model || dev.ieee1284_mdl || '标签设备')}</strong></div>${err}</td>
          <td data-label="状态"><span class="status warn">精简模式</span></td>
          <td class="actions-cell">${agent.online ? `<button type="button" class="cmd" data-agent-switch-el="${esc(dev.device_key)}">重试切换</button>` : '<span class="muted">代理离线</span>'}</td>
        </tr>`;
      }
      if (dev.transport === 'wifi_direct') {
        const cred = wifiDirectCredentialInfo(dev.wifi_direct);
        const actions = wifiDirectRowActions(entry, agent);
        const isAdding = wifiDirect.isAdding(agent.agent_id, dev.device_key);
        const primary = wifiDirectRowPrimaryAction(entry, agent, { busy: isAdding });
        const ssid = dev.wifi_direct?.ssid || '';
        const label = dev.model || ssid || '无线直连设备';
        const sub = dev.model && ssid ? ssid : '';
        const showAutoOrPassword = cred.needsPassword || cred.canQuickAdd || cred.hasSavedPassword || (dev.adapter && dev.model);
        if (showAutoOrPassword) {
          let actionCell = '<span class="muted">等待连接</span>';
          if (primary?.kind === 'quick_add') {
            actionCell = `<div class="row-actions"><button type="button" class="cmd primary" data-wifi-add-row="${rowIdx}"${primary.disabled ? ' disabled' : ''}>${esc(primary.label)}</button>${actions.length ? command({ icon: 'more', tipText: '更多', attrs: `data-wifi-row-menu="${rowIdx}"${primary.disabled ? ' disabled' : ''}` }) : ''}</div>`;
          } else if (primary?.kind === 'password') {
            const extra = actions.filter((item) => item.kind !== 'password');
            actionCell = `<div class="row-actions"><button type="button" class="cmd primary" data-wifi-password-row="${rowIdx}">${esc(primary.label)}</button>${extra.length ? command({ icon: 'more', tipText: '更多', attrs: `data-wifi-row-menu="${rowIdx}"` }) : ''}</div>`;
          } else if (!hostInfo.canConnect) {
            actionCell = `<span class="muted">${esc(hostInfo.notice || '暂不可用')}</span>`;
          } else if (!dev.online) {
            actionCell = '<span class="muted">离线</span>';
          } else if (actions.length) {
            actionCell = `<div class="row-actions">${command({ icon: 'more', tipText: '更多', attrs: `data-wifi-row-menu="${rowIdx}"` })}</div>`;
          }
          return `<tr data-wifi-row="${esc(dev.device_key)}">
            <td class="identity"><div class="agent-address">${renderChannelsHtml(entry.channels)}<strong>${esc(label)}</strong></div>${sub ? `<span class="sub mono">${esc(sub)}</span>` : ''}</td>
            <td data-label="状态"><span class="status ${cred.badgeTone}">${esc(cred.badgeText)}</span></td>
            <td class="actions-cell">${actionCell}</td>
          </tr>`;
        }
      }
      const selectedKey = dev.adapter && dev.model ? `${dev.adapter}/${dev.model}` : '';
      const label = dev.ieee1284_mdl || dev.model || dev.wifi_direct?.ssid || '未识别设备';
      const hint = dev.location_warning || (dev.serial ? `序列号 ${dev.serial}` : '');
      const candidateModels = agentModelsForTransport(allModels, dev.transport);
      return `<tr data-register-row="${esc(dev.device_key)}">
        <td class="identity"><div class="agent-address">${renderChannelsHtml(entry.channels)}<strong>${esc(label)}</strong></div>${hint ? `<span class="sub">${esc(hint)}</span>` : ''}</td>
        <td data-label="机型"><select class="agent-model-select" aria-label="选择机型">${modelOptions(candidateModels, selectedKey)}</select></td>
        <td class="actions-cell"><button type="button" class="cmd primary" data-agent-register="${esc(dev.device_key)}" data-agent-transport="${esc(dev.transport || 'usb')}">登记</button></td>
      </tr>`;
    });

    const scanning = wifiDirect.isScanning(agent.agent_id);
    const hasWifiDevices = agentHasSelectedWifiDevice(agent);
    const wifiBarHtml = renderWifiDirectToolbarHtml(agent, { scanning, hasWifiDevices });
    const emptyMsg = !agent.online
      ? '代理离线'
      : (agent.selection_configured === false ? '未选设备，请运行引导' : '未发现设备');
    const tableHtml = allRows.length
      ? `<div class="discovery-results"><table class="grid"><thead><tr><th>设备</th><th>状态 / 机型</th><th class="actions-cell"></th></tr></thead><tbody>${allRows.join('')}</tbody></table></div>`
      : emptyState(emptyMsg);
    const hasBluetooth = Array.isArray(agent.transports)
      && (agent.transports.includes('bt_classic') || agent.transports.includes('ble'));
    const pairHint = hasBluetooth
      ? '<p class="sub">蓝牙设备需先在系统蓝牙设置中配对</p>'
      : '';

    dialog.innerHTML = `<div class="dialog-head"><h2>${esc(agent.name)}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
      ${wifiBarHtml}
      ${tableHtml}
      ${pairHint}
      <div id="agent-dialog-error" class="form-message" role="alert"></div>
      <div class="form-actions"><button type="button" class="primary" data-close-dialog>关闭</button></div>`;
    if (dialogError) setFormError(dialog.querySelector('#agent-dialog-error'), dialogError);
  }

  function openDevicesDialog(agent) {
    dialogError = '';
    renderDevicesDialog(agent);
    if (!dialog.open) dialog.showModal();
  }

  function openRenameDialog(agent) {
    activeDevicesAgentId = null;
    dialog.innerHTML = `<form id="agent-rename-form">
      <div class="dialog-head"><h2>重命名代理</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
      <label for="agent-name-input">名称</label>
      <input id="agent-name-input" maxlength="100" required value="${esc(agent.name)}">
      <div id="agent-dialog-error" class="form-message" role="alert"></div>
      <div class="form-actions"><button type="button" data-close-dialog>取消</button><button class="primary" type="submit">保存</button></div>
    </form>`;
    dialog.querySelector('#agent-rename-form').onsubmit = async (event) => {
      event.preventDefault();
      const btn = event.submitter;
      const errEl = dialog.querySelector('#agent-dialog-error');
      const name = dialog.querySelector('#agent-name-input').value.trim();
      if (!name) { setFormError(errEl, '请填写名称'); return; }
      btn.disabled = true; setFormError(errEl, '');
      try {
        await api(`/api/agents/${encodeURIComponent(agent.agent_id)}`, 'PATCH', { name });
        dialog.close();
        toast('名称已更新', { tone: 'success', source: noticeSource('agent-rename', agent.agent_id) });
        await load();
      } catch (error) {
        setFormError(errEl, error);
      } finally {
        btn.disabled = false;
      }
    };
    if (!dialog.open) dialog.showModal();
    dialog.querySelector('#agent-name-input')?.select();
  }

  async function uninstallAgent(agent) {
    const title = agent.online ? `卸载代理“${agent.name}”？` : `删除离线代理“${agent.name}”？`;
    const message = agent.online
      ? '卸载代理并删除名下设备，任务保留'
      : '删除名下设备，重连后自动卸载';
    if (!await confirmBox({ title, message, confirm: agent.online ? '卸载' : '删除', danger: true })) return;
    try {
      const res = await api(`/api/agents/${encodeURIComponent(agent.agent_id)}/uninstall`, 'POST');
      toast(res.online_uninstalled ? '代理已卸载' : '代理已删除', { tone: 'success', source: noticeSource('agent-uninstall', agent.agent_id) });
      await refresh();
    } catch (error) {
      pageError(error.message);
    }
  }

  function rowMenu(anchor, agent) {
    showMenu(anchor, [
      { label: '设备', icon: 'printer', run: () => openDevicesDialog(agent) },
      { label: '重命名', icon: 'rename', run: () => openRenameDialog(agent) },
      '-',
      { label: '卸载', icon: 'trash', danger: true, run: () => uninstallAgent(agent) },
    ]);
  }

  document.addEventListener('click', (event) => {
    const btn = event.target.closest('[data-agent-command]');
    if (!btn || btn.disabled) return;
    const agent = agentById(btn.dataset.id);
    if (!agent) return;
    if (btn.dataset.agentCommand === 'menu') rowMenu(btn, agent);
    if (btn.dataset.agentCommand === 'devices') openDevicesDialog(agent);
  });

  function openWifiPasswordForRow(entry, { isEdit = false } = {}) {
    if (!entry || !activeDevicesAgentId) return;
    const dev = entry.kind === 'registered' ? entry.wifi_direct_device : entry.dev;
    if (!dev || !dev.device_key) return;
    const label = entry.name || [dev.manufacturer, dev.model].filter(Boolean).join(' ') || dev.wifi_direct?.ssid || dev.device_key;
    wifiDirect.openPasswordDialog({
      agentId: activeDevicesAgentId,
      deviceKey: dev.device_key,
      ssid: dev.wifi_direct?.ssid || '',
      bssid: dev.wifi_direct?.bssid || '',
      label,
      adapter: dev.adapter || '',
      model: dev.model || '',
      isEdit,
      isAuthFailed: dev.wifi_direct?.credential_state === 'auth_failed',
      allModels: models(),
    });
  }

  function openWifiRowMenu(anchor, entry) {
    const current = activeDevicesAgentId ? agentById(activeDevicesAgentId) : null;
    if (!current || !entry) return;
    const actions = wifiDirectRowActions(entry, current);
    if (!actions.length) return;
    const label = entry.name || entry.dev?.model || entry.dev?.wifi_direct?.ssid || '该设备';
    showMenu(anchor, actions.map((act) => ({
      label: act.label,
      icon: act.icon,
      danger: Boolean(act.danger),
      run: () => {
        if (act.kind === 'password') openWifiPasswordForRow(entry, { isEdit: false });
        else if (act.kind === 'edit_password') openWifiPasswordForRow(entry, { isEdit: true });
        else if (act.kind === 'disconnect') wifiDirect.disconnect(current.agent_id, act.deviceKey);
        else if (act.kind === 'clear_password') wifiDirect.clearCredential(current.agent_id, act.deviceKey, label);
      },
    })));
  }

  dialog.addEventListener('close', () => {
    activeDevicesAgentId = null;
    lastDialogRows = [];
    dialogError = '';
  });
  dialog.addEventListener('click', async (event) => {
    if (event.target.closest('[data-close-dialog]')) { dialog.close(); return; }

    const copyBtn = event.target.closest('[data-copy-cmd]');
    if (copyBtn) {
      const body = dialog.querySelector('#agent-install-body');
      const cmd = copyBtn.dataset.copyCmd === 'linux' ? body?.dataset.linuxCmd : body?.dataset.windowsCmd;
      if (cmd) await copyText(cmd, toast);
      return;
    }

    const scanBtn = event.target.closest('[data-wifi-scan]');
    if (scanBtn && !scanBtn.disabled && activeDevicesAgentId) {
      await wifiDirect.scan(activeDevicesAgentId);
      return;
    }

    const addWifiBtn = event.target.closest('[data-wifi-add-row]');
    if (addWifiBtn && !addWifiBtn.disabled && activeDevicesAgentId) {
      const entry = lastDialogRows[Number(addWifiBtn.dataset.wifiAddRow)];
      const dev = entry?.dev;
      if (dev?.device_key) {
        await wifiDirect.quickAdd({
          agentId: activeDevicesAgentId,
          deviceKey: dev.device_key,
          ssid: dev.wifi_direct?.ssid || '',
          bssid: dev.wifi_direct?.bssid || '',
          adapter: dev.adapter || '',
          model: dev.model || '',
        });
      }
      return;
    }

    const pwBtn = event.target.closest('[data-wifi-password-row]');
    if (pwBtn && !pwBtn.disabled && activeDevicesAgentId) {
      openWifiPasswordForRow(lastDialogRows[Number(pwBtn.dataset.wifiPasswordRow)], { isEdit: false });
      return;
    }

    const wifiMenuBtn = event.target.closest('[data-wifi-row-menu]');
    if (wifiMenuBtn && !wifiMenuBtn.disabled && activeDevicesAgentId) {
      openWifiRowMenu(wifiMenuBtn, lastDialogRows[Number(wifiMenuBtn.dataset.wifiRowMenu)]);
      return;
    }

    const regBtn = event.target.closest('[data-agent-register]');
    if (regBtn && !regBtn.disabled && activeDevicesAgentId) {
      const key = regBtn.dataset.agentRegister;
      const transport = regBtn.dataset.agentTransport || 'usb';
      const row = regBtn.closest('tr');
      const select = row?.querySelector('.agent-model-select');
      const [adapter, ...rest] = String(select?.value || '').split('/');
      const model = rest.join('/');
      const errEl = dialog.querySelector('#agent-dialog-error');
      if (!adapter || !model) { setFormError(errEl, '请选择机型'); return; }
      regBtn.disabled = true;
      setFormError(errEl, '');
      try {
        await api(`/api/agents/${encodeURIComponent(activeDevicesAgentId)}/devices/register`, 'POST', {
          device_key: key,
          transport,
          adapter,
          model,
        });
        toast('设备已登记', { tone: 'success', source: noticeSource('agent-register', `${activeDevicesAgentId}/${key}`) });
        await refresh();
      } catch (error) {
        setFormError(errEl, error);
      } finally {
        regBtn.disabled = false;
      }
      return;
    }

    const elBtn = event.target.closest('[data-agent-switch-el]');
    if (elBtn && !elBtn.disabled && activeDevicesAgentId) {
      const key = elBtn.dataset.agentSwitchEl;
      const errEl = dialog.querySelector('#agent-dialog-error');
      elBtn.disabled = true;
      setFormError(errEl, '');
      try {
        await api(`/api/agents/${encodeURIComponent(activeDevicesAgentId)}/devices/switch-editor-lite`, 'POST', {
          device_key: key,
        });
        toast('已切换打印模式', { tone: 'success', source: noticeSource('agent-switch-mode', `${activeDevicesAgentId}/${key}`) });
        await refresh();
      } catch (error) {
        setFormError(errEl, error);
      } finally {
        elBtn.disabled = false;
      }
    }
  });

  return { load, render, openAddDialog, resetCache, agentNameByEndpoint };
}
