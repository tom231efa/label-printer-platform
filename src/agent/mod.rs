//! Local-agent platform subsystem: enrollment, WebSocket control channel, automatic device
//! registration, proxied probing/printing/maintenance, installer downloads, and remote uninstall.

pub mod api;
pub mod brother_ql2;
pub mod brother_vc500w;
pub mod catalog;
pub mod channel_links;
pub(crate) mod channel_links_merge;
pub mod channels;
pub mod concurrency;
pub mod hub;
pub mod pool_capacity;
pub mod rate_limit;
pub mod reconcile;
pub mod store;
pub mod transport;
pub mod wifi_api;
pub mod ws;

use crate::models::{Model, Profile};
use lp_agent_proto::TransportKind;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Default directory holding agent install scripts and prebuilt binaries (`LP_AGENT_DIST_DIR`).
pub const DEFAULT_AGENT_DIST_DIR: &str = "/opt/lp-agent";
/// Lifetime of a one-time enrollment pair code (10 minutes).
pub const PAIR_CODE_TTL_SECS: i64 = 10 * 60;
/// Lifetime of a one-time job payload download ticket (2 minutes).
pub const PAYLOAD_TICKET_TTL_SECS: i64 = 120;

/// Strict filename whitelist exposed under `GET /agent/download/{file}`.
pub const ALLOWED_DIST_FILES: &[&str] = &[
    "install.sh",
    "install.ps1",
    "lp-agent-linux-x86_64",
    "lp-agent-linux-aarch64",
    "lp-agent-windows-x86_64.exe",
    "SHA256SUMS",
    "LICENSE",
    "THIRD-PARTY-NOTICES.txt",
];

const BASE36_UPPER: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Availability of per-OS install scripts in the configured distribution directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct InstallerAvailability {
    pub linux: bool,
    pub windows: bool,
}

/// Computes a deterministic 4-character uppercase alphanumeric suffix from a stable device key.
pub fn device_short_code(device_key: &str) -> String {
    let digest = Sha256::digest(device_key.as_bytes());
    let mut n = u64::from_be_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    let mut out = [b'0'; 4];
    for slot in out.iter_mut().rev() {
        *slot = BASE36_UPPER[(n % 36) as usize];
        n /= 36;
    }
    String::from_utf8(out.to_vec()).expect("base36 ASCII")
}

/// Builds the default auto-registered printer display name: `<model>-<4-char code>`.
pub fn auto_printer_name(model: &str, device_key: &str) -> String {
    format!("{}-{}", model.trim(), device_short_code(device_key))
}

/// Whether `model` is currently supported for USB access through a local agent
/// (Brother PT, Epson LabelWorks, previous-gen and new-generation Brother QL, Brother TD / RJ,
/// Brother FBPL, and Brother VC-500W).
pub fn is_agent_usb_model(model: &Model) -> bool {
    match &model.profile {
        Profile::Brother(b) => b.connections.usb && b.agent_identifiers.usb.is_some(),
        Profile::BrotherQl2(ql2) => ql2.connections.usb && ql2.agent_identifiers.usb.is_some(),
        Profile::Epson(e) => e.connections.usb && e.agent_identifiers.usb.is_some(),
        Profile::BrotherQl(ql) => ql.connections.usb && ql.agent_identifiers.usb.is_some(),
        Profile::BrotherTdRj(tdrj) => tdrj.connections.usb,
        Profile::BrotherFbpl(fbpl) => fbpl.connections.usb,
        Profile::BrotherVc500w(vc) => vc.connections.usb && vc.agent_identifiers.usb.is_some(),
    }
}

/// Whether `model` is currently supported for Bluetooth Classic (SPP / RFCOMM) access through a
/// local agent (Brother PT / QL / QL2 / TD-RJ / FBPL and Epson LabelWorks with Classic BT).
pub fn is_agent_bt_classic_model(model: &Model) -> bool {
    match &model.profile {
        Profile::Brother(b) => {
            b.connections.bluetooth_classic && b.agent_identifiers.bluetooth_classic.is_some()
        }
        Profile::Epson(e) => {
            e.connections.bluetooth_classic && e.agent_identifiers.bluetooth_classic.is_some()
        }
        Profile::BrotherQl(ql) => {
            ql.connections.bluetooth_classic && ql.agent_identifiers.bluetooth_classic.is_some()
        }
        Profile::BrotherQl2(ql2) => {
            ql2.connections.bluetooth_classic && ql2.agent_identifiers.bluetooth_classic.is_some()
        }
        Profile::BrotherTdRj(tdrj) => {
            tdrj.connections.bluetooth_classic && tdrj.identifiers.bluetooth_classic.is_some()
        }
        Profile::BrotherFbpl(fbpl) => {
            fbpl.connections.bluetooth_classic && fbpl.identifiers.bluetooth_classic.is_some()
        }
        Profile::BrotherVc500w(_) => false,
    }
}

