//! Epson LabelWorks tape feed and feed-and-cut device operation (`+` command).
//!
//! Sequence following official software behavior over UDP/TCP 9100:
//! 1. Read model (UDP 5) and pre-operation status (UDP 1), check ready + loaded media cut rules.
//! 2. Reserve ownership (UDP 2), confirm ownership (UDP 4), re-verify status & same media (UDP 1).
//! 3. Open TCP 9100, reset port and wait ready (UDP 0x101 + UDP 0x100).
//! 4. Re-check status before write (UDP 1).
//! 5. Write ONLY the 7-byte `+` command over TCP (`OPERATION_SEND` or `OPERATION_SEND_AND_CUT`).
//!    Tape feed does NOT send `JOB_PREFIX`
//!    (`1B 7B 03 40 40 7D 1B 7B 07 7B 00 00 53 54 22 7D`), job environment commands, or
//!    `PRINT_END` (`1B 7B 03 40 40 7D`).
//! 6. Poll status (UDP 1) until feed
//!    motion is observed (`ST` in `{1, 2, 4}`) and the device returns to idle (`ST == 0`) with
//!    `ER == 0`, `WA == 0`, `ER2 == 0`.
//! 7. Close TCP and release ownership (UDP 3). Following the platform's conservative rule in
//!    `print_pages_at`, no post-operation reset is sent on release.
use super::{
    EpsonStatus, Session, address,
    options::{MediaConstraints, SCISSORS_REASON},
    profile, same_media,
    transfer::{
        Cadence, START_WINDOW, STEADY_SAMPLE, connect_tcp, open_verified_session,
        reset_and_wait_port, with_ownership,
    },
};
use anyhow::{Context, Result, ensure};
use std::{fmt, net::SocketAddr, time::Duration};
use tokio::{
    io::AsyncWriteExt,
    time::{Instant, timeout},
};

/// Feed-only command ("传送标签带" / Feed): `1B 7B 04 2B 00 2B 7D`.
pub const OPERATION_SEND: &[u8; 7] = b"\x1b{\x04+\x00+}";
/// Feed-and-cut command ("传送裁切标签带" / Feed and Cut): `1B 7B 04 2B 01 2C 7D`.
pub const OPERATION_SEND_AND_CUT: &[u8; 7] = b"\x1b{\x04+\x01,}";

const FEED_COMPLETION_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct FeedOutcome {
    pub status: EpsonStatus,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum FeedError {
    /// Loaded media prohibits full cutting (`T8O & 0x20`, Ribbon/Iron, or Magnet).
    CutProhibited(String),
    /// Device busy, offline, ownership refused, model mismatch, or incomplete confirmation.
    Device(anyhow::Error),
}

impl fmt::Display for FeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CutProhibited(reason) => f.write_str(reason),
            Self::Device(error) => f.write_str(&crate::error::user_message(error)),
        }
    }
}

impl std::error::Error for FeedError {}

impl From<anyhow::Error> for FeedError {
    fn from(error: anyhow::Error) -> Self {
        Self::Device(error)
    }
}

fn validate_feed_status(
    status: &EpsonStatus,
    cut: bool,
) -> std::result::Result<Vec<String>, FeedError> {
    super::status::check_idle_for_feed(status).map_err(FeedError::Device)?;
    let constraints = MediaConstraints::from_status(status)?;
    if cut {
        if constraints.magnetic || status.media_type == 147 {
            return Err(FeedError::CutProhibited(
                "磁性带请进带后手工裁切".to_owned(),
            ));
        }
        if !constraints.full_cut_allowed {
            let reason = if constraints.manual_cut_only {
                SCISSORS_REASON.to_owned()
            } else {
                "该耗材请进带后手工裁切".to_owned()
            };
            return Err(FeedError::CutProhibited(reason));
        }
    }
    Ok(constraints.warnings)
}

async fn wait_feed_complete(session: &Session, media: &EpsonStatus) -> Result<EpsonStatus> {
    let mut saw_motion = false;
    let mut cadence = Cadence::new(Instant::now());
    let deadline = Instant::now() + FEED_COMPLETION_TIMEOUT;
    let mut delay = STEADY_SAMPLE;
    let mut previous = None;
    loop {
        ensure!(Instant::now() < deadline, "进带确认超时，请现场核对设备");
        let warmup = !saw_motion && cadence.started.elapsed() < START_WINDOW;
        cadence
            .wait(saw_motion, if warmup { Duration::ZERO } else { delay })
            .await;
        let status = session.status(&media.model).await?;
        cadence.queried(Instant::now());
        same_media(media, &status)?;
        // Official PrintCoreStatus: 1 = tape feeding, 2 = printing/active, 4 = tape feeding end.
        if matches!(status.status, 1 | 2 | 4) {
            saw_motion = true;
        }
        super::status::check_mid_operation(&status, saw_motion)
            .with_context(|| "进带时设备异常，请现场核对")?;
        if saw_motion && status.status == 0 {
            return Ok(status);
        }
        let marker = status.status;
        delay = if previous == Some(marker) {
            (delay * 2).min(Duration::from_secs(2))
        } else {
            STEADY_SAMPLE
        };
        previous = Some(marker);
    }
}

async fn feed_owned(
    session: &Session,
    initial: &EpsonStatus,
    cut: bool,
) -> std::result::Result<FeedOutcome, FeedError> {
    session.ownership(4).await.context("无法确认设备占用")?;
    let media = session.status(&initial.model).await?;
    same_media(initial, &media)?;
    let warnings = validate_feed_status(&media, cut)?;
    let mut tcp = connect_tcp(session.target).await?;
    reset_and_wait_port(session).await?;
    let before = session.status(&media.model).await?;
    same_media(&media, &before)?;
    validate_feed_status(&before, cut)?;
    let command: &[u8] = if cut {
        OPERATION_SEND_AND_CUT
    } else {
        OPERATION_SEND
    };
    timeout(Duration::from_secs(10), tcp.write_all(command))
        .await
        .context("发送进带指令超时，请现场核对")?
        .context("发送进带指令失败")?;
    let final_status = wait_feed_complete(session, &media).await?;
    Ok(FeedOutcome {
        status: final_status,
        warnings,
    })
}

/// Feeds (or feeds and cuts) tape on a configured Epson LabelWorks printer.
/// Caller must enforce the configured IP allowlist, hold `AppState::device_lock`, and verify
/// no print job is currently sending on this printer.
pub async fn tape_feed(
    endpoint: &str,
    model: &str,
    cut: bool,
) -> std::result::Result<FeedOutcome, FeedError> {
    tape_feed_at(address(endpoint)?, model, cut).await
}

pub(super) async fn tape_feed_at(
    target: SocketAddr,
    model: &str,
    cut: bool,
) -> std::result::Result<FeedOutcome, FeedError> {
    profile(model)?;
    let (session, initial) = open_verified_session(target, model, "进带").await?;
    validate_feed_status(&initial, cut)?;
    with_ownership(
        &session,
        "设备正被占用，无法进带",
        "释放设备占用失败",
        feed_owned(&session, &initial, cut),
    )
    .await
}

#[cfg(test)]
#[path = "epson_feed_tests.rs"]
mod tests;
