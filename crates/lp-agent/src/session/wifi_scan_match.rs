//! Registered-device scan matching, first-time BSSID candidate tracking, and current-run live
//! verification enforcement for [`super::WifiDiscoveryState`].
//!
//! Ensures:
//! - Entries whose BSSID is ALREADY verified/bound update visibility normally ONLY when a scan
//!   observes that exact BSSID (never trusting a name-only `bssid == None` observation).
//! - Entries whose BSSID is still unbound (`bssid == None`) NEVER persist or bind a scanned BSSID
//!   on scan alone; observed BSSIDs are queued as unverified candidates until live connect +
//!   protocol probe confirms the printer's recorded identity anchors.
//! - Any name-only (`ap.bssid == None`) scan observation stays pending (`online = connected`,
//!   `Candidate`) until a matching live connection + protocol probe mints a
//!   [`LiveWifiVerificationProof`] in the CURRENT run.

use super::{LiveWifiVerificationProof, WifiDiscoveryState};
use crate::identify_wifi::IdentifiedWifiDevice;
use lp_agent_proto::{IdentificationConfidence, ScannedWifiAp, WifiSecurityKind};

/// Result of matching a scanned AP onto an existing registered/selected tracked device.
pub(crate) struct ScanMatchOutcome {
    pub(crate) matched_key: String,
}

fn normalize_bssid_hex(raw: &str) -> Option<String> {
    let hex: String = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (hex.len() == 12).then_some(hex)
}

pub(super) fn normalize_bssid_opt(raw: Option<&str>) -> Option<String> {
    raw.and_then(normalize_bssid_hex)
}

fn entry_normalized_bssid(device_key: &str, identified: &IdentifiedWifiDevice) -> Option<String> {
    identified
        .bssid
        .as_deref()
        .and_then(normalize_bssid_hex)
        .or_else(|| normalize_bssid_hex(device_key))
}

fn models_compatible(
    existing: &IdentifiedWifiDevice,
    diagnosed: Option<&IdentifiedWifiDevice>,
) -> bool {
    let Some(diag) = diagnosed else {
        return true;
    };
    let Some(existing_model) = existing.catalog_model.as_ref() else {
        return true;
    };
    if let Some(diag_model) = diag.catalog_model.as_ref() {
        return existing_model.model.eq_ignore_ascii_case(&diag_model.model);
    }
    if !diag.candidate_models.is_empty() {
        return diag
            .candidate_models
            .iter()
            .any(|m| m.model.eq_ignore_ascii_case(&existing_model.model))
            || (!existing.adapter.is_empty()
                && existing.adapter.eq_ignore_ascii_case(&diag.adapter));
    }
    true
}

impl WifiDiscoveryState {
    /// Clears transient scan-observed pending candidates prior to processing a fresh scan batch
    /// so only currently visible unverified observations remain queued.
    pub(crate) fn begin_scan_bssid_candidates(&mut self) {
        for entry in self.devices.values_mut() {
            entry.pending_bssid_candidates.clear();
            entry.pending_name_only_verification = false;
        }
    }

    /// Returns currently visible unverified candidate BSSIDs awaiting live verification.
    pub(crate) fn pending_bssid_candidates(&self, device_key: &str) -> Vec<String> {
        self.devices
            .get(device_key)
            .map(|e| e.pending_bssid_candidates.clone())
            .unwrap_or_default()
    }

    /// Returns `true` when `device_key` has a currently visible name-only (`bssid == None`) scan
    /// observation awaiting live verification in this run.
    pub(crate) fn has_pending_name_only_verification(&self, device_key: &str) -> bool {
        self.devices
            .get(device_key)
            .is_some_and(|e| e.pending_name_only_verification && !e.rejected_name_only_verification)
    }

    /// Returns `true` when `device_key` has at least one unverified candidate BSSID or name-only
    /// scan observation queued for background live verification.
    pub(crate) fn has_pending_live_verification(&self, device_key: &str) -> bool {
        self.devices.get(device_key).is_some_and(|e| {
            (e.identified.bssid.is_none() && !e.pending_bssid_candidates.is_empty())
                || (e.pending_name_only_verification && !e.rejected_name_only_verification)
        })
    }

    /// Returns `true` when `device_key` is currently gated on live verification in this run
    /// (either unbound BSSID verification or name-only scan verification).
    pub(crate) fn is_awaiting_live_verification(&self, device_key: &str) -> bool {
        self.devices
            .get(device_key)
            .is_some_and(|e| e.awaiting_live_verification)
    }