/// Whether `model` is currently supported for Bluetooth Low Energy (BLE GATT) access through a
/// local agent (Brother BLE-only PT models and Epson DSPS BLE models).
///
/// Dual-mode Brother models supporting both Bluetooth Classic and BLE stay on Bluetooth Classic
/// to match official software behavior.
pub fn is_agent_ble_model(model: &Model) -> bool {
    match &model.profile {
        Profile::Brother(b) => {
            b.connections.ble
                && !b.connections.bluetooth_classic
                && b.agent_identifiers.ble.is_some()
        }
        Profile::Epson(e) => e.connections.ble && e.agent_identifiers.ble.is_some(),
        Profile::BrotherQl(_)
        | Profile::BrotherQl2(_)
        | Profile::BrotherFbpl(_)
        | Profile::BrotherTdRj(_)
        | Profile::BrotherVc500w(_) => false,
    }
}

/// Whether `model` is currently supported for Wi-Fi Direct (SoftAP) access through a local agent.
pub fn wifi_direct_identifier(model: &Model) -> Option<crate::models::WifiDirectIdentifier> {
    match &model.profile {
        Profile::Brother(b) => b.agent_identifiers.wifi_direct,
        Profile::Epson(e) => e.agent_identifiers.wifi_direct,
        Profile::BrotherQl(ql) => ql.agent_identifiers.wifi_direct,
        Profile::BrotherQl2(ql2) => ql2.agent_identifiers.wifi_direct,
        Profile::BrotherTdRj(tdrj) => tdrj.identifiers.wifi_direct,
        Profile::BrotherFbpl(_) => None,
        Profile::BrotherVc500w(vc) => vc.agent_identifiers.wifi_direct,
    }
}

/// Whether `model` is currently supported for Wi-Fi Direct (SoftAP) access through a local agent.
pub fn is_agent_wifi_direct_model(model: &Model) -> bool {
    wifi_direct_identifier(model).is_some()
}

/// Whether `model` is supported through a local agent over the specified `transport`.
pub fn is_agent_model_for_transport(model: &Model, transport: TransportKind) -> bool {
    match transport {
        TransportKind::Usb => is_agent_usb_model(model),
        TransportKind::BtClassic => is_agent_bt_classic_model(model),
        TransportKind::Ble => is_agent_ble_model(model),
        TransportKind::WifiDirect => is_agent_wifi_direct_model(model),
    }
}

/// Whether `model` is supported through a local agent over at least one supported transport.
pub fn is_agent_supported_model(model: &Model) -> bool {
    is_agent_usb_model(model)
        || is_agent_bt_classic_model(model)
        || is_agent_ble_model(model)
        || is_agent_wifi_direct_model(model)
}

/// Constant-time comparison of two UTF-8 strings via SHA-256 digest folding.
pub fn constant_eq(a: &str, b: &str) -> bool {
    Sha256::digest(a.as_bytes())
        .iter()
        .zip(Sha256::digest(b.as_bytes()))
        .fold(0u8, |diff, (x, y)| diff | (x ^ y))
        == 0
}

/// Resolves the agent distribution directory from `LP_AGENT_DIST_DIR`, defaulting to `/opt/lp-agent`.
pub fn default_dist_dir() -> PathBuf {
    std::env::var("LP_AGENT_DIST_DIR")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_AGENT_DIST_DIR))
}

/// Maps a requested filename to an allowlisted static name and verifies that the regular file
/// exists inside `dist_dir` (preventing path traversal or symlink escape).
pub fn resolve_dist_file(dist_dir: &Path, requested: &str) -> Option<(PathBuf, &'static str)> {
    let allowed = ALLOWED_DIST_FILES
        .iter()
        .copied()
        .find(|&name| name == requested)?;
    let root = std::fs::canonicalize(dist_dir).ok()?;
    if !root.is_dir() {
        return None;
    }
    let candidate = root.join(allowed);
    let canonical = std::fs::canonicalize(&candidate).ok()?;
    if !canonical.starts_with(&root) || !canonical.is_file() {
        return None;
    }
    Some((canonical, allowed))
}

