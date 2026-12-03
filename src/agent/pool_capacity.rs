//! Print-pool and multi-printer split/dynamic allocation awareness of agent concurrency caps.
//!
//! Prevents split/dynamic batches from splitting work across multiple printers that share a
//! single-concurrency agent scope (for example two Bluetooth printers on one single-radio agent),
//! while still allowing true parallelism across distinct adapters, USB + Bluetooth, or multiple
//! agents, and preferring non-`agent_busy` candidates for single-job pool dispatch.

use crate::{
    AppState,
    agent::{channel_links, channels},
    model::Printer,
    scheduling::PoolPlan,
};
use lp_agent_proto::{AgentCapabilities, TransportKind};
use std::collections::HashMap;

#[derive(Debug, Clone)]
struct PrinterConcurrencyMeta {
    agent_id: String,
    transport: TransportKind,
    adapter_id: Option<String>,
    agent_busy: bool,
}

/// Read-only runtime snapshot of online agent concurrency limits and current `agent_busy` flags
/// for a set of candidate printers.
#[derive(Debug, Clone, Default)]
pub struct PoolCapacitySnapshot {
    printers: HashMap<String, PrinterConcurrencyMeta>,
    agent_caps: HashMap<String, AgentCapabilities>,
}

impl PoolCapacitySnapshot {
    /// Captures runtime concurrency metadata for `printers` without touching hardware.
    pub fn capture(state: &AppState, printers: &[Printer]) -> Self {
        let manual_links = channel_links::list_all_manual_links(&state.store).unwrap_or_default();
        let identities =
            crate::agent::reconcile::list_all_printer_identities(&state.store).unwrap_or_default();
        let mut snap = Self::default();
        for printer in printers {
            if !printer.config.endpoint.starts_with("agent://") {
                continue;
            }
            let Ok(ch) = channels::resolve_channel_with_link(
                state,
                printer,
                manual_links.get(&printer.id),
                identities.get(&printer.id),
            ) else {
                continue;
            };
            let Some(caps) = state.agents.capabilities(&ch.agent_id) else {
                continue;
            };
            let agent_busy = state.agents.is_channel_agent_busy(
                &ch.agent_id,
                &printer.id,
                ch.transport,
                &ch.device_key,
                ch.adapter_id.as_deref(),
            );
            snap.agent_caps.entry(ch.agent_id.clone()).or_insert(caps);
            snap.printers.insert(
                printer.id.clone(),
                PrinterConcurrencyMeta {
                    agent_id: ch.agent_id,
                    transport: ch.transport,
                    adapter_id: ch.adapter_id,
                    agent_busy,
                },
            );
        }
        snap
    }

    /// Captures runtime concurrency metadata for all registered printers.
    pub fn capture_all(state: &AppState) -> Self {
        match state.store.printers() {
            Ok(printers) => Self::capture(state, &printers),
            Err(_) => Self::default(),
        }
    }

    /// Returns `true` when `printer_id` is currently projected as `agent_busy`.
    pub fn is_agent_busy(&self, printer_id: &str) -> bool {
        self.printers
            .get(printer_id)
            .is_some_and(|meta| meta.agent_busy)
    }

    /// Filters a ranked list of eligible devices so at most the truly parallelizable count per
    /// constrained `(agent_id, transport, adapter_id)` and per `agent_id` total cap is selected
    /// for static split or dynamic multi-copy distribution.
    pub fn filter_parallel_devices<T, F>(&self, devices: Vec<T>, id_of: F) -> Vec<T>
    where
        F: Fn(&T) -> &str,
    {
        if self.printers.is_empty() || devices.len() <= 1 {
            return devices;
        }
        let mut by_agent: HashMap<&str, u32> = HashMap::new();
        let mut by_transport: HashMap<(&str, TransportKind), u32> = HashMap::new();
        let mut by_adapter: HashMap<(&str, TransportKind, &str), u32> = HashMap::new();
        let mut kept = Vec::with_capacity(devices.len());

        for dev in devices {
            let pid = id_of(&dev);
            let Some(meta) = self.printers.get(pid) else {
                kept.push(dev);
                continue;
            };
            let Some(caps) = self.agent_caps.get(&meta.agent_id) else {
                kept.push(dev);
                continue;
            };
            let aid = meta.agent_id.as_str();
            if let Some(total_limit) = caps.total_max_concurrent
                && by_agent.get(aid).copied().unwrap_or(0) >= total_limit
            {
                continue;
            }
            let tcap = caps.transport(meta.transport);
            if let Some(tlimit) = tcap.and_then(|t| t.max_concurrent)
                && by_transport
                    .get(&(aid, meta.transport))
                    .copied()
                    .unwrap_or(0)
                    >= tlimit
            {
                continue;
            }
            let resolved_adapter = meta.adapter_id.as_deref().or_else(|| {
                let t = tcap?;
                (t.adapters.len() == 1).then(|| t.adapters[0].adapter_id.as_str())
            });
            if let Some(ad_id) = resolved_adapter
                && let Some(alimit) = tcap
                    .and_then(|t| t.adapter(ad_id))
                    .and_then(|a| a.max_concurrent)
                && by_adapter
                    .get(&(aid, meta.transport, ad_id))
                    .copied()
                    .unwrap_or(0)
                    >= alimit
            {
                continue;
            }

            *by_agent.entry(aid).or_insert(0) += 1;
            *by_transport.entry((aid, meta.transport)).or_insert(0) += 1;
            if let Some(ad_id) = resolved_adapter {
                *by_adapter.entry((aid, meta.transport, ad_id)).or_insert(0) += 1;
            }
            kept.push(dev);
        }
        kept
    }

