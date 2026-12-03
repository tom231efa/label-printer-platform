//! Strict before/after diff and hardware-identity matching for Brother Editor Lite mode switching.
//!
//! Switching a Brother printer out of USB Mass Storage (Editor Lite) mode causes it to disconnect
//! and re-enumerate as a USB Printer Class device with a different PID. To guarantee that another
//! coexisting Brother printer is never misidentified and added to the user's selected device list,
//! a post-switch candidate is accepted **only** when:
//! 1. It is newly present after the switch (not in the pre-switch Brother Printer Class set), AND
//! 2. The pre-switch device carried at least one hardware identity anchor (serial number, OS
//!    container ID, or physical USB port chain—excluding virtual drive-letter placeholders), AND
//! 3. Exactly one newly appeared Brother printer matches every available pre-switch anchor.

use crate::identify::UsbDeviceSummary;
use lp_agent_proto::{
    USB_CLASS_PRINTER, VENDOR_BROTHER, build_usb_device_key, serial_matches_loose,
};
use std::collections::HashSet;

/// Hardware identity anchors and pre-switch Brother printer set captured immediately before
/// writing `ptlite.prn`.
#[derive(Debug, Clone)]
pub struct EditorLiteSnapshot {
    pub source_key: String,
    pub serial: Option<String>,
    pub container_id: Option<String>,
    pub physical_port: Option<String>,
    pub existing_printer_keys: HashSet<String>,
}

/// Outcome of comparing post-switch USB enumeration against [`EditorLiteSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorLiteMatchResult {
    /// No newly appeared matching printer yet; keep polling until timeout.
    Pending,
    /// Uniquely correlated with the pre-switch device; safe to replace `source_key` in selection.
    Matched(String),
    /// Cannot prove unique identity (missing hardware anchors or multiple matching candidates).
    /// Must NOT add any new device to the selection store.
    Ambiguous(&'static str),
}

impl EditorLiteSnapshot {
    /// Captures the pre-switch anchors for `source_key` and every Brother Printer Class device
    /// already attached before the switch.
    pub fn capture(before_list: &[UsbDeviceSummary], source_key: &str) -> Option<Self> {
        let source = before_list.iter().find(|d| d.device_key == source_key)?;
        let existing_printer_keys = before_list
            .iter()
            .filter(|d| d.vid == VENDOR_BROTHER && d.interface_class == USB_CLASS_PRINTER)
            .map(|d| d.device_key.clone())
            .collect();
        Some(Self {
            source_key: source.device_key.clone(),
            serial: normalize_non_empty(source.serial.as_deref()),
            container_id: normalize_container_id(source.container_id.as_deref()),
            physical_port: source
                .port_path
                .as_deref()
                .and_then(normalize_physical_usb_port),
            existing_printer_keys,
        })
    }

    /// Returns `true` when at least one strong hardware anchor is available for correlation.
    pub fn has_strong_anchor(&self) -> bool {
        self.serial.is_some() || self.container_id.is_some() || self.physical_port.is_some()
    }
}