/// Reports which per-OS install scripts currently exist in `dist_dir`.
pub fn installer_availability(dist_dir: &Path) -> InstallerAvailability {
    InstallerAvailability {
        linux: resolve_dist_file(dist_dir, "install.sh").is_some(),
        windows: resolve_dist_file(dist_dir, "install.ps1").is_some(),
    }
}

/// Returns the HTTP `Content-Type` header for an allowlisted distribution filename.
pub fn dist_content_type(name: &str) -> &'static str {
    match name {
        "install.sh" => "text/x-shellscript; charset=utf-8",
        "install.ps1" | "SHA256SUMS" | "LICENSE" | "THIRD-PARTY-NOTICES.txt" => {
            "text/plain; charset=utf-8"
        }
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_printer_name_is_deterministic_and_distinct() {
        let a1 = auto_printer_name("LW-Z5000", "04b8-0705-sn-AAA001");
        let a2 = auto_printer_name("LW-Z5000", "04b8-0705-sn-AAA001");
        let b = auto_printer_name("LW-Z5000", "04b8-0705-sn-AAA002");
        assert_eq!(a1, a2);
        assert_ne!(a1, b);
        let suffix = a1.strip_prefix("LW-Z5000-").expect("model prefix");
        assert_eq!(suffix.len(), 4);
        assert!(
            suffix
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        );
    }

    #[test]
    fn agent_model_scope_matches_brother_pt_and_epson_usb_and_bt_classic() {
        let p950 = crate::models::find("brother_raster", "PT-P950NW").unwrap();
        let p700 = crate::models::find("brother_raster", "PT-P700").unwrap();
        let p710 = crate::models::find("brother_raster", "PT-P710BT").unwrap();
        let p300 = crate::models::find("brother_raster", "PT-P300BT").unwrap();
        let p320 = crate::models::find("brother_raster", "PT-P320BT").unwrap();
        let n25 = crate::models::find("brother_raster", "PT-N25BT").unwrap();
        let z5000 = crate::models::find("epson_labelworks", "LW-Z5000").unwrap();
        let lw600 = crate::models::find("epson_labelworks", "LW-600P").unwrap();
        let c410 = crate::models::find("epson_labelworks", "LW-C410").unwrap();
        let c610 = crate::models::find("epson_labelworks", "LW-C610").unwrap();
        let c630 = crate::models::find("epson_labelworks", "LW-C630").unwrap();
        let z730 = crate::models::find("epson_labelworks", "LW-Z730").unwrap();
        let c650 = crate::models::find("epson_labelworks", "LW-C650").unwrap();
        let ql = crate::models::find("brother_ql", "QL-820NWB").unwrap();
        let ql800 = crate::models::find("brother_ql", "QL-800").unwrap();
        let td2020 = crate::models::find("brother_tdrj", "TD-2020").unwrap();
        let rj4230 = crate::models::find("brother_tdrj", "RJ-4230B").unwrap();
        let fbpl = crate::models::find("brother_fbpl", "TD-4650TNWB").unwrap();
        let rj2035 = crate::models::find("brother_fbpl", "RJ-2035B").unwrap();

        assert!(is_agent_usb_model(p950) && !is_agent_bt_classic_model(p950));
        assert!(is_agent_usb_model(p700) && !is_agent_bt_classic_model(p700));
        assert!(is_agent_usb_model(p710) && is_agent_bt_classic_model(p710));
        assert!(!is_agent_usb_model(p300) && is_agent_bt_classic_model(p300));
        assert!(
            !is_agent_usb_model(p320)
                && !is_agent_bt_classic_model(p320)
                && is_agent_ble_model(p320)
        );
        assert!(
            !is_agent_usb_model(n25) && !is_agent_bt_classic_model(n25) && is_agent_ble_model(n25)
        );
        assert!(is_agent_supported_model(p320) && is_agent_supported_model(n25));

        assert!(is_agent_usb_model(z5000) && !is_agent_bt_classic_model(z5000));
        assert!(is_agent_usb_model(lw600) && is_agent_bt_classic_model(lw600));
        assert!(!is_agent_usb_model(c410) && is_agent_bt_classic_model(c410));
        assert!(!is_agent_usb_model(c610) && is_agent_bt_classic_model(c610));
        for ble_epson in [c630, z730, c650] {
            assert!(is_agent_usb_model(ble_epson), "{}", ble_epson.name);
            assert!(!is_agent_bt_classic_model(ble_epson), "{}", ble_epson.name);
            assert!(is_agent_ble_model(ble_epson), "{}", ble_epson.name);
            assert!(is_agent_model_for_transport(ble_epson, TransportKind::Ble));
        }

        for m in [ql, rj4230, fbpl, rj2035] {
            assert!(is_agent_usb_model(m), "{} should support USB agent", m.name);
            assert!(
                is_agent_bt_classic_model(m),
                "{} should support BT Classic agent",
                m.name
            );
            assert!(is_agent_supported_model(m));
        }
        for m in [ql800, td2020] {
            assert!(is_agent_usb_model(m), "{} should support USB agent", m.name);
            assert!(
                !is_agent_bt_classic_model(m),
                "{} has no BT Classic hardware",
                m.name
            );
        }
        let vc500w = crate::models::find("brother_vc500w", "VC-500W").unwrap();
        assert!(is_agent_usb_model(vc500w));
        assert!(!is_agent_bt_classic_model(vc500w));
        assert!(is_agent_supported_model(vc500w));

        assert!(!is_agent_model_for_transport(p710, TransportKind::Ble));
        assert!(is_agent_model_for_transport(ql, TransportKind::BtClassic));
        assert!(is_agent_model_for_transport(
            rj4230,
            TransportKind::BtClassic
        ));
        assert!(is_agent_model_for_transport(
            rj2035,
            TransportKind::BtClassic
        ));

        let all = crate::models::all();
        assert_eq!(
            all.iter()
                .filter(|m| m.adapter == "brother_ql" && is_agent_usb_model(m))
                .count(),
            12
        );
        assert_eq!(
            all.iter()
                .filter(|m| m.adapter == "brother_ql" && is_agent_bt_classic_model(m))
                .count(),
            3
        );
        assert_eq!(
            all.iter()
                .filter(|m| m.adapter == "brother_tdrj" && is_agent_usb_model(m))
                .count(),
            61
        );
        assert_eq!(
            all.iter()
                .filter(|m| m.adapter == "brother_tdrj" && is_agent_bt_classic_model(m))
                .count(),
            33
        );
        assert_eq!(
            all.iter()
                .filter(|m| m.adapter == "brother_fbpl" && is_agent_usb_model(m))
                .count(),
            25
        );
        assert_eq!(
            all.iter()
                .filter(|m| m.adapter == "brother_fbpl" && is_agent_bt_classic_model(m))
                .count(),
            8
        );

        for (name, has_bt) in [
            ("QL-2010", false),
            ("QL-2110", false),
            ("QL-2140NW", false),
            ("QL-2150NWB", true),
            ("QL-4110", false),
            ("QL-4150NWB", true),
        ] {
            let ql2 = crate::models::find("brother_ql2", name).unwrap();
            assert!(is_agent_usb_model(ql2), "{name} should support USB agent");
            assert_eq!(
                is_agent_bt_classic_model(ql2),
                has_bt,
                "{name} BT Classic parity mismatch"
            );
            assert!(!is_agent_model_for_transport(ql2, TransportKind::Ble));
        }

        let wifi_direct_models: Vec<&str> = all
            .iter()
            .filter(|m| is_agent_wifi_direct_model(m))
            .map(|m| m.name)
            .collect();
        assert_eq!(wifi_direct_models.len(), 45);
        assert!(is_agent_model_for_transport(
            p950,
            TransportKind::WifiDirect
        ));
        assert!(is_agent_model_for_transport(
            z5000,
            TransportKind::WifiDirect
        ));
        assert!(is_agent_model_for_transport(ql, TransportKind::WifiDirect));
        assert!(is_agent_model_for_transport(
            vc500w,
            TransportKind::WifiDirect
        ));
        assert!(!is_agent_model_for_transport(
            p700,
            TransportKind::WifiDirect
        ));
        assert!(!is_agent_model_for_transport(
            ql800,
            TransportKind::WifiDirect
        ));
        assert!(!is_agent_model_for_transport(
            fbpl,
            TransportKind::WifiDirect
        ));
        let ql710 = crate::models::find("brother_ql", "QL-710W").unwrap();
        let rj4040 = crate::models::find("brother_tdrj", "RJ-4040").unwrap();
        assert!(!is_agent_wifi_direct_model(ql710));
        assert!(!is_agent_wifi_direct_model(rj4040));
    }
}
