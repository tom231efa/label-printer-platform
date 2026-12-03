// Pure helpers for local-agent management (zero DOM dependency; unit-tested with node --test).

export const AGENT_USB_ADAPTERS = Object.freeze([
  'brother_raster',
  'epson_labelworks',
  'brother_ql',
  'brother_ql2',
  'brother_tdrj',
  'brother_fbpl',
  'brother_vc500w',
]);
export const AGENT_BT_CLASSIC_ADAPTERS = Object.freeze([
  'brother_raster',
  'epson_labelworks',
  'brother_ql',
  'brother_ql2',
  'brother_tdrj',
  'brother_fbpl',
]);
export const AGENT_BLE_ADAPTERS = Object.freeze(['brother_raster', 'epson_labelworks']);
export const AGENT_WIFI_DIRECT_ADAPTERS = Object.freeze([
  'brother_raster',
  'epson_labelworks',
  'brother_ql',
  'brother_ql2',
  'brother_tdrj',
  'brother_vc500w',
]);
export const AGENT_TRANSPORTS = Object.freeze(['usb', 'bt_classic', 'wifi_direct', 'ble']);

/** Returns true when `transport` is a supported local-agent channel transport token. */
export function isKnownAgentTransport(transport) {
  return AGENT_TRANSPORTS.includes(transport);
}

/** Maps a channel transport token to its original icon name and concise Chinese label. */
export function transportIconMeta(transport) {
  if (transport === 'bt_classic') return { iconName: 'bluetooth', label: '蓝牙' };
  if (transport === 'wifi_direct') return { iconName: 'wifiDirect', label: '无线直连' };
  if (transport === 'ble') return { iconName: 'ble', label: 'BLE' };
  return { iconName: 'usb', label: 'USB' };
}

/** Returns true when a printer endpoint is routed through a local agent. */
export function isAgentEndpoint(endpoint) {
  return typeof endpoint === 'string' && endpoint.startsWith('agent://');
}

/** Extracts the owning agent_id from an `agent://{agent_id}/...` endpoint string. */
export function agentIdFromEndpoint(endpoint) {
  if (!isAgentEndpoint(endpoint)) return '';
  const rest = endpoint.slice('agent://'.length);
  const slash = rest.indexOf('/');
  return slash > 0 ? rest.slice(0, slash) : '';
}

/** Extracts the transport kind (`usb` | `bt_classic` | `wifi_direct` | `ble`) from an `agent://` endpoint URI. */
export function transportFromEndpoint(endpoint) {
  if (!isAgentEndpoint(endpoint)) return '';
  const parts = endpoint.slice('agent://'.length).split('/');
  return parts.length >= 3 ? parts[1] : '';
}

/** Extracts the `device_key` segment from an `agent://{agent_id}/{transport}/{device_key}` URI. */
export function deviceKeyFromEndpoint(endpoint) {
  if (!isAgentEndpoint(endpoint)) return '';
  const parts = endpoint.slice('agent://'.length).split('/');
  return parts.length >= 3 ? parts.slice(2).join('/') : '';
}

/** Returns true when a model entry from `/api/models` is supported over USB via a local agent. */
export function isAgentUsbModel(model) {
  return Boolean(
    model?.native &&
    AGENT_USB_ADAPTERS.includes(model.adapter) &&
    model.connections?.usb &&
    model.agent_identifiers?.usb,
  );
}

/** Returns true when a model entry from `/api/models` is supported over Bluetooth Classic via a local agent. */
export function isAgentBtClassicModel(model) {
  return Boolean(
    model?.native &&
    AGENT_BT_CLASSIC_ADAPTERS.includes(model.adapter) &&
    model.connections?.bluetooth_classic &&
    model.agent_identifiers?.bluetooth_classic,
  );
}

/** Returns true when a model entry from `/api/models` is supported over BLE via a local agent. */
export function isAgentBleModel(model) {
  if (!model?.native || !AGENT_BLE_ADAPTERS.includes(model.adapter)) return false;
  if (!model.connections?.ble || !model.agent_identifiers?.ble) return false;
  // Dual-mode Brother models stay on Bluetooth Classic to match official software behavior.
  if (model.adapter === 'brother_raster' && model.connections?.bluetooth_classic) return false;
  return true;
}

/** Returns true when a model entry from `/api/models` is supported over Wi-Fi Direct via a local agent. */
export function isAgentWifiDirectModel(model) {
  return Boolean(
    model?.native &&
    AGENT_WIFI_DIRECT_ADAPTERS.includes(model.adapter) &&
    model.agent_identifiers?.wifi_direct,
  );
}

