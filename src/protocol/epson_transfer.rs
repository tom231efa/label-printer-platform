//! Conservative time-gated status sampling and shared Epson UDP/TCP session helpers.
use super::{
    COMPLETION_TIMEOUT, Completion, EncodedGroup, EncodedJob, EpsonOptions, EpsonStatus,
    IO_TIMEOUT, Session, observed_update, pre_start_from_status, same_media,
    status as epson_status,
};
use crate::protocol::device_state::PrintFailure;
use anyhow::{Context, Result, ensure};
use std::{future::Future, net::SocketAddr, time::Duration};
use tokio::{
    io::AsyncWriteExt,
    net::TcpStream,
    time::{Instant, sleep, sleep_until, timeout},
};

pub(super) const STEADY_SAMPLE: Duration = Duration::from_millis(500);
const START_SAMPLE: Duration = Duration::from_millis(100);
pub(super) const START_WINDOW: Duration = Duration::from_secs(1);
const MAX_UNCHECKED_BYTES: usize = 64 * 1024;

pub(super) trait TransferClock {
    fn now(&self) -> Instant;
    fn sleep_until(&self, deadline: Instant) -> impl Future<Output = ()>;
}

struct SystemClock;

impl TransferClock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    async fn sleep_until(&self, deadline: Instant) {
        sleep_until(deadline).await;
    }
}

pub(super) struct Cadence {
    pub(super) started: Instant,
    last_query: Option<Instant>,
    since_query: usize,
}
impl Cadence {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            started: now,
            last_query: None,
            since_query: 0,
        }
    }
    fn minimum(&self, motion: bool, now: Instant) -> Duration {
        if !motion
            && now.saturating_duration_since(self.started) < START_WINDOW
            && self
                .last_query
                .is_none_or(|last| last + START_SAMPLE < self.started + START_WINDOW)
        {
            START_SAMPLE
        } else {
            STEADY_SAMPLE
        }
    }
    fn after_write(&mut self, bytes: usize, final_chunk: bool, now: Instant) -> bool {
        self.since_query += bytes;
        self.last_query.is_none()
            || final_chunk
            || self.since_query >= MAX_UNCHECKED_BYTES
            || self
                .last_query
                .is_some_and(|last| now.saturating_duration_since(last) >= STEADY_SAMPLE)
    }
    pub(super) fn queried(&mut self, now: Instant) {
        self.last_query = Some(now);
        self.since_query = 0;
    }
    pub(super) async fn wait(&self, motion: bool, additional: Duration) {
        self.wait_with(&SystemClock, motion, additional).await;
    }
    pub(super) async fn wait_with(
        &self,
        clock: &impl TransferClock,
        motion: bool,
        additional: Duration,
    ) {
        if let Some(last) = self.last_query {
            clock
                .sleep_until(last + self.minimum(motion, clock.now()).max(additional))
                .await;
        }
    }
}

/// Opens a UDP 9100 session, checks the device identity (`CMD_GET_LW_INFO` = 5) against the
/// configured model, and reads the initial status (`CMD_GET_LW_STATUS` = 1).
pub(super) async fn open_verified_session(
    target: SocketAddr,
    model: &str,
    action: &str,
) -> Result<(Session, EpsonStatus)> {
    let session = Session::open(target).await?;
    let reported = session.name().await?;
    ensure!(reported == model, "设备型号与登记机型不符，未执行{action}");
    let status = session.status(model).await?;
    Ok((session, status))
}

/// Connects to the device's TCP 9100 data stream with the standard I/O timeout.
pub(super) async fn connect_tcp(target: SocketAddr) -> Result<TcpStream> {
    timeout(IO_TIMEOUT, TcpStream::connect(target))
        .await
        .context("连接设备超时")?
        .context("无法连接设备")
}

/// Reserves Epson ownership (UDP 2), runs `work`, and unconditionally releases ownership (UDP 3)
/// even when `work` fails. Any TCP stream opened inside `work` is dropped before UDP 3 is sent.
pub(super) async fn with_ownership<T, E, Fut>(
    session: &Session,
    busy_context: &'static str,
    release_context: &'static str,
    work: Fut,
) -> std::result::Result<T, E>
where
    E: From<anyhow::Error>,
    Fut: Future<Output = std::result::Result<T, E>>,
{
    session.ownership(2).await.context(busy_context)?;
    let result = work.await;
    let release = session.ownership(3).await.context(release_context);
    match (result, release) {
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(E::from(error)),
        (Ok(value), Ok(())) => Ok(value),
    }
}

/// Polls UDP 1 (`CMD_GET_LW_STATUS`) until the device reports idle (`ST == 0`) with no error or
/// warning. Used after ending a setting session (LW-Z5000 real-device check on 2026-11-29
/// observed immediate `ST == 0`).
pub(super) async fn wait_idle(
    session: &Session,
    model: &str,
    limit: Duration,
) -> Result<EpsonStatus> {
    let deadline = Instant::now() + limit;
    let mut delay = START_SAMPLE;
    loop {
        let status = session.status(model).await?;
        if epson_status::check_wait_idle(&status)? {
            return Ok(status);
        }
        ensure!(Instant::now() + delay < deadline, "等待设备就绪超时");
        sleep(delay).await;
        delay = (delay * 2).min(STEADY_SAMPLE);
    }
}