    /// Records an unforgeable [`LiveWifiVerificationProof`] minted after live connect + protocol
    /// probe + authoritative identity commit succeeds in the current run.
    pub(crate) fn record_live_verification(&mut self, proof: LiveWifiVerificationProof) {
        if let Some(entry) = self.devices.get_mut(proof.device_key()) {
            if entry.identified.bssid.is_none()
                && let Some(bssid) = proof.verified_bssid()
            {
                entry.identified.bssid = Some(bssid.to_owned());
            }
            entry.live_verified_ssid = Some(proof.ssid().to_owned());
            entry.awaiting_live_verification = false;
            entry.pending_name_only_verification = false;
            entry.rejected_name_only_verification = false;
            entry.pending_bssid_candidates.clear();
            entry.rejected_bssid_candidates.clear();
        }
    }

    /// Clears prior rejection flags when the user explicitly saves/updates credentials so a
    /// freshly updated password can be verified live (never granting live verification itself).
    pub(crate) fn note_credential_updated_without_live_verify(&mut self, device_key: &str) {
        if let Some(entry) = self.devices.get_mut(device_key) {
            entry.rejected_name_only_verification = false;
            entry.rejected_bssid_candidates.clear();
        }
    }

    /// Marks a scanned candidate BSSID as rejected by live identity-anchor verification so
    /// background auto-verification does not spin retrying the same impostor AP.
    pub(crate) fn mark_bssid_candidate_rejected(&mut self, device_key: &str, bssid: &str) {
        let Some(norm) = normalize_bssid_hex(bssid) else {
            return;
        };
        if let Some(entry) = self.devices.get_mut(device_key) {
            entry.rejected_bssid_candidates.insert(norm.clone());
            entry
                .pending_bssid_candidates
                .retain(|c| normalize_bssid_hex(c).as_deref() != Some(norm.as_str()));
            entry.live_verified_ssid = None;
        }
    }

    /// Marks a name-only (`bssid == None`) observation as rejected by live identity-anchor
    /// verification so background auto-verification does not spin on a known impostor AP.
    pub(crate) fn mark_name_only_verification_rejected(&mut self, device_key: &str) {
        if let Some(entry) = self.devices.get_mut(device_key) {
            entry.rejected_name_only_verification = true;
            entry.pending_name_only_verification = false;
            entry.awaiting_live_verification = true;
            entry.live_verified_ssid = None;
            entry.identified.confidence = IdentificationConfidence::Candidate;
        }
    }

    /// Marks `device_key` as unconfirmed (`Candidate`) in runtime memory after a live verification
    /// or probe detects an identity-anchor mismatch, without altering persisted stores.
    pub(crate) fn downgrade_to_unconfirmed(&mut self, device_key: &str) {
        if let Some(entry) = self.devices.get_mut(device_key) {
            entry.identified.confidence = IdentificationConfidence::Candidate;
            entry.live_verified_ssid = None;
        }
    }