/** Returns true when a model entry from `/api/models` is supported by any active local-agent transport. */
export function isAgentSupportedModel(model) {
  return (
    isAgentUsbModel(model) ||
    isAgentBtClassicModel(model) ||
    isAgentBleModel(model) ||
    isAgentWifiDirectModel(model)
  );
}

/** Filters the `/api/models` list down to models supported over USB via a local agent. */
export function agentUsbModels(modelList) {
  return Array.isArray(modelList) ? modelList.filter(isAgentUsbModel) : [];
}

/** Filters `/api/models` for a specific agent transport (`usb` | `bt_classic` | `wifi_direct` | `ble`), or any supported transport. */
export function agentModelsForTransport(modelList, transport = '') {
  if (!Array.isArray(modelList)) return [];
  if (transport === 'bt_classic') return modelList.filter(isAgentBtClassicModel);
  if (transport === 'wifi_direct') return modelList.filter(isAgentWifiDirectModel);
  if (transport === 'ble') return modelList.filter(isAgentBleModel);
  if (transport === 'usb') return modelList.filter(isAgentUsbModel);
  return modelList.filter(isAgentSupportedModel);
}

/** Normalized channel list (`usb` / `bt_classic` / `wifi_direct` / `ble`) for an agent printer; empty for LAN printers. */
export function printerChannels(printer) {
  if (!printer || !isAgentEndpoint(printer.endpoint)) return [];
  if (Array.isArray(printer.agent_channels) && printer.agent_channels.length) {
    return printer.agent_channels
      .filter((ch) => ch && isKnownAgentTransport(ch.transport))
      .map((ch) => ({
        transport: ch.transport,
        device_key: String(ch.device_key || ''),
        online: Boolean(ch.online),
        active: Boolean(ch.active),
      }));
  }
  const transport = transportFromEndpoint(printer.endpoint);
  if (!isKnownAgentTransport(transport)) return [];
  return [{
    transport,
    device_key: deviceKeyFromEndpoint(printer.endpoint),
    online: printer.status !== 'offline',
    active: true,
  }];
}

/** Returns the active transport (`usb` | `bt_classic` | `wifi_direct` | `ble` | '') for an agent printer, or '' for LAN printers. */
export function activePrinterTransport(printer) {
  if (!printer || !isAgentEndpoint(printer.endpoint)) return '';
  if (isKnownAgentTransport(printer.active_transport)) {
    return printer.active_transport;
  }
  const active = printerChannels(printer).find((ch) => ch.active);
  return active?.transport || transportFromEndpoint(printer.endpoint);
}

/** Whether Epson tape feed / feed-and-cut actions should be shown for `printer`. */
export function canTapeFeedPrinter(printer) {
  if (!printer || printer.adapter !== 'epson_labelworks') return false;
  const transport = activePrinterTransport(printer);
  return transport !== 'bt_classic' && transport !== 'ble';
}

/** Whether Epson persistent device settings should be shown for `printer`. */
export function canDeviceSettingsPrinter(printer, hasModelSettings) {
  if (!printer || !hasModelSettings) return false;
  const transport = activePrinterTransport(printer);
  return transport !== 'bt_classic' && transport !== 'ble';
}

/** Whether Brother QL2 device cancel action should be shown for `printer`. */
export function canCancelQl2Printer(printer) {
  if (!printer || printer.adapter !== 'brother_ql2') return false;
  if (!isAgentEndpoint(printer.endpoint)) return true;
  const tr = activePrinterTransport(printer);
  return tr === 'usb' || tr === 'bt_classic' || tr === 'wifi_direct';
}

/** Maps one transport channel to its original SVG icon name, visual state, and short hover tooltip. */
export function channelIconInfo(channel, totalChannels = 1) {
  const { iconName, label } = transportIconMeta(channel?.transport);
  if (!channel?.online) {
    return { iconName, state: 'offline', tipText: `${label} · 离线` };
  }
  if (totalChannels > 1) {
    return channel.active
      ? { iconName, state: 'active', tipText: `${label} · 使用中` }
      : { iconName, state: 'standby', tipText: `${label} · 备用` };
  }
  return { iconName, state: 'active', tipText: label };
}

