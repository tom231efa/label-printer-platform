//! Whitelist pre-filtering and model identification for paired Bluetooth Classic (SPP) printers.
//!
//! - Epson models are identified from paired name filters (`<MODEL>` / `<MODEL>@`) combined with
//!   the standard SPP UUID (`00001101-0000-1000-8000-00805F9B34FB`).
//! - Brother models are pre-filtered by documented name prefixes (`PT-`, `QL-`, `TD-`, `RJ-`,
//!   `Brother`) and require on-demand `ESC i S` 32-byte status confirmation to determine the
//!   authoritative `(series_code, model_code)`.

use crate::{
    bt::{BtClassicDeviceSummary, is_spp_uuid},
    identify::{is_brother_bt_adapter, refine_brother_fbpl_bt_by_model_str},
};
use lp_agent_proto::{
    AgentCatalog, CatalogModel, EpsonBtStatusProtocol, IdentificationConfidence, ReportedDevice,
    TransportKind,
};

const BROTHER_BT_NAME_PREFIXES: &[&str] = &["PT-", "QL-", "TD-", "RJ-", "TJ-", "BROTHER"];

/// Whitelisted (or Brother pre-filter candidate) Bluetooth Classic printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentifiedBtDevice {
    pub summary: BtClassicDeviceSummary,
    pub manufacturer: String,
    pub adapter: String,
    pub catalog_model: Option<CatalogModel>,
    pub confidence: IdentificationConfidence,
    pub online: bool,
    /// Whether RFCOMM connection should use low-security / insecure mode.
    pub insecure_rfcomm: bool,
}

impl IdentifiedBtDevice {
    pub fn to_reported_device(&self) -> ReportedDevice {
        ReportedDevice {
            device_key: self.summary.device_key.clone(),
            transport: TransportKind::BtClassic,
            online: self.online,
            vid: None,
            pid: None,
            ieee1284_mfg: None,
            ieee1284_mdl: None,
            serial: None,
            port_path: Some(self.summary.address.clone()),
            adapter_id: self.summary.adapter_id.clone(),
            location_warning: None,
            manufacturer: Some(self.manufacturer.clone()),
            model: self.catalog_model.as_ref().map(|m| m.model.clone()),
            adapter: Some(self.adapter.clone()),
            protocol_family: self
                .catalog_model
                .as_ref()
                .and_then(|m| m.protocol_family.clone()),
            editor_lite: false,
            identification_confidence: self.confidence,
            wifi_direct: None,
        }
    }

    /// Returns the Epson Bluetooth Classic in-band status protocol (`Q` vs `I`) for an identified
    /// Epson model.
    pub fn epson_status_protocol(&self) -> Option<EpsonBtStatusProtocol> {
        let bt = self.catalog_model.as_ref()?.bluetooth_classic.as_ref()?;
        if bt.status_command.eq_ignore_ascii_case("I") {
            Some(EpsonBtStatusProtocol::Gen2I)
        } else if bt.status_command.eq_ignore_ascii_case("Q") {
            Some(EpsonBtStatusProtocol::Gen1Q)
        } else {
            None
        }
    }
}

/// Pre-filter outcome for one paired Bluetooth Classic device before any RFCOMM I/O occurs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtPreFilterMatch {
    /// Confirmed Epson LabelWorks Bluetooth Classic model matched by SPP + catalog `name_filters`.
    EpsonConfirmed(IdentifiedBtDevice),
    /// Brother candidate matched by SPP + Brother name prefix; requires `ESC i S` confirmation.
    BrotherCandidate(IdentifiedBtDevice),
}

/// Checks whether a paired Bluetooth Classic device passes the immutable hardware boundary
/// (must be paired and provide the SPP `0x1101` service UUID).
pub fn passes_bt_classic_gate(summary: &BtClassicDeviceSummary) -> bool {
    summary.paired && (summary.has_spp || summary.uuids.iter().any(|u| is_spp_uuid(u)))
}

/// Reason why a paired Bluetooth Classic device was not recognized during pre-filtering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtPrefilterReject {
    NotPaired,
    MissingSppService,
    MissingName,
    NameNotWhitelisted(String),
}

impl std::fmt::Display for BtPrefilterReject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPaired => write!(f, "设备未配对"),
            Self::MissingSppService => write!(f, "未提供 SPP (0x1101) 串口服务"),
            Self::MissingName => write!(f, "缺少设备名称"),
            Self::NameNotWhitelisted(name) => write!(f, "设备名 {name} 未匹配白名单"),
        }
    }
}