/// Sends port reset (UDP 0x101) and polls port status (UDP 0x100) until ready bit 0x10 is set.
pub(super) async fn reset_and_wait_port(session: &Session) -> Result<()> {
    session.query(0x101, 0).await.context("设备初始化失败")?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut delay = Duration::from_millis(200);
    loop {
        if session.query(0x100, 1).await?[0] & 0x10 != 0 {
            return Ok(());
        }
        ensure!(Instant::now() + delay < deadline, "设备未就绪");
        sleep(delay).await;
        delay = (delay * 2).min(Duration::from_secs(1));
    }
}

/// Initializes the device for one group and returns the page counter to count that group from.
pub(super) async fn initialize_group(
    session: &Session,
    width: u8,
    options: &EpsonOptions,
    media: &EpsonStatus,
) -> std::result::Result<u16, (anyhow::Error, Option<Box<EpsonStatus>>)> {
    reset_and_wait_port(session).await.map_err(|e| (e, None))?;
    let baseline = session.status(&media.model).await.map_err(|e| (e, None))?;
    if let Err(err) = same_media(media, &baseline) {
        return Err((err, Some(Box::new(baseline))));
    }
    if let Err(err) = baseline.validate_ready_with_options(width, options) {
        return Err((err, Some(Box::new(baseline))));
    }
    Ok(baseline.completed_pages)
}

