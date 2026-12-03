//! Transport-independent bidirectional byte channel shared by USB and Bluetooth Classic sessions.

use crate::usb::{UsbDeviceHandle, UsbError};
use lp_agent_proto::ErrorCode;
use std::{future::Future, pin::Pin, time::Duration};
use thiserror::Error;
use tokio::time::Instant;

/// Boxed future type for object-safe async byte channel operations.
pub type ChannelFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Result alias for [`ByteChannel`] operations.
pub type ChannelResult<T> = Result<T, ChannelError>;

/// Transport-independent I/O error shared by USB and Bluetooth Classic channels.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ChannelError {
    #[error("设备未找到")]
    NotFound,
    #[error("设备正被其他程序占用")]
    Busy,
    #[error("设备访问权限不足")]
    PermissionDenied,
    #[error("设备拒绝蓝牙连接或安全认证失败")]
    ConnectRefused,
    #[error("设备已断开或不可达")]
    Detached,
    #[error("设备通信超时")]
    Timeout,
    #[error("设备传输异常中断")]
    Stall,
    #[error("设备写入不完整")]
    ShortWrite { expected: usize, written: usize },
    #[error("当前传输不支持该操作：{0}")]
    Unsupported(&'static str),
    #[error("设备通信错误：{0}")]
    Io(String),
}

impl ChannelError {
    /// Maps a channel error to the canonical `agent-ws/v1` [`ErrorCode`].
    pub fn to_error_code(&self) -> ErrorCode {
        match self {
            Self::NotFound => ErrorCode::DeviceNotFound,
            Self::Busy => ErrorCode::DeviceBusyExternal,
            Self::Detached | Self::ConnectRefused => ErrorCode::DeviceDetached,
            Self::Timeout => ErrorCode::DeviceTimeout,
            Self::Unsupported(_) => ErrorCode::UnsupportedOperation,
            Self::PermissionDenied | Self::Stall | Self::ShortWrite { .. } | Self::Io(_) => {
                ErrorCode::DeviceIoError
            }
        }
    }
}

impl From<UsbError> for ChannelError {
    fn from(err: UsbError) -> Self {
        match err {
            UsbError::NotFound => Self::NotFound,
            UsbError::NotWhitelisted => Self::Unsupported("设备不在白名单内"),
            UsbError::Busy => Self::Busy,
            UsbError::PermissionDenied => Self::PermissionDenied,
            UsbError::Detached => Self::Detached,
            UsbError::Timeout => Self::Timeout,
            UsbError::Stall => Self::Stall,
            UsbError::ShortWrite { expected, written } => Self::ShortWrite { expected, written },
            UsbError::Unsupported(msg) => Self::Unsupported(msg),
            UsbError::Io(msg) => Self::Io(msg),
        }
    }
}

/// Minimal bidirectional byte stream interface implemented by USB Bulk handles and Bluetooth
/// Classic RFCOMM connections.
pub trait ByteChannel: Send {
    fn read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<Vec<u8>>>;

    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>>;

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>>;
}

/// Writes the complete byte slice to `channel` within an overall `timeout`, looping on valid
/// partial writes and failing on zero-byte short writes.
pub async fn write_all(
    channel: &mut dyn ByteChannel,
    data: &[u8],
    timeout: Duration,
) -> ChannelResult<()> {
    if data.is_empty() {
        return Ok(());
    }
    let deadline = Instant::now() + timeout;
    let mut written = 0usize;
    while written < data.len() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ChannelError::Timeout);
        };
        if remaining.is_zero() {
            return Err(ChannelError::Timeout);
        }
        let n = channel.write(&data[written..], remaining).await?;
        if n == 0 {
            return Err(ChannelError::ShortWrite {
                expected: data.len(),
                written,
            });
        }
        written += n;
    }
    Ok(())
}

/// Borrowed adapter exposing a [`UsbDeviceHandle`]'s Bulk-IN / Bulk-OUT endpoints as a
/// [`ByteChannel`]. Closing is left to the owning USB session caller.
pub struct UsbByteChannel<'a> {
    handle: &'a mut dyn UsbDeviceHandle,
}

impl<'a> UsbByteChannel<'a> {
    pub fn new(handle: &'a mut dyn UsbDeviceHandle) -> Self {
        Self { handle }
    }
}

impl ByteChannel for UsbByteChannel<'_> {
    fn read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<Vec<u8>>> {
        Box::pin(async move {
            self.handle
                .bulk_read(max_len, timeout)
                .await
                .map_err(ChannelError::from)
        })
    }

    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>> {
        Box::pin(async move {
            self.handle
                .bulk_write(data, timeout)
                .await
                .map_err(ChannelError::from)
        })
    }

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>> {
        Box::pin(async move { Ok(()) })
    }
}