/// Normalizes a physical USB port path so Windows USB Mass Storage and USBPRINT child interfaces
/// on the same physical USB port compare equal, while filtering out drive-letter placeholders.
pub fn normalize_physical_usb_port(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("drive-") {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    if let Some(pos) = upper.find("#USBMI(") {
        let base = upper[..pos].trim_end_matches('#');
        return (!base.is_empty()).then(|| base.to_owned());
    }
    if upper.contains("PCIROOT(") || upper.contains("USBROOT(") {
        return Some(upper);
    }
    Some(trimmed.to_owned())
}

fn normalize_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn normalize_container_id(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim().trim_matches(['{', '}']).to_ascii_lowercase();
    if s.is_empty() || s == "00000000-0000-0000-0000-000000000000" {
        None
    } else {
        Some(s)
    }
}

/// Builds a hardware-anchored Windows Brother Editor Lite device key (`04f9-2000-...`) from USB
/// serial, normalized Windows container ID, or normalized physical USB port path.
///
/// Structural invariant: NEVER falls back to volatile Windows drive letters (`drive-f`). Returns
/// `None` when no hardware anchor exists so callers skip the volume instead of creating a
/// spoofable drive-letter identity.
pub fn build_windows_editor_lite_key(
    serial: Option<&str>,
    container_id: Option<&str>,
    physical_port: Option<&str>,
) -> Option<String> {
    if let Some(sn) = normalize_non_empty(serial) {
        let (key, used_fallback) = build_usb_device_key(VENDOR_BROTHER, 0x2000, Some(&sn), None);
        if !used_fallback {
            return Some(key);
        }
    }
    if let Some(cid) = normalize_container_id(container_id) {
        let (key, _) =
            build_usb_device_key(VENDOR_BROTHER, 0x2000, None, Some(&format!("cid-{cid}")));
        return Some(key);
    }
    if let Some(port) = physical_port.and_then(normalize_physical_usb_port) {
        let (key, _) = build_usb_device_key(VENDOR_BROTHER, 0x2000, None, Some(&port));
        return Some(key);
    }
    None
}

/// Evaluates `after` against `before` and returns a unique match only when the new Brother
/// printer is in the before/after diff AND uniquely correlated via serial, container ID, or
/// physical USB port path with ZERO contradicting hardware anchors.
pub fn match_switched_brother_printer(
    before: &EditorLiteSnapshot,
    after: &[UsbDeviceSummary],
) -> EditorLiteMatchResult {
    let newly_appeared: Vec<&UsbDeviceSummary> = after
        .iter()
        .filter(|d| {
            d.vid == VENDOR_BROTHER
                && d.interface_class == USB_CLASS_PRINTER
                && !before.existing_printer_keys.contains(&d.device_key)
        })
        .collect();

    if !before.has_strong_anchor() {
        let source_still_present = after.iter().any(|d| d.device_key == before.source_key);
        if !newly_appeared.is_empty() || !source_still_present {
            return EditorLiteMatchResult::Ambiguous(
                "缺少设备序列号、容器或物理端口信息，无法唯一确认切换后的设备",
            );
        }
        return EditorLiteMatchResult::Pending;
    }

    if newly_appeared.is_empty() {
        return EditorLiteMatchResult::Pending;
    }

    let mut matched: Vec<&UsbDeviceSummary> = Vec::new();
    for cand in newly_appeared {
        match evaluate_candidate_anchors(before, cand) {
            AnchorVerdict::Matched => matched.push(cand),
            AnchorVerdict::Contradicted => {
                return EditorLiteMatchResult::Ambiguous(
                    "新出现的 Brother 设备硬件锚点存在冲突，无法确认切换目标",
                );
            }
            AnchorVerdict::Unmatched => {}
        }
    }

    match matched.len() {
        0 => EditorLiteMatchResult::Pending,
        1 => EditorLiteMatchResult::Matched(matched[0].device_key.clone()),
        _ => EditorLiteMatchResult::Ambiguous("检测到多台同时匹配的新 Brother 设备，存在歧义"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnchorVerdict {
    Matched,
    Contradicted,
    Unmatched,
}

fn evaluate_candidate_anchors(
    before: &EditorLiteSnapshot,
    cand: &UsbDeviceSummary,
) -> AnchorVerdict {
    let sn_cmp = before
        .serial
        .as_deref()
        .zip(normalize_non_empty(cand.serial.as_deref()))
        .map(|(wanted, got)| serial_matches_loose(wanted, &got));
    let cid_cmp = before
        .container_id
        .as_deref()
        .zip(normalize_container_id(cand.container_id.as_deref()))
        .map(|(wanted, got)| wanted == got);
    let port_cmp = before
        .physical_port
        .as_deref()
        .zip(
            cand.port_path
                .as_deref()
                .and_then(normalize_physical_usb_port),
        )
        .map(|(wanted, got)| wanted == got);

    let checks = [sn_cmp, cid_cmp, port_cmp];
    let any_match = checks.contains(&Some(true));
    let any_conflict = checks.contains(&Some(false));

    if any_match && any_conflict {
        return AnchorVerdict::Contradicted;
    }
    if any_match {
        AnchorVerdict::Matched
    } else {
        AnchorVerdict::Unmatched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lp_agent_proto::USB_CLASS_MASS_STORAGE;
    use std::path::PathBuf;

    fn brother_printer(
        key: &str,
        serial: Option<&str>,
        container_id: Option<&str>,
        port_path: Option<&str>,
    ) -> UsbDeviceSummary {
        UsbDeviceSummary {
            device_key: key.into(),
            vid: VENDOR_BROTHER,
            pid: 0x2086,
            interface_class: USB_CLASS_PRINTER,
            interface_number: 0,
            serial: serial.map(str::to_owned),
            port_path: port_path.map(str::to_owned),
            container_id: container_id.map(str::to_owned),
            location_warning: None,
            manufacturer_string: Some("Brother".into()),
            product_string: Some("PT-P950NW".into()),
            ieee1284_id: Some("MFG:Brother;MDL:PT-P950NW;".into()),
            hardware_id: None,
            mount_path: None,
        }
    }

    fn brother_el_drive(
        key: &str,
        serial: Option<&str>,
        container_id: Option<&str>,
        port_path: Option<&str>,
    ) -> UsbDeviceSummary {
        UsbDeviceSummary {
            device_key: key.into(),
            vid: VENDOR_BROTHER,
            pid: 0x2000,
            interface_class: USB_CLASS_MASS_STORAGE,
            interface_number: 0,
            serial: serial.map(str::to_owned),
            port_path: port_path.map(str::to_owned),
            container_id: container_id.map(str::to_owned),
            location_warning: None,
            manufacturer_string: Some("Brother".into()),
            product_string: None,
            ieee1284_id: None,
            hardware_id: None,
            mount_path: Some(PathBuf::from(r"F:\")),
        }
    }

    #[test]
    fn b7_coexisting_two_brothers_matches_only_newly_appeared_same_container() {
        let existing_other = brother_printer(
            "04f9-2086-sn-OTHER1",
            Some("OTHER1"),
            Some("{11111111-1111-1111-1111-111111111111}"),
            Some("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(1)#USBMI(0)"),
        );
        let el_drive = brother_el_drive(
            "04f9-2000-path-drive-f",
            None,
            Some("{22222222-2222-2222-2222-222222222222}"),
            Some("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(2)"),
        );
        let before = vec![existing_other.clone(), el_drive];
        let snap = EditorLiteSnapshot::capture(&before, "04f9-2000-path-drive-f").unwrap();

        // Before the switched printer re-enumerates, the coexisting Brother MUST NOT be matched!
        assert_eq!(
            match_switched_brother_printer(&snap, std::slice::from_ref(&existing_other)),
            EditorLiteMatchResult::Pending
        );

        // Once the switched printer appears with matching ContainerId + port, match it uniquely.
        let switched_new = brother_printer(
            "04f9-2086-sn-SWITCHED2",
            Some("SWITCHED2"),
            Some("22222222-2222-2222-2222-222222222222"),
            Some("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(2)#USBMI(0)"),
        );
        assert_eq!(
            match_switched_brother_printer(&snap, &[existing_other, switched_new]),
            EditorLiteMatchResult::Matched("04f9-2086-sn-SWITCHED2".into())
        );
    }

    #[test]
    fn b7_missing_container_and_port_fails_closed_instead_of_guessing() {
        let existing_other = brother_printer("04f9-2086-sn-OTHER1", Some("OTHER1"), None, None);
        let el_drive = brother_el_drive("04f9-2000-path-drive-f", None, None, Some("drive-F"));
        let snap = EditorLiteSnapshot::capture(
            &[existing_other.clone(), el_drive],
            "04f9-2000-path-drive-f",
        )
        .unwrap();
        assert!(!snap.has_strong_anchor());

        let new_printer = brother_printer("04f9-2086-sn-NEW1", Some("NEW1"), None, None);
        assert!(matches!(
            match_switched_brother_printer(&snap, &[existing_other, new_printer]),
            EditorLiteMatchResult::Ambiguous(_)
        ));
    }

    #[test]
    fn b7_two_simultaneous_new_matching_printers_return_ambiguous() {
        let el_linux = brother_el_drive("04f9-2000-path-1-2", None, None, Some("1-2"));
        let snap = EditorLiteSnapshot::capture(&[el_linux], "04f9-2000-path-1-2").unwrap();

        let p1 = brother_printer("04f9-2086-sn-A", Some("A"), None, Some("1-2"));
        let p2 = brother_printer("04f9-2087-sn-B", Some("B"), None, Some("1-2"));
        assert!(matches!(
            match_switched_brother_printer(&snap, &[p1, p2]),
            EditorLiteMatchResult::Ambiguous(_)
        ));
    }

    #[test]
    fn b7_linux_port_match_ignores_existing_brother_on_different_port() {
        let other = brother_printer("04f9-2086-sn-OTHER", Some("OTHER"), None, Some("1-1"));
        let el = brother_el_drive("04f9-2000-path-1-3", None, None, Some("1-3"));
        let snap = EditorLiteSnapshot::capture(&[other.clone(), el], "04f9-2000-path-1-3").unwrap();

        // Wrong port newly plugged Brother is ignored (Pending, not matched).
        let stranger =
            brother_printer("04f9-2086-sn-STRANGER", Some("STRANGER"), None, Some("1-4"));
        assert_eq!(
            match_switched_brother_printer(&snap, &[other.clone(), stranger.clone()]),
            EditorLiteMatchResult::Pending
        );

        // Correct port newly appeared Brother is uniquely matched.
        let right = brother_printer("04f9-2086-sn-RIGHT", Some("RIGHT"), None, Some("1-3"));
        assert_eq!(
            match_switched_brother_printer(&snap, &[other, stranger, right]),
            EditorLiteMatchResult::Matched("04f9-2086-sn-RIGHT".into())
        );
    }

    #[test]
    fn b6_loose_serial_match_with_conflicting_container_or_port_returns_ambiguous() {
        let el = brother_el_drive(
            "04f9-2000-sn-00123",
            Some("00123"),
            Some("{aaaaaaaa-1111-2222-3333-444444444444}"),
            Some("1-2"),
        );
        let snap = EditorLiteSnapshot::capture(&[el], "04f9-2000-sn-00123").unwrap();

        // Loose serial matches ("123" == "00123"), but container_id differs -> MUST be Ambiguous!
        let conflicting_cid = brother_printer(
            "04f9-2086-sn-123",
            Some("123"),
            Some("{bbbbbbbb-1111-2222-3333-444444444444}"),
            Some("1-2"),
        );
        assert!(
            matches!(
                match_switched_brother_printer(&snap, &[conflicting_cid]),
                EditorLiteMatchResult::Ambiguous(_)
            ),
            "conflicting container_id must reject loose serial match as Ambiguous"
        );

        // Loose serial matches, container matches (or absent), but physical port differs -> Ambiguous!
        let conflicting_port = brother_printer(
            "04f9-2086-sn-123",
            Some("123"),
            Some("{aaaaaaaa-1111-2222-3333-444444444444}"),
            Some("1-9"),
        );
        assert!(
            matches!(
                match_switched_brother_printer(&snap, &[conflicting_port]),
                EditorLiteMatchResult::Ambiguous(_)
            ),
            "conflicting physical USB port must reject loose serial match as Ambiguous"
        );
    }

    #[test]
    fn b6_windows_editor_lite_key_uses_hardware_anchors_and_never_drive_letters() {
        assert_eq!(
            build_windows_editor_lite_key(Some("SN-123"), Some("{aaaa}"), Some("1-2")).as_deref(),
            Some("04f9-2000-sn-SN-123")
        );
        let cid_key = build_windows_editor_lite_key(
            None,
            Some("{AAAAAAAA-1111-2222-3333-444444444444}"),
            Some("drive-f"),
        )
        .unwrap();
        assert!(cid_key.starts_with("04f9-2000-path-cid-aaaaaaaa-"));
        assert!(!cid_key.contains("drive"));

        let port_key = build_windows_editor_lite_key(
            None,
            None,
            Some("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(3)"),
        )
        .unwrap();
        assert!(port_key.starts_with("04f9-2000-path-"));
        assert!(!port_key.contains("drive"));

        // Volatile drive letters and missing anchors MUST return None (never `04f9-2000-path-drive-f`).
        assert_eq!(
            build_windows_editor_lite_key(None, None, Some("drive-f")),
            None
        );
        assert_eq!(
            build_windows_editor_lite_key(
                None,
                Some("{00000000-0000-0000-0000-000000000000}"),
                None
            ),
            None
        );
        assert_eq!(build_windows_editor_lite_key(None, None, None), None);
    }
}
