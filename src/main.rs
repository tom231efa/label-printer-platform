use label_printer_platform::{AppState, api, config::Config, worker};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::load()?;
    let trusted_proxies = Config::load_trusted_proxies()?;
    let state = AppState::new(config)?;
    state.sessions.set_trusted_proxies(trusted_proxies);
    let listener = tokio::net::TcpListener::bind(&state.config.listen).await?;
    println!(
        "标签打印机控制平台已启动：http://{}",
        listener.local_addr()?
    );
    println!("支持局域网直连与代理接入；任务只有在设备或人工明确确认后才标记完成。");
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let jobs = tokio::spawn(worker::run(state.clone(), stop_rx));
    axum::serve(
        listener,
        api::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        let _ = stop_tx.send(true);
    })
    .await?;
    // Bound shutdown: a killed in-flight submission is marked needs_review on restart.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(135), jobs).await;
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        if let Ok(mut terminate) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = terminate.recv() => {} }
        } else {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
