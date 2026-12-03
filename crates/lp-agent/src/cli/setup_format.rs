//! Terminal output formatting, control-character sanitization, and duplicate-row disambiguation
//! for `lp-agent setup`.

use crate::{
    cli::setup_io::SetupIo,
    selection::{SelectedDeviceEntry, SelectedDevicesStore},
};
use lp_agent_proto::{ReportedDevice, TransportKind};
use std::collections::HashMap;

/// Converts ASCII/Unicode control characters (`\x1b`, `\r`, `\n`, C0/C1) in external
/// device-supplied strings (SSID, Bluetooth name, USB serial/model) into visible escaped text
/// (`\u{1b}`, `\r`, `\n`, ...) before writing them to the operator's terminal so malicious
/// device names cannot inject ANSI escape sequences or forge terminal lines.
pub(super) fn sanitize_terminal_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() {
            for escaped in ch.escape_default() {
                out.push(escaped);
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

pub(super) fn print_device_list(
    recognized: &[ReportedDevice],
    unrecognized: &[ReportedDevice],
    offline_selected: &[SelectedDeviceEntry],
    prev_store: &SelectedDevicesStore,
    io: &mut dyn SetupIo,
) {
    // Count identical `(model, transport, short_id)` display labels so duplicate devices (such as
    // two printers with the same model + renamed SSID) receive a short key suffix.
    let mut label_counts: HashMap<(String, TransportKind, String), usize> = HashMap::new();
    for dev in recognized.iter().chain(unrecognized.iter()) {
        *label_counts
            .entry((device_model_label(dev), dev.transport, short_device_id(dev)))
            .or_insert(0) += 1;
    }
    for entry in offline_selected {
        *label_counts
            .entry((
                offline_model_label(entry),
                entry.transport,
                offline_short_id(entry),
            ))
            .or_insert(0) += 1;
    }

    let mut idx = 1usize;
    if !recognized.is_empty() {
        io.write_line("发现设备：");
        for dev in recognized {
            let dup = label_counts
                .get(&(device_model_label(dev), dev.transport, short_device_id(dev)))
                .copied()
                .unwrap_or(0)
                > 1;
            io.write_line(&format_device_row(idx, dev, prev_store, dup));
            idx += 1;
        }
    }
    if !unrecognized.is_empty() {
        io.write_line("未识别机型：");
        for dev in unrecognized {
            let dup = label_counts
                .get(&(device_model_label(dev), dev.transport, short_device_id(dev)))
                .copied()
                .unwrap_or(0)
                > 1;
            io.write_line(&format_device_row(idx, dev, prev_store, dup));
            idx += 1;
        }
    }
    if !offline_selected.is_empty() {
        io.write_line("离线已选：");
        for entry in offline_selected {
            let dup = label_counts
                .get(&(
                    offline_model_label(entry),
                    entry.transport,
                    offline_short_id(entry),
                ))
                .copied()
                .unwrap_or(0)
                > 1;
            io.write_line(&format_offline_entry_row(idx, entry, dup));
            idx += 1;
        }
    }
}

fn offline_model_label(entry: &SelectedDeviceEntry) -> String {
    entry
        .model
        .as_deref()
        .map(sanitize_terminal_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "已选设备".into())
}

fn offline_short_id(entry: &SelectedDeviceEntry) -> String {
    entry
        .label
        .as_deref()
        .map(sanitize_terminal_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| short_key_tail(&entry.device_key, 6))
}

fn format_offline_entry_row(
    index: usize,
    entry: &SelectedDeviceEntry,
    disambiguate: bool,
) -> String {
    let model = offline_model_label(entry);
    let transport = transport_label(entry.transport);
    let short_id = offline_short_id(entry);
    let suffix = if disambiguate {
        format!(" #{}", short_key_tail(&entry.device_key, 4))
    } else {
        String::new()
    };
    format!("  {index}. {model} · {transport} · {short_id}{suffix} · 离线（已选）")
}

fn short_key_tail(raw_key: &str, max_chars: usize) -> String {
    let key = sanitize_terminal_text(raw_key);
    let alnum: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let src = if alnum.is_empty() { &key } else { &alnum };
    let chars: Vec<char> = src.chars().collect();
    if chars.len() > max_chars {
        chars[chars.len() - max_chars..]
            .iter()
            .collect::<String>()
            .to_ascii_uppercase()
    } else {
        src.to_ascii_uppercase()
    }
}

fn device_model_label(dev: &ReportedDevice) -> String {
    match (
        dev.manufacturer
            .as_deref()
            .map(sanitize_terminal_text)
            .filter(|s| !s.is_empty()),
        dev.model
            .as_deref()
            .map(sanitize_terminal_text)
            .filter(|s| !s.is_empty()),
    ) {
        (Some(mfg), Some(m)) => format!("{mfg} {m}"),
        (None, Some(m)) => m,
        (Some(mfg), None) => format!("{mfg} 未识别"),
        (None, None) => "未识别机型".to_owned(),
    }
}

fn format_device_row(
    index: usize,
    dev: &ReportedDevice,
    prev_store: &SelectedDevicesStore,
    disambiguate: bool,
) -> String {
    let model = device_model_label(dev);
    let transport = transport_label(dev.transport);
    let short_id = short_device_id(dev);
    let suffix = if disambiguate {
        format!(" #{}", short_key_tail(&dev.device_key, 4))
    } else {
        String::new()
    };
    let mode_tag = if dev.editor_lite {
        " · 精简模式"
    } else {
        ""
    };
    let selected_tag = if prev_store.check_reported_device(dev).is_ok() {
        "（已选）"
    } else {
        ""
    };
    format!("  {index}. {model} · {transport} · {short_id}{suffix}{mode_tag}{selected_tag}")
}

fn transport_label(t: TransportKind) -> &'static str {
    match t {
        TransportKind::Usb => "USB",
        TransportKind::BtClassic => "经典蓝牙",
        TransportKind::Ble => "低功耗蓝牙",
        TransportKind::WifiDirect => "无线直连",
    }
}

pub(crate) fn short_device_id(dev: &ReportedDevice) -> String {
    if let Some(wd) = &dev.wifi_direct {
        let ssid = sanitize_terminal_text(&wd.ssid);
        if !ssid.is_empty() {
            return ssid;
        }
    }
    if let Some(sn) = dev
        .serial
        .as_deref()
        .map(sanitize_terminal_text)
        .filter(|s| !s.is_empty())
    {
        return format!("序列号 {sn}");
    }
    if let Some(port) = dev
        .port_path
        .as_deref()
        .map(sanitize_terminal_text)
        .filter(|s| !s.is_empty())
    {
        return match dev.transport {
            TransportKind::BtClassic | TransportKind::Ble => port,
            TransportKind::Usb | TransportKind::WifiDirect => format!("端口 {port}"),
        };
    }
    if let (Some(vid), Some(pid)) = (dev.vid, dev.pid) {
        return format!("{vid:04x}:{pid:04x}");
    }
    short_key_tail(&dev.device_key, 6)
}