    /// Matches a scanned AP against existing registered tracked devices BEFORE inserting a new
    /// entry, preferring selected entries over unselected ones:
    /// 1. If `diagnosed`'s exact `device_key` already exists and is unregistered, returns `None`
    ///    so `upsert_device` updates it (where name-only gating is also enforced). If it IS
    ///    registered, handles it directly here through the single scan-matching gate.
    /// 2. Matches by normalized BSSID when hardware/model identity does not conflict.
    /// 3. Otherwise matches by exact SSID when BSSID and model identity do not conflict.
    ///
    /// Never writes or binds a previously unknown BSSID from scan results alone, and never marks
    /// a name-only (`ap.bssid == None`) scan observation online or `Confirmed` until a matching
    /// live verification succeeds in the current run.
    pub(crate) fn match_and_update_registered_for_scan<F>(
        &mut self,
        ap: &ScannedWifiAp,
        diagnosed: Option<&IdentifiedWifiDevice>,
        is_selected: F,
    ) -> Option<ScanMatchOutcome>
    where
        F: Fn(&str) -> bool,
    {
        let exact_registered_key = diagnosed.and_then(|diag| {
            self.devices
                .get(&diag.device_key)
                .filter(|e| e.registered)
                .map(|_| diag.device_key.clone())
        });
        if exact_registered_key.is_none()
            && let Some(diag) = diagnosed
            && self.devices.contains_key(&diag.device_key)
        {
            return None;
        }

        let ap_bssid = ap.bssid.as_deref().and_then(normalize_bssid_hex);
        let ap_ssid = ap.ssid.as_str();
        let ap_ssid_non_blank = !ap_ssid.trim().is_empty();

        let pick_best = |mut candidates: Vec<String>| -> Option<String> {
            if candidates.is_empty() {
                return None;
            }
            candidates.sort_by(|a, b| is_selected(b).cmp(&is_selected(a)).then_with(|| a.cmp(b)));
            candidates.into_iter().next()
        };

        let matched_key = exact_registered_key
            .or_else(|| {
                let bssid_matches: Vec<String> = ap_bssid
                    .as_deref()
                    .map(|wanted| {
                        self.devices
                            .iter()
                            .filter_map(|(key, entry)| {
                                if !entry.registered
                                    || !models_compatible(&entry.identified, diagnosed)
                                {
                                    return None;
                                }
                                let entry_bssid = entry_normalized_bssid(key, &entry.identified);
                                (entry_bssid.as_deref() == Some(wanted)).then(|| key.clone())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                pick_best(bssid_matches)
            })
            .or_else(|| {
                if !ap_ssid_non_blank {
                    return None;
                }
                let ssid_matches: Vec<String> = self
                    .devices
                    .iter()
                    .filter_map(|(key, entry)| {
                        if !entry.registered
                            || entry.identified.ssid != ap_ssid
                            || !models_compatible(&entry.identified, diagnosed)
                        {
                            return None;
                        }
                        let entry_bssid = entry_normalized_bssid(key, &entry.identified);
                        let bssid_compatible = match (ap_bssid.as_deref(), entry_bssid.as_deref()) {
                            (Some(a), Some(b)) => a == b,
                            _ => true,
                        };
                        bssid_compatible.then(|| key.clone())
                    })
                    .collect();
                pick_best(ssid_matches)
            })?;

        if let Some(entry) = self.devices.get_mut(&matched_key) {
            entry.present_in_scan = true;
            entry.observed_offline_by_scan = false;
            if ap.signal_percent.is_some() {
                entry.identified.signal_percent = ap.signal_percent;
            }
            let entry_bssid = entry_normalized_bssid(&matched_key, &entry.identified);
            let live_verified_here = entry.live_verified_ssid.as_deref() == Some(ap_ssid);

            match (ap_bssid.as_deref(), entry_bssid.as_deref()) {
                // Exact BSSID match against an already-bound entry: trusted without re-verifying.
                (Some(got), Some(bound)) if got == bound => {
                    entry.awaiting_live_verification = false;
                    entry.pending_name_only_verification = false;
                    entry.pending_bssid_candidates.clear();
                }
                // Unbound entry seeing a BSSID in scan: queue candidate for live verification.
                (Some(_), None) => {
                    entry.awaiting_live_verification = true;
                    if let Some(ref bssid) = ap.bssid
                        && let Some(norm) = normalize_bssid_hex(bssid)
                        && !entry.rejected_bssid_candidates.contains(&norm)
                        && !entry
                            .pending_bssid_candidates
                            .iter()
                            .any(|c| normalize_bssid_hex(c).as_deref() == Some(norm.as_str()))
                    {
                        entry.pending_bssid_candidates.push(bssid.clone());
                        entry.pending_bssid_candidates.sort();
                    }
                }
                // Name-only scan observation (`ap.bssid == None`) — applies to BOTH unbound and
                // bound-BSSID entries: stay pending until live verified in the CURRENT run!
                (None, _) => {
                    if live_verified_here {
                        entry.awaiting_live_verification = false;
                        entry.pending_name_only_verification = false;
                    } else {
                        entry.awaiting_live_verification = true;
                        if !entry.rejected_name_only_verification {
                            entry.pending_name_only_verification = true;
                        }
                    }
                }
                // Mismatched BSSID should never match above; fail closed defensively.
                (Some(_), Some(_)) => {
                    entry.awaiting_live_verification = true;
                }
            }

            if ap.security != WifiSecurityKind::Unknown {
                entry.identified.security = ap.security;
            }
            if ap_ssid_non_blank && entry.identified.ssid != ap_ssid {
                entry.identified.ssid = ap_ssid.to_owned();
            }
        }

        Some(ScanMatchOutcome { matched_key })
    }
}