/// Evaluates one paired Bluetooth Classic device against the whitelist catalog without opening
/// any RFCOMM socket, returning a diagnostic reason when rejected.
pub fn diagnose_bt_classic_device(
    catalog: &AgentCatalog,
    summary: &BtClassicDeviceSummary,
) -> Result<BtPreFilterMatch, BtPrefilterReject> {
    if !summary.paired {
        return Err(BtPrefilterReject::NotPaired);
    }
    if !(summary.has_spp || summary.uuids.iter().any(|u| is_spp_uuid(u))) {
        return Err(BtPrefilterReject::MissingSppService);
    }
    let Some(name) = summary.name.as_deref().map(str::trim) else {
        return Err(BtPrefilterReject::MissingName);
    };
    if name.is_empty() {
        return Err(BtPrefilterReject::MissingName);
    }

    // 1. Epson LabelWorks exact/prefix match against catalog `bluetooth_classic.name_filters`.
    // Reachability stays `false` until verified by OS active link (`summary.connected`) or an
    // on-demand read-only status check so paired-but-powered-off printers never flash online.
    if let Some(model) = match_epson_bt_model(catalog, name) {
        return Ok(BtPreFilterMatch::EpsonConfirmed(IdentifiedBtDevice {
            summary: summary.clone(),
            manufacturer: model.manufacturer.clone(),
            adapter: model.adapter.clone(),
            catalog_model: Some(model.clone()),
            confidence: IdentificationConfidence::Confirmed,
            online: summary.connected,
            insecure_rfcomm: model
                .bluetooth_classic
                .as_ref()
                .is_some_and(|bt| bt.insecure_rfcomm),
        }));
    }

    // 2. Brother prefix pre-filter (`PT-` / `QL-` / `TD-` / `RJ-` / `TJ-` / `Brother`).
    // FBPL Bluetooth Classic models match by documented model token so discovery probes them with
    // `<ESC>!S` + `~!T` instead of 32-byte `ESC i S`. All other Brother prefixes probe `ESC i S`
    // for authoritative `(series_code, model_code)` confirmation across PT / QL / QL2 / TD-RJ.
    let has_brother_bt = catalog
        .models
        .iter()
        .any(|m| is_brother_bt_adapter(&m.adapter) && m.bluetooth_classic.is_some());
    if has_brother_bt && is_brother_bt_name_prefix(name) {
        if let Some(fbpl_hint) = refine_brother_fbpl_bt_by_model_str(catalog, name) {
            return Ok(BtPreFilterMatch::BrotherCandidate(IdentifiedBtDevice {
                summary: summary.clone(),
                manufacturer: "Brother".into(),
                adapter: fbpl_hint.adapter,
                catalog_model: None,
                confidence: IdentificationConfidence::Candidate,
                online: true,
                insecure_rfcomm: false,
            }));
        }
        let insecure_rfcomm = infer_brother_insecure_rfcomm_from_name(catalog, name);
        return Ok(BtPreFilterMatch::BrotherCandidate(IdentifiedBtDevice {
            summary: summary.clone(),
            manufacturer: "Brother".into(),
            adapter: "brother_raster".into(),
            catalog_model: None,
            confidence: IdentificationConfidence::Candidate,
            online: true,
            insecure_rfcomm,
        }));
    }

    Err(BtPrefilterReject::NameNotWhitelisted(name.to_owned()))
}

/// Evaluates one paired Bluetooth Classic device against the whitelist catalog without opening
/// any RFCOMM socket.
///
/// Non-paired devices, non-SPP devices, and unrelated peripherals (headsets, phones, etc.) return
/// `None` and are never contacted.
pub fn prefilter_bt_classic_device(
    catalog: &AgentCatalog,
    summary: &BtClassicDeviceSummary,
) -> Option<BtPreFilterMatch> {
    diagnose_bt_classic_device(catalog, summary).ok()
}

fn match_epson_bt_model<'a>(catalog: &'a AgentCatalog, name: &str) -> Option<&'a CatalogModel> {
    catalog.models.iter().find(|entry| {
        if entry.adapter != "epson_labelworks" {
            return false;
        }
        let Some(bt) = &entry.bluetooth_classic else {
            return false;
        };
        if !is_spp_uuid(&bt.spp_uuid) {
            return false;
        }
        bt.name_filters
            .iter()
            .any(|filter| matches_epson_name_filter(name, filter))
    })
}

fn matches_epson_name_filter(device_name: &str, filter: &str) -> bool {
    let filter = filter.trim();
    if filter.is_empty() {
        return false;
    }
    let Some(head) = device_name.get(..filter.len()) else {
        return false;
    };
    if !head.eq_ignore_ascii_case(filter) {
        return false;
    }
    if filter.ends_with('@') {
        // `<MODEL>@` prefix matches `<MODEL>@<serial/suffix>`.
        return true;
    }
    // `<MODEL>` matches exact model name or `<MODEL>` followed by a delimiter (`@`, `_`, `-`, space).
    match device_name.as_bytes().get(filter.len()) {
        None => true,
        Some(b'@' | b' ' | b'_' | b'-') => true,
        Some(_) => false,
    }
}

