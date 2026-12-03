//! Local printer agent library (USB & Bluetooth Classic transport, identification, device session,
//! platform client, CLI, rolling file logging, and cross-platform console output).

pub mod ble;
pub mod bt;
pub mod catalog;
pub mod channel;
pub mod cli;
pub mod client;
pub mod console;
pub mod crash;
pub mod identify;
pub mod identify_ble;
pub mod identify_bt;
pub mod identify_wifi;
pub mod licenses;
pub mod logging;
pub mod runtime_status;
pub mod selection;
pub mod service;
pub mod session;
pub mod state;
pub mod state_commit;
pub mod usb;
pub mod wifi;
