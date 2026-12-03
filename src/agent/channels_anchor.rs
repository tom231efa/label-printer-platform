//! SINGLE authoritative per-transport positive-evidence identity matcher for agent channels.
//!
//! Used by `channels::verify_channel_belongs_to_printer_now`, `channels::resolve_channel_with_link`,
//! `reconcile::bind_or_register_device`, and `reconcile_wifi::reconcile_verified_wifi_direct`.
//!
//! Missing required evidence is NEVER treated as a match.

use super::{ChannelKey, extract_usb_device_key_serial, is_editor_lite, reported_serial};
use crate::{
    agent::reconcile::{self, PrinterIdentityView},
    model::Printer,
};
use lp_agent_proto::{
    AgentEndpoint, IdentificationConfidence, ReportedDevice, TransportKind,
    build_wifi_direct_device_key, serial_matches_loose,
};

/// Extracts `(vid, pid)` from a standard USB `device_key` (`{vid:04x}-{pid:04x}-...`).
pub(crate) fn extract_usb_device_key_vid_pid(device_key: &str) -> Option<(u16, u16)> {
    let bytes = device_key.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[9] != b'-' {
        return None;
    }
    let vid = u16::from_str_radix(&device_key[..4], 16).ok()?;
    let pid = u16::from_str_radix(&device_key[5..9], 16).ok()?;
    Some((vid, pid))
}

fn normalize_12hex(raw: &str) -> Option<String> {
    let hex: String = raw
        .bytes()
        .filter(|b| b.is_ascii_hexdigit())
        .map(|b| (b as char).to_ascii_lowercase())
        .collect();
    (hex.len() == 12 && hex != "000000000000").then_some(hex)
}

fn extract_wifi_key_bssid(canon_key: &str) -> Option<String> {
    let stripped = canon_key.strip_prefix("wifi-").unwrap_or(canon_key);
    if stripped.len() == 12 && stripped.bytes().all(|b| b.is_ascii_hexdigit()) {
        normalize_12hex(stripped)
    } else {
        None
    }
}

