//! Fallback stub for operating systems where Bluetooth Classic is out of scope (e.g. macOS).

use crate::{
    bt::{BtClassicBackend, BtClassicDeviceSummary, BtConnectOptions, BtFuture, BtResult},
    channel::{ByteChannel, ChannelError},
};

/// Stub backend that reports no Bluetooth Classic devices and rejects connections cleanly.
#[derive(Debug, Default)]
pub struct UnsupportedBtClassicBackend;

impl BtClassicBackend for UnsupportedBtClassicBackend {
    fn is_supported(&self) -> bool {
        false
    }

    fn enumerate_paired<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtClassicDeviceSummary>>> {
        Box::pin(async move { Ok(Vec::new()) })
    }

    fn connect<'a>(
        &'a self,
        _device_key: &'a str,
        _opts: BtConnectOptions,
    ) -> BtFuture<'a, BtResult<Box<dyn ByteChannel>>> {
        Box::pin(async move {
            Err(ChannelError::Unsupported("当前操作系统暂不支持经典蓝牙"))
        })
    }
}
