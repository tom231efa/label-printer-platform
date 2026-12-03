//! Active GATT client connection implementation for [`super::MockBleBackend`].

use super::{BROTHER_BLE_E1_READ, EPSON_DSPS_FLOW, MockBleEvent, MockBleProtocol, MockBleState};
use crate::ble::{
    BleCharacteristicInfo, BleError, BleFuture, BleGattConnection, BleGattNotification,
    DEFAULT_BLE_MTU, brother_gatt::BROTHER_E1_NO_DATA_STATUS, epson_dsps::DSPS_FLOW_ON,
    normalize_uuid, uuid_eq,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

pub(super) struct MockBleConnection {
    pub(super) state: Arc<Mutex<MockBleState>>,
    pub(super) device_key: String,
    pub(super) mtu: u16,
    pub(super) disconnected: bool,
}

impl Drop for MockBleConnection {
    fn drop(&mut self) {
        if !self.disconnected {
            let mut guard = self.state.lock().unwrap();
            guard.active_connections = guard.active_connections.saturating_sub(1);
            if let Some(dev) = guard.devices.get_mut(&self.device_key) {
                dev.summary.connected = false;
            }
        }
    }
}

impl BleGattConnection for MockBleConnection {
    fn mtu(&self) -> u16 {
        self.mtu
    }

    fn request_mtu(&mut self, desired: u16, _timeout: Duration) -> BleFuture<'_, u16> {
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            let dev = guard
                .devices
                .get_mut(&self.device_key)
                .ok_or(BleError::Detached)?;
            dev.events.push(MockBleEvent::RequestMtu(desired));
            if dev.fail_mtu_request {
                return Err(BleError::Io("MTU 协商被拒绝".into()));
            }
            let negotiated = desired.min(dev.max_mtu).max(DEFAULT_BLE_MTU);
            self.mtu = negotiated;
            Ok(negotiated)
        })
    }

    fn discover_characteristics(
        &mut self,
        service_uuid: &str,
        _timeout: Duration,
    ) -> BleFuture<'_, Vec<BleCharacteristicInfo>> {
        let svc = normalize_uuid(service_uuid);
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            let dev = guard
                .devices
                .get_mut(&self.device_key)
                .ok_or(BleError::Detached)?;
            dev.events.push(MockBleEvent::Discover(svc.clone()));
            dev.characteristics_for_service(&svc)
        })
    }

    fn enable_notify(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        _cccd_uuid: Option<&str>,
        _timeout: Duration,
    ) -> BleFuture<'_, ()> {
        let ch = normalize_uuid(char_uuid);
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            let dev = guard
                .devices
                .get_mut(&self.device_key)
                .ok_or(BleError::Detached)?;
            dev.events.push(MockBleEvent::EnableNotify(ch));
            Ok(())
        })
    }

    fn disable_notify(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        _cccd_uuid: Option<&str>,
        _timeout: Duration,
    ) -> BleFuture<'_, ()> {
        let ch = normalize_uuid(char_uuid);
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            if let Some(dev) = guard.devices.get_mut(&self.device_key) {
                dev.events.push(MockBleEvent::DisableNotify(ch));
            }
            Ok(())
        })
    }

    fn read_characteristic(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        _timeout: Duration,
    ) -> BleFuture<'_, Vec<u8>> {
        let ch = normalize_uuid(char_uuid);
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            let dev = guard
                .devices
                .get_mut(&self.device_key)
                .ok_or(BleError::Detached)?;
            dev.events.push(MockBleEvent::Read(ch.clone()));
            if dev.protocol == MockBleProtocol::BrotherGatt && uuid_eq(&ch, BROTHER_BLE_E1_READ) {
                if dev.brother_e1_no_data_count > 0 {
                    dev.brother_e1_no_data_count -= 1;
                    return Err(BleError::GattStatus(BROTHER_E1_NO_DATA_STATUS));
                }
                if let Some(reply) = dev
                    .scripted_replies
                    .pop_front()
                    .or_else(|| dev.fallback_reply.clone())
                {
                    return Ok(reply);
                }
                return Err(BleError::GattStatus(BROTHER_E1_NO_DATA_STATUS));
            }
            Ok(Vec::new())
        })
    }

    fn write_characteristic(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        data: &[u8],
        with_response: bool,
        _timeout: Duration,
    ) -> BleFuture<'_, ()> {
        let ch = char_uuid.to_owned();
        let payload = data.to_vec();
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            let dev = guard
                .devices
                .get_mut(&self.device_key)
                .ok_or(BleError::Detached)?;
            dev.handle_write(&ch, &payload, with_response)
        })
    }

    fn recv_notification(&mut self, timeout: Duration) -> BleFuture<'_, BleGattNotification> {
        Box::pin(async move {
            {
                let mut guard = self.state.lock().unwrap();
                let dev = guard
                    .devices
                    .get_mut(&self.device_key)
                    .ok_or(BleError::Detached)?;
                if let Some(notif) = dev.pending_notifications.pop_front() {
                    return Ok(notif);
                }
                if dev.epson_xoff_pending_xon && !timeout.is_zero() {
                    dev.epson_xoff_pending_xon = false;
                    return Ok(BleGattNotification {
                        characteristic_uuid: EPSON_DSPS_FLOW.to_owned(),
                        data: vec![DSPS_FLOW_ON],
                    });
                }
            }
            if !timeout.is_zero() {
                tokio::time::sleep(timeout.min(Duration::from_millis(15))).await;
            }
            Err(BleError::Timeout)
        })
    }

    fn disconnect(&mut self) -> BleFuture<'_, ()> {
        Box::pin(async move {
            if !self.disconnected {
                self.disconnected = true;
                let mut guard = self.state.lock().unwrap();
                guard.active_connections = guard.active_connections.saturating_sub(1);
                if let Some(dev) = guard.devices.get_mut(&self.device_key) {
                    dev.summary.connected = false;
                    dev.events.push(MockBleEvent::Disconnect);
                }
            }
            Ok(())
        })
    }
}