async fn observe(
    session: &Session,
    options: &EpsonOptions,
    media: &EpsonStatus,
    completion: &mut Completion,
) -> std::result::Result<(bool, (u8, u16, u16)), (anyhow::Error, Option<Box<EpsonStatus>>)> {
    let status = session.status(&media.model).await.map_err(|e| (e, None))?;
    // Check explicit device error/warning before media drift so cover-open / fault labels win
    // when an error coincides with cartridge readout clearing.
    if let Err(err) = completion.observe(&status) {
        return Err((err, Some(Box::new(status))));
    }
    if let Err(err) = same_media(media, &status) {
        let label = if status.media_width_code == 0 {
            anyhow::anyhow!("未装标签带")
        } else {
            err
        };
        return Err((label, Some(Box::new(status))));
    }
    if let Err(err) = options.validate_media(&status) {
        return Err((err, Some(Box::new(status))));
    }
    // Re-check completion: `observe` already updated `completion` and returned its boolean.
    let done = completion.saw_motion
        && status.status == 0
        && status.completed_pages.saturating_sub(completion.origin) == completion.expected_pages;
    Ok((
        done,
        (status.status, status.completed_pages, status.printing_page),
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn send_group(
    session: &Session,
    tcp: &mut TcpStream,
    group: &EncodedGroup,
    options: &EpsonOptions,
    media: &EpsonStatus,
    baseline: u16,
    confirmed_before_group: usize,
    total_pages: usize,
) -> Result<()> {
    send_group_with_clock(
        &SystemClock,
        session,
        tcp,
        group,
        options,
        media,
        baseline,
        confirmed_before_group,
        total_pages,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn send_group_with_clock(
    clock: &impl TransferClock,
    session: &Session,
    tcp: &mut TcpStream,
    group: &EncodedGroup,
    options: &EpsonOptions,
    media: &EpsonStatus,
    baseline: u16,
    confirmed_before_group: usize,
    total_pages: usize,
) -> Result<()> {
    let mut completion = Completion::new(group.expected_pages, baseline);
    let mut cadence = Cadence::new(clock.now());
    let mut sent = 0;
    let mut previous = None;
    let group_transmitted = confirmed_before_group + usize::from(group.expected_pages);
    let uncertain = |message: String, completion: &Completion, observed: Option<&EpsonStatus>| {
        anyhow::Error::new(
            PrintFailure::uncertain(
                message,
                confirmed_before_group + completion.confirmed_pages(),
                total_pages,
            )
            .with_transmitted(group_transmitted)
            .with_observed(observed.and_then(observed_update)),
        )
    };
    for chunk in group.data.chunks(8192) {
        let write_result = timeout(Duration::from_secs(10), tcp.write_all(chunk))
            .await
            .map_err(|_| anyhow::anyhow!("发送打印数据超时"))
            .and_then(|res| res.context("发送打印数据失败"));
        if let Err(err) = write_result {
            return Err(uncertain(err.to_string(), &completion, None));
        }
        sent += chunk.len();
        let final_chunk = sent == group.data.len();
        if cadence.after_write(chunk.len(), final_chunk, clock.now()) {
            // A fast 64 KiB burst must wait at this same minimum-time gate before another UDP query.
            // First sample is prompt; only the first second without motion keeps the 100 ms window.
            cadence
                .wait_with(clock, completion.saw_motion, Duration::ZERO)
                .await;
            let (done, marker) = match observe(session, options, media, &mut completion).await {
                Ok(value) => value,
                Err((err, observed)) => {
                    return Err(uncertain(err.to_string(), &completion, observed.as_deref()));
                }
            };
            cadence.queried(clock.now());
            previous = Some(marker);
            if done && final_chunk {
                return Ok(());
            }
        }
    }
    let deadline = clock.now() + COMPLETION_TIMEOUT;
    let mut delay = STEADY_SAMPLE;
    loop {
        if clock.now() >= deadline {
            return Err(uncertain("未收到打印完成确认".into(), &completion, None));
        }
        let warmup = !completion.saw_motion
            && clock.now().saturating_duration_since(cadence.started) < START_WINDOW;
        cadence
            .wait_with(
                clock,
                completion.saw_motion,
                if warmup { Duration::ZERO } else { delay },
            )
            .await;
        let (done, marker) = match observe(session, options, media, &mut completion).await {
            Ok(value) => value,
            Err((err, observed)) => {
                return Err(uncertain(err.to_string(), &completion, observed.as_deref()));
            }
        };
        cadence.queried(clock.now());
        if done {
            return Ok(());
        }
        delay = if previous == Some(marker) {
            (delay * 2).min(Duration::from_secs(2))
        } else {
            STEADY_SAMPLE
        };
        previous = Some(marker);
    }
}

pub(super) async fn print_owned(
    session: &Session,
    encoded: &EncodedJob,
    tape_width_mm: u8,
    options: &EpsonOptions,
    expected_media: &EpsonStatus,
) -> Result<()> {
    let total_pages: usize = encoded
        .groups
        .iter()
        .map(|g| usize::from(g.expected_pages))
        .sum();
    session
        .ownership(4)
        .await
        .context("无法确认设备占用")
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), true)))?;
    let model = &expected_media.model;
    let media = session
        .status(model)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if let Err(err) = same_media(expected_media, &media) {
        return Err(pre_start_from_status(&media, err));
    }
    if let Err(err) = media.validate_ready_with_options(tape_width_mm, options) {
        return Err(pre_start_from_status(&media, err));
    }
    let mut tcp = connect_tcp(session.target)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let mut confirmed_before_group: usize = 0;
    for (index, group) in encoded.groups.iter().enumerate() {
        if index != 0 {
            // The previous group has positively completed; zero bytes of `group` have been sent.
            if let Err(err) = session.ownership(4).await.context("打印期间失去设备占用") {
                return Err(anyhow::Error::new(
                    PrintFailure::uncertain(err.to_string(), confirmed_before_group, total_pages)
                        .with_transmitted(confirmed_before_group),
                ));
            }
            let status = session.status(model).await.map_err(|e| {
                anyhow::Error::new(
                    PrintFailure::uncertain(e.to_string(), confirmed_before_group, total_pages)
                        .with_transmitted(confirmed_before_group),
                )
            })?;
            if let Err(err) = same_media(&media, &status) {
                let msg = if status.media_width_code == 0 {
                    "未装标签带".to_owned()
                } else {
                    err.to_string()
                };
                return Err(anyhow::Error::new(
                    PrintFailure::uncertain(msg, confirmed_before_group, total_pages)
                        .with_transmitted(confirmed_before_group)
                        .with_observed(observed_update(&status)),
                ));
            }
            if let Err(err) = status.validate_ready_with_options(tape_width_mm, options) {
                return Err(anyhow::Error::new(
                    PrintFailure::uncertain(err.to_string(), confirmed_before_group, total_pages)
                        .with_transmitted(confirmed_before_group)
                        .with_observed(observed_update(&status)),
                ));
            }
        }
        let baseline = match initialize_group(session, tape_width_mm, options, &media).await {
            Ok(baseline) => baseline,
            Err((err, observed)) => {
                if index == 0 {
                    let busy = observed
                        .as_deref()
                        .is_some_and(|s| epson_status::evaluate(s).recoverable_busy);
                    return Err(anyhow::Error::new(
                        PrintFailure::pre_start(err.to_string(), busy)
                            .with_observed(observed.as_deref().and_then(observed_update)),
                    ));
                }
                return Err(anyhow::Error::new(
                    PrintFailure::uncertain(err.to_string(), confirmed_before_group, total_pages)
                        .with_transmitted(confirmed_before_group)
                        .with_observed(observed.as_deref().and_then(observed_update)),
                ));
            }
        };
        send_group(
            session,
            &mut tcp,
            group,
            options,
            &media,
            baseline,
            confirmed_before_group,
            total_pages,
        )
        .await?;
        confirmed_before_group += usize::from(group.expected_pages);
    }
    Ok(())
}

#[cfg(test)]
#[path = "epson_transfer_tests.rs"]
mod tests;