fn is_brother_bt_name_prefix(name: &str) -> bool {
    BROTHER_BT_NAME_PREFIXES.iter().any(|prefix| {
        name.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

/// Checks whether a paired Brother Bluetooth name starts with a whitelisted model name whose
/// catalog rule requires `insecure_rfcomm` (e.g. `PT-P300BT_1234`, `PT-P710BT_9999`).
pub(crate) fn infer_brother_insecure_rfcomm_from_name(catalog: &AgentCatalog, name: &str) -> bool {
    let trimmed = name.trim();
    catalog.models.iter().any(|entry| {
        if !is_brother_bt_adapter(&entry.adapter) {
            return false;
        }
        let Some(bt) = &entry.bluetooth_classic else {
            return false;
        };
        if !bt.insecure_rfcomm {
            return false;
        }
        let Some(head) = trimmed.get(..entry.model.len()) else {
            return false;
        };
        if !head.eq_ignore_ascii_case(&entry.model) {
            return false;
        }
        matches!(
            trimmed.as_bytes().get(entry.model.len()),
            None | Some(b'_' | b'-' | b' ')
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bt::mock::MockBtDevice, catalog::load_embedded_catalog};

    #[test]
    fn filters_epson_and_brother_paired_spp_devices_and_rejects_others() {
        let catalog = load_embedded_catalog();

        // Epson `<MODEL>@<suffix>` and exact `<MODEL>` both confirm immediately.
        let c410 = MockBtDevice::epson_lw_c410(1);
        let m_c410 = prefilter_bt_classic_device(&catalog, &c410.summary).unwrap();
        match m_c410 {
            BtPreFilterMatch::EpsonConfirmed(dev) => {
                assert_eq!(dev.catalog_model.as_ref().unwrap().model, "LW-C410");
                assert_eq!(
                    dev.epson_status_protocol(),
                    Some(EpsonBtStatusProtocol::Gen1Q)
                );
                assert_eq!(dev.confidence, IdentificationConfidence::Confirmed);
                assert!(!dev.online);
            }
            _ => panic!("expected EpsonConfirmed for LW-C410"),
        }

        let mut connected_c410 = MockBtDevice::epson_lw_c410(11);
        connected_c410.summary.connected = true;
        match prefilter_bt_classic_device(&catalog, &connected_c410.summary).unwrap() {
            BtPreFilterMatch::EpsonConfirmed(dev) => assert!(dev.online),
            _ => panic!("expected EpsonConfirmed for connected LW-C410"),
        }

        let c610 = MockBtDevice::epson_lw_c610(2);
        match prefilter_bt_classic_device(&catalog, &c610.summary).unwrap() {
            BtPreFilterMatch::EpsonConfirmed(dev) => {
                assert_eq!(dev.catalog_model.as_ref().unwrap().model, "LW-C610");
                assert_eq!(
                    dev.epson_status_protocol(),
                    Some(EpsonBtStatusProtocol::Gen2I)
                );
            }
            _ => panic!("expected EpsonConfirmed for LW-C610"),
        }

        let lw600p = MockBtDevice::epson_lw_600p(3);
        assert!(matches!(
            prefilter_bt_classic_device(&catalog, &lw600p.summary),
            Some(BtPreFilterMatch::EpsonConfirmed(dev))
                if dev.catalog_model.as_ref().unwrap().model == "LW-600P"
        ));

        // Brother devices pass prefix pre-filter as Candidate with insecure_rfcomm hint.
        let p710 = MockBtDevice::brother_pt_p710bt(4);
        match prefilter_bt_classic_device(&catalog, &p710.summary).unwrap() {
            BtPreFilterMatch::BrotherCandidate(dev) => {
                assert!(dev.catalog_model.is_none());
                assert!(dev.insecure_rfcomm);
                assert_eq!(dev.confidence, IdentificationConfidence::Candidate);
            }
            _ => panic!("expected BrotherCandidate for PT-P710BT"),
        }

        let p910 = MockBtDevice::brother_pt_p910bt(5);
        match prefilter_bt_classic_device(&catalog, &p910.summary).unwrap() {
            BtPreFilterMatch::BrotherCandidate(dev) => {
                assert!(!dev.insecure_rfcomm);
            }
            _ => panic!("expected BrotherCandidate for PT-P910BT"),
        }

        // Non-printer, unpaired, or non-SPP devices are strictly rejected.
        let headset = MockBtDevice::non_printer_headset(6);
        assert!(prefilter_bt_classic_device(&catalog, &headset.summary).is_none());

        let mut unpaired = MockBtDevice::epson_lw_c410(7);
        unpaired.summary.paired = false;
        assert!(prefilter_bt_classic_device(&catalog, &unpaired.summary).is_none());

        let mut no_spp = MockBtDevice::brother_pt_p710bt(8);
        no_spp.summary.has_spp = false;
        no_spp.summary.uuids.clear();
        assert!(prefilter_bt_classic_device(&catalog, &no_spp.summary).is_none());

        // Non-matching Epson suffix (e.g. LW-600P2) is rejected.
        let fake_epson = MockBtDevice::new([0x02, 0, 0, 0, 0, 9], Some("LW-600P2"), true, true);
        assert!(prefilter_bt_classic_device(&catalog, &fake_epson.summary).is_none());
    }
}