    /// Computes how many printers in `printer_ids` can actually print in parallel.
    pub fn parallel_capacity_count(&self, printer_ids: &[String]) -> usize {
        self.filter_parallel_devices(printer_ids.iter().collect(), |id| id.as_str())
            .len()
    }

    /// Re-ranks eligible candidates in a single-job [`PoolPlan`] so idle/non-`agent_busy`
    /// printers are preferred over currently `agent_busy` printers when both are eligible.
    pub fn prefer_idle_agent_candidate(&self, plan: &mut PoolPlan) {
        if self.printers.is_empty() {
            return;
        }
        let mut eligible_indices: Vec<usize> = plan
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.eligible)
            .map(|(i, _)| i)
            .collect();
        if eligible_indices.len() <= 1 {
            return;
        }
        let any_busy = eligible_indices
            .iter()
            .any(|&i| self.is_agent_busy(&plan.candidates[i].printer_id));
        let any_free = eligible_indices
            .iter()
            .any(|&i| !self.is_agent_busy(&plan.candidates[i].printer_id));
        if !any_busy || !any_free {
            return;
        }
        eligible_indices.sort_by_key(|&i| {
            let c = &plan.candidates[i];
            (
                u8::from(self.is_agent_busy(&c.printer_id)),
                c.rank.unwrap_or(usize::MAX),
            )
        });
        for (new_rank, &idx) in eligible_indices.iter().enumerate() {
            plan.candidates[idx].rank = Some(new_rank + 1);
        }
        if let Some(&best_idx) = eligible_indices.first() {
            let best = &plan.candidates[best_idx];
            if plan.selected_printer_id.as_deref() != Some(best.printer_id.as_str()) {
                plan.selected_printer_id = Some(best.printer_id.clone());
                plan.reason = format!("已避开代理繁忙设备，分配至 {}", best.name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lp_agent_proto::{AdapterCapability, TransportCapability};

    fn make_caps(bt_adapters: &[&str], total: Option<u32>) -> AgentCapabilities {
        let bt_cap = if bt_adapters.is_empty() {
            None
        } else {
            Some(TransportCapability {
                transport: TransportKind::BtClassic,
                max_concurrent: Some(bt_adapters.len() as u32),
                adapters: bt_adapters
                    .iter()
                    .map(|id| AdapterCapability {
                        adapter_id: (*id).to_owned(),
                        max_concurrent: Some(1),
                    })
                    .collect(),
            })
        };
        let mut transports = vec![TransportCapability {
            transport: TransportKind::Usb,
            max_concurrent: None,
            adapters: Vec::new(),
        }];
        if let Some(bt) = bt_cap {
            transports.push(bt);
        }
        AgentCapabilities {
            total_max_concurrent: total,
            transports,
            wifi_direct_status: None,
        }
    }

    #[test]
    fn filters_split_devices_by_shared_bt_adapter_vs_multi_adapter_and_usb() {
        let mut snap = PoolCapacitySnapshot::default();
        snap.agent_caps
            .insert("ag1".into(), make_caps(&["hci0"], Some(8)));
        snap.printers.insert(
            "bt1".into(),
            PrinterConcurrencyMeta {
                agent_id: "ag1".into(),
                transport: TransportKind::BtClassic,
                adapter_id: Some("hci0".into()),
                agent_busy: false,
            },
        );
        snap.printers.insert(
            "bt2".into(),
            PrinterConcurrencyMeta {
                agent_id: "ag1".into(),
                transport: TransportKind::BtClassic,
                adapter_id: Some("hci0".into()),
                agent_busy: false,
            },
        );
        snap.printers.insert(
            "usb1".into(),
            PrinterConcurrencyMeta {
                agent_id: "ag1".into(),
                transport: TransportKind::Usb,
                adapter_id: None,
                agent_busy: false,
            },
        );

        // Two BT printers on single adapter collapse to 1.
        let kept_bt = snap.filter_parallel_devices(vec!["bt1", "bt2"], |s| s);
        assert_eq!(kept_bt, vec!["bt1"]);

        // BT + USB on same agent remain 2 parallel executors.
        let kept_mixed = snap.filter_parallel_devices(vec!["bt1", "bt2", "usb1"], |s| s);
        assert_eq!(kept_mixed, vec!["bt1", "usb1"]);

        // Two BT adapters allow both BT printers in parallel.
        snap.agent_caps
            .insert("ag1".into(), make_caps(&["hci0", "hci1"], Some(8)));
        snap.printers.get_mut("bt2").unwrap().adapter_id = Some("hci1".into());
        let kept_dual = snap.filter_parallel_devices(vec!["bt1", "bt2"], |s| s);
        assert_eq!(kept_dual, vec!["bt1", "bt2"]);
    }

    #[test]
    fn filters_split_devices_by_wifi_direct_nic_count() {
        let mut snap = PoolCapacitySnapshot::default();
        let caps_one = AgentCapabilities {
            total_max_concurrent: Some(8),
            transports: vec![
                TransportCapability {
                    transport: TransportKind::Usb,
                    max_concurrent: None,
                    adapters: Vec::new(),
                },
                TransportCapability {
                    transport: TransportKind::WifiDirect,
                    max_concurrent: Some(1),
                    adapters: vec![AdapterCapability {
                        adapter_id: "wifi:wlan1".into(),
                        max_concurrent: Some(1),
                    }],
                },
            ],
            wifi_direct_status: Some(lp_agent_proto::WifiDirectHostStatus::Ready),
        };
        snap.agent_caps.insert("ag1".into(), caps_one);
        for (id, adapter_id) in [("wd1", Some("wifi:wlan1")), ("wd2", Some("wifi:wlan1"))] {
            snap.printers.insert(
                id.into(),
                PrinterConcurrencyMeta {
                    agent_id: "ag1".into(),
                    transport: TransportKind::WifiDirect,
                    adapter_id: adapter_id.map(str::to_owned),
                    agent_busy: false,
                },
            );
        }
        snap.printers.insert(
            "usb1".into(),
            PrinterConcurrencyMeta {
                agent_id: "ag1".into(),
                transport: TransportKind::Usb,
                adapter_id: None,
                agent_busy: false,
            },
        );
        assert_eq!(
            snap.filter_parallel_devices(vec!["wd1", "wd2"], |s| s),
            vec!["wd1"]
        );
        assert_eq!(
            snap.filter_parallel_devices(vec!["wd1", "wd2", "usb1"], |s| s),
            vec!["wd1", "usb1"]
        );

        // Two secondary Wi-Fi NICs allow 2 Wi-Fi Direct printers concurrently.
        let caps_two = AgentCapabilities {
            total_max_concurrent: Some(8),
            transports: vec![TransportCapability {
                transport: TransportKind::WifiDirect,
                max_concurrent: Some(2),
                adapters: vec![
                    AdapterCapability {
                        adapter_id: "wifi:wlan1".into(),
                        max_concurrent: Some(1),
                    },
                    AdapterCapability {
                        adapter_id: "wifi:wlan2".into(),
                        max_concurrent: Some(1),
                    },
                ],
            }],
            wifi_direct_status: Some(lp_agent_proto::WifiDirectHostStatus::Ready),
        };
        snap.agent_caps.insert("ag1".into(), caps_two);
        snap.printers.get_mut("wd1").unwrap().adapter_id = None;
        snap.printers.get_mut("wd2").unwrap().adapter_id = None;
        assert_eq!(
            snap.filter_parallel_devices(vec!["wd1", "wd2"], |s| s),
            vec!["wd1", "wd2"]
        );
    }
}
