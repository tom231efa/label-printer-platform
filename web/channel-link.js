// Manual USB + Bluetooth Classic channel linking UI and pure helpers (zero DOM side effects on import).
import { isAgentEndpoint, printerChannels } from './agent-helpers.js';
import { confirmBox, esc, icon, noticeSource, showMenu, tip } from './ui.js';

/** Normalizes valid link candidates attached to an agent printer API object. */
export function channelLinkCandidates(printer) {
  if (!printer || !isAgentEndpoint(printer.endpoint) || printer.channel_link_manual) return [];
  if (printerChannels(printer).length > 1) return [];
  const raw = Array.isArray(printer.channel_link_candidates) ? printer.channel_link_candidates : [];
  const out = [];
  const seen = new Set();
  for (const item of raw) {
    const id = typeof item?.id === 'string' ? item.id.trim() : '';
    if (!id || id === printer.id || seen.has(id)) continue;
    seen.add(id);
    out.push({
      id,
      name: typeof item?.name === 'string' && item.name.trim() ? item.name.trim() : id,
      transport: item?.transport === 'bt_classic' ? 'bt_classic' : 'usb',
    });
  }
  return out;
}

/**
 * Decides the channel-link icon button state for the device details panel:
 * - manually linked dual-channel printer -> unlink button ("取消关联")
 * - single-channel printer with >=1 candidate -> link button ("关联")
 * - auto-merged dual-channel or single-channel without candidates -> null (render nothing)
 */
export function channelLinkAction(printer) {
  if (!printer || !isAgentEndpoint(printer.endpoint)) return null;
  if (printer.channel_link_manual) {
    return { kind: 'unlink', iconName: 'channelUnlink', tipText: '取消关联', candidates: [] };
  }
  if (printerChannels(printer).length > 1) return null;
  const candidates = channelLinkCandidates(printer);
  if (!candidates.length) return null;
  return { kind: 'link', iconName: 'channelLink', tipText: '关联', candidates };
}

/** Renders the inline icon button next to channel icons, or an empty string when unavailable. */
export function channelLinkButtonHtml(printer, { busy = false } = {}) {
  const action = channelLinkAction(printer);
  if (!action) return '';
  return `<button type="button" class="channel-link-btn" data-channel-link="${esc(action.kind)}" data-id="${esc(printer.id)}"${tip(action.tipText)} aria-label="${esc(action.tipText)}"${busy ? ' disabled' : ''}>${icon(action.iconName)}</button>`;
}

/** Short confirmation copy (<= 20 chars, free of technical terms) for linking or unlinking. */
export function channelLinkConfirmCopy(kind) {
  if (kind === 'unlink') {
    return {
      title: '取消 USB 与蓝牙关联？',
      message: '蓝牙将恢复为独立设备',
      confirm: '取消关联',
      danger: true,
    };
  }
  return {
    title: '关联 USB 与蓝牙？',
    message: '合并为一台，保留 USB 设置',
    confirm: '关联',
    danger: false,
  };
}

/** Bounds failure messages to at most 20 characters for concise UI feedback. */
export function shortLinkError(error, fallback = '操作失败，请重试') {
  const msg = String(error?.message || error || '').trim();
  if (!msg || [...msg].length > 20) return fallback;
  return msg;
}

/** Mounts click/API orchestration for manual channel linking inside the Devices page. */
export function mountChannelLink({ api, toast, pageError, refresh, openPanel, onBusyChange = () => {} }) {
  const busyIds = new Set();

  function setBusy(id, active) {
    if (active) busyIds.add(id);
    else busyIds.delete(id);
    onBusyChange();
  }

  async function confirmAndLink(printer, candidate) {
    if (busyIds.has(printer.id) || busyIds.has(candidate.id)) return;
    if (!await confirmBox(channelLinkConfirmCopy('link'))) return;
    setBusy(printer.id, true);
    try {
      const res = await api(`/api/printers/${encodeURIComponent(printer.id)}/channel-link`, 'POST', {
        target_printer_id: candidate.id,
      });
      toast('已关联', { tone: 'success', source: noticeSource('channel-link', printer.id) });
      await refresh();
      if (res?.printer?.id) openPanel?.(res.printer.id);
    } catch (error) {
      pageError(shortLinkError(error, '关联失败，请重试'));
    } finally {
      setBusy(printer.id, false);
    }
  }

  async function confirmAndUnlink(printer) {
    if (busyIds.has(printer.id)) return;
    if (!await confirmBox(channelLinkConfirmCopy('unlink'))) return;
    setBusy(printer.id, true);
    try {
      await api(`/api/printers/${encodeURIComponent(printer.id)}/channel-link`, 'DELETE');
      toast('已取消关联', { tone: 'success', source: noticeSource('channel-link', printer.id) });
      await refresh();
    } catch (error) {
      pageError(shortLinkError(error, '取消关联失败，请重试'));
    } finally {
      setBusy(printer.id, false);
    }
  }

  function handleClick(button, printer) {
    const action = channelLinkAction(printer);
    if (!action) return;
    if (action.kind === 'unlink') {
      confirmAndUnlink(printer);
      return;
    }
    if (action.candidates.length === 1) {
      confirmAndLink(printer, action.candidates[0]);
      return;
    }
    showMenu(
      button,
      action.candidates.map((candidate) => ({
        label: candidate.name,
        icon: candidate.transport === 'bt_classic' ? 'bluetooth' : 'usb',
        run: () => confirmAndLink(printer, candidate),
      })),
    );
  }

  return {
    isBusy: (id) => busyIds.has(id),
    handleClick,
  };
}