/// Returns the bound hardware serial expected specifically on `bound_canon` for `printer`, if any.
///
/// - Checks per-channel `agent_printer_channels.channel_serial` first so a manually-linked
///   serial-less BT Classic channel keeps `None` even when its peer USB printer has a serial.
/// - For USB, also checks the embedded `-sn-` key component and `agent_printer_identities.serial`.
/// - For Wi-Fi Direct, also checks `agent_printer_identities.serial` (Wi-Fi Direct auto-merges
///   only when both sides report matching full serials).
/// - For primary BT Classic / BLE endpoints, also checks `agent_printer_identities.serial`.
fn expected_channel_serial(
    printer: &Printer,
    identity: Option<&PrinterIdentityView>,
    bound_canon: &ChannelKey,
) -> Option<String> {
    if let Some(id) = identity
        && let Some(ch) = id.channels.iter().find(|c| {
            ChannelKey::new(c.transport, c.device_key.clone()).canonical() == *bound_canon
        })
        && let Some(sn) = ch
            .channel_serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(sn.to_owned());
    }
    match bound_canon.transport {
        TransportKind::Usb => extract_usb_device_key_serial(&bound_canon.device_key)
            .map(str::to_owned)
            .or_else(|| reconcile::known_printer_serial(printer, identity)),
        TransportKind::WifiDirect => identity
            .and_then(|id| id.serial.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        TransportKind::BtClassic | TransportKind::Ble => {
            let is_primary = printer
                .config
                .endpoint
                .parse::<AgentEndpoint>()
                .ok()
                .is_some_and(|ep| ChannelKey::from_endpoint(&ep).canonical() == *bound_canon);
            if is_primary {
                identity
                    .and_then(|id| id.serial.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            } else {
                None
            }
        }
    }
}

/// SINGLE authoritative positive-evidence predicate verifying whether live reported device `dev`
/// positively matches `printer`'s bound identity anchors on `bound_key`.
///
/// Missing required evidence is NEVER treated as a match:
/// - **All transports**: canonical `(transport, device_key)` match, non-Editor-Lite, positive
///   `adapter == printer.config.adapter`, positive `model == printer.config.model` (missing
///   `model` is permitted ONLY for manually registered USB `Candidate` devices with matching
///   `adapter` and USB hardware anchors).
/// - **USB**: bound serial (when recorded on channel/key/identity) MUST be positively reported and
///   match (`serial_matches_loose`); when `bound_key` encodes `{vid:04x}-{pid:04x}-`, `dev.vid`
///   and `dev.pid` MUST positively match.
/// - **BtClassic**: bound channel/primary serial (when recorded) MUST be positively reported and
///   match; for serial-less BT Classic (e.g. manual link), requires positive 12-hex BT hardware
///   MAC match (`device_key` + consistent `port_path` MAC if present) and no serial conflict.
/// - **BLE**: bound channel/primary serial (when recorded) MUST be positively reported and match;
///   otherwise requires positive BLE hardware address / canonical `device_key` match (+ consistent
///   `port_path` MAC if both are 12-hex) and no serial conflict.
/// - **WifiDirect**: requires `wifi_direct` metadata with non-empty SSID, positive BSSID match
///   when `bound_key` encodes a 12-hex BSSID (or exact SSID-derived key match otherwise), AND
///   positive matching serial whenever a serial is bound.
pub(crate) fn verify_reported_device_matches_printer(
    printer: &Printer,
    identity: Option<&PrinterIdentityView>,
    bound_key: &ChannelKey,
    dev: &ReportedDevice,
) -> bool {
    if dev.transport != bound_key.transport || is_editor_lite(dev) {
        return false;
    }
    let bound_canon = bound_key.canonical();
    let dev_canon = ChannelKey::from_reported(dev).canonical();
    if bound_canon.device_key.is_empty() || dev_canon != bound_canon {
        return false;
    }

    let Some(adapter) = dev
        .adapter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    if adapter != printer.config.adapter {
        return false;
    }

    let reported_model = dev
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (dev.identification_confidence, reported_model) {
        (IdentificationConfidence::Confirmed, Some(m)) if m == printer.config.model => {}
        (IdentificationConfidence::Candidate, Some(m)) if m == printer.config.model => {}
        (IdentificationConfidence::Candidate, None) if dev.transport == TransportKind::Usb => {}
        _ => return false,
    }

    let mut has_positive_serial = false;
    if let Some(expected_sn) = expected_channel_serial(printer, identity, &bound_canon) {
        let Some(actual_sn) = reported_serial(dev) else {
            return false;
        };
        if !serial_matches_loose(&expected_sn, actual_sn) {
            return false;
        }
        has_positive_serial = true;
    } else if let (Some(printer_sn), Some(actual_sn)) = (
        reconcile::known_printer_serial(printer, identity),
        reported_serial(dev),
    ) && !serial_matches_loose(&printer_sn, actual_sn)
    {
        return false;
    }

    match dev.transport {
        TransportKind::Usb => {
            if let Some((key_vid, key_pid)) =
                extract_usb_device_key_vid_pid(&bound_canon.device_key)
            {
                if dev.vid.is_some_and(|v| v != key_vid) || dev.pid.is_some_and(|p| p != key_pid) {
                    return false;
                }
                // Serial-less USB devices require positive VID + PID match against the key.
                if !has_positive_serial && (dev.vid != Some(key_vid) || dev.pid != Some(key_pid)) {
                    return false;
                }
            }
            true
        }
        TransportKind::BtClassic => {
            let Some(key_mac) = normalize_12hex(&bound_canon.device_key) else {
                return false;
            };
            if let Some(pp) = dev
                .port_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && let Some(pp_mac) = normalize_12hex(pp)
                && pp_mac != key_mac
            {
                return false;
            }
            true
        }
        TransportKind::Ble => {
            if let Some(key_mac) = normalize_12hex(&bound_canon.device_key)
                && let Some(pp) = dev
                    .port_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                && let Some(pp_mac) = normalize_12hex(pp)
                && pp_mac != key_mac
            {
                return false;
            }
            true
        }
        TransportKind::WifiDirect => {
            let Some(wd) = dev.wifi_direct.as_ref() else {
                return false;
            };
            if wd.ssid.trim().is_empty() {
                return false;
            }
            if let Some(key_bssid) = extract_wifi_key_bssid(&bound_canon.device_key) {
                let Some(rep_bssid) = wd.bssid.as_deref().and_then(normalize_12hex) else {
                    return false;
                };
                if rep_bssid != key_bssid {
                    return false;
                }
            } else if let Some(derived) = build_wifi_direct_device_key(None, &wd.ssid)
                && ChannelKey::new(TransportKind::WifiDirect, derived).canonical() != bound_canon
            {
                return false;
            }
            true
        }
    }
}