/** Builds grouped rows for the per-agent device dialog so multi-channel printers render as one row. */
export function groupAgentDialogRows(agent) {
  const devices = Array.isArray(agent?.devices) ? agent.devices : [];
  const printers = Array.isArray(agent?.printers) ? agent.printers : [];
  const printerById = new Map(printers.map((p) => [p.id, p]));
  const rows = [];
  const seenPrinterIds = new Set();

  for (const dev of devices) {
    if (dev.printer_id) {
      if (seenPrinterIds.has(dev.printer_id)) continue;
      seenPrinterIds.add(dev.printer_id);
      const p = printerById.get(dev.printer_id);
      const groupDevs = devices.filter((d) => d.printer_id === dev.printer_id);
      const channels = p ? printerChannels(p) : groupDevs.map((d, idx) => ({
        transport: d.transport,
        device_key: d.device_key,
        online: Boolean(d.online),
        active: idx === 0,
      }));
      const online = channels.length ? channels.some((c) => c.online) : groupDevs.some((d) => d.online);
      const wifiDirectDev = groupDevs.find((d) => d.transport === 'wifi_direct') || null;
      rows.push({
        kind: 'registered',
        printer_id: dev.printer_id,
        name: p?.name || dev.printer_name || dev.model || dev.device_key,
        manufacturer: p?.manufacturer || dev.manufacturer || '',
        model: p?.model || dev.model || '',
        status: p?.status || '',
        online,
        channels,
        wifi_direct_device: wifiDirectDev,
      });
      continue;
    }
    const ch = isKnownAgentTransport(dev.transport)
      ? [{ transport: dev.transport, device_key: dev.device_key, online: Boolean(dev.online), active: Boolean(dev.online) }]
      : [];
    if (dev.editor_lite) {
      rows.push({ kind: 'editor_lite', dev, channels: ch });
    } else {
      rows.push({ kind: 'candidate', dev, channels: ch });
    }
  }

  for (const p of printers) {
    if (seenPrinterIds.has(p.id)) continue;
    rows.push({
      kind: 'detached',
      printer_id: p.id,
      name: p.name,
      manufacturer: p.manufacturer || '',
      model: p.model || '',
      endpoint: p.endpoint || '',
      status: p.status || 'offline',
      online: false,
      channels: printerChannels(p),
    });
  }
  return rows;
}

/**
 * Builds the one-click install commands for the current browser origin and issued pair code.
 * Commands whose corresponding install script is unavailable are returned as `null` so the UI hides them.
 */
export function buildInstallCommands(origin, pairCode, installers = {}) {
  const base = String(origin || '').replace(/\/+$/, '');
  const code = String(pairCode || '').trim();
  if (!base || !code) return { linux: null, windows: null };
  return {
    linux: installers?.linux
      ? `curl -fsSL ${base}/agent/install.sh | sudo sh -s -- --server ${base} --code ${code}`
      : null,
    windows: installers?.windows
      ? `powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((irm ${base}/agent/install.ps1))) -Server ${base} -Code ${code}"`
      : null,
  };
}

/** Formats reported OS + CPU architecture into a concise label. */
export function formatAgentOs(os, arch) {
  const osKey = String(os || '').toLowerCase();
  const osLabel = osKey === 'linux' ? 'Linux' : osKey === 'windows' ? 'Windows' : osKey === 'macos' || osKey === 'darwin' ? 'macOS' : (os || '未知');
  const archText = String(arch || '').trim();
  return archText ? `${osLabel} · ${archText}` : osLabel;
}

/** Counts reported devices that still need operator model confirmation or Editor Lite retry. */
export function pendingAgentDeviceCount(agent) {
  if (Number.isInteger(agent?.pending_device_count)) return agent.pending_device_count;
  const list = Array.isArray(agent?.devices) ? agent.devices : [];
  return list.filter((dev) => !dev.printer_id).length;
}

/**
 * Formats finite concurrency limits from `/api/agents` into compact chips (for example `蓝牙 1 / 1`).
 * Unlimited transports (such as default USB with `limit: null`) are omitted to keep the table concise.
 */
export function formatAgentCapacity(agent) {
  if (!agent?.online || !agent?.capacity) return [];
  const cap = agent.capacity;
  const transports = Array.isArray(cap.transports) ? cap.transports : [];
  const chips = [];
  for (const item of transports) {
    if (!item || !Number.isInteger(item.limit) || item.limit <= 0) continue;
    if (!isKnownAgentTransport(item.transport)) continue;
    const { label } = transportIconMeta(item.transport);
    const used = Number.isInteger(item.used) && item.used >= 0 ? item.used : 0;
    chips.push({
      transport: item.transport,
      label,
      used,
      limit: item.limit,
      full: used >= item.limit,
      text: `${label} ${used} / ${item.limit}`,
    });
  }
  if (
    Number.isInteger(cap.total_limit)
    && cap.total_limit > 0
    && Number.isInteger(cap.total_used)
    && cap.total_used >= cap.total_limit
  ) {
    chips.push({
      transport: 'total',
      label: '总并发',
      used: cap.total_used,
      limit: cap.total_limit,
      full: true,
      text: `总并发 ${cap.total_used} / ${cap.total_limit}`,
    });
  }
  return chips;
}
