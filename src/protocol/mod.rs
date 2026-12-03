pub mod brother;
pub mod brother_fbpl;
pub mod brother_ql;
pub mod brother_ql2;
pub mod brother_tdrj;
pub mod brother_vc500w;
pub mod device_state;
pub mod epson;
pub mod ipp;
pub mod page_record;
pub mod printer_mib;
pub mod snmp;
pub mod web_status;

use anyhow::{Context, Result, bail};
use std::time::Duration;
use tokio::{io::AsyncWriteExt, net::TcpStream, time::timeout};

/// Validates a device margin in dots while reporting user-facing errors in millimetres and logging
/// the internal dot bounds.
pub(crate) fn check_margin_dots(margin: u16, min: u16, max: u16, dpi: u32) -> Result<()> {
    if (min..=max).contains(&margin) {
        return Ok(());
    }
    eprintln!("device margin out of range: margin_dots={margin}, allowed={min}..={max}, dpi={dpi}");
    if min == max {
        if min == 0 {
            bail!("设备边距须为 0");
        }
        let mm = f64::from(min) * 25.4 / f64::from(dpi.max(1));
        bail!("边距固定为 {mm:.1} mm");
    }
    let min_mm = f64::from(min) * 25.4 / f64::from(dpi.max(1));
    let max_mm = f64::from(max) * 25.4 / f64::from(dpi.max(1));
    bail!("边距须在 {min_mm:.1}–{max_mm:.1} mm");
}

pub async fn connect(endpoint: &str) -> Result<TcpStream> {
    let url = reqwest::Url::parse(endpoint).context("设备地址格式错误")?;
    let host = url
        .host_str()
        .context("设备地址缺少主机")?
        .trim_matches(['[', ']']);
    let port = url.port().context("设备地址缺少端口")?;
    timeout(Duration::from_secs(5), TcpStream::connect((host, port)))
        .await
        .context("连接设备超时")?
        .context("无法连接设备")
}

pub async fn raw_send(endpoint: &str, payload: &[u8]) -> Result<()> {
    let mut socket = connect(endpoint).await?;
    timeout(Duration::from_secs(30), async {
        socket.write_all(payload).await.context("发送数据失败")?;
        socket.shutdown().await.context("发送数据失败")
    })
    .await
    .context("发送超时，请现场核对输出")??;
    Ok(())
}
