use roxpust::app;
use roxpust::platform::{config::Config, db, hub, jobs, logging, spa, state::AppState, web};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let config = Config::from_env(|name| std::env::var(name).ok());
    logging::init(config.as_ref().map_or(true, |c| c.json_logs));
    match run(config).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("refusing to run: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run(config: Result<Config, String>) -> Result<(), String> {
    let config = config?;
    spa::check(&config.static_dir, &config.base_path, config.require_build_info)?;
    let pool = db::connect(&config.db).await?;
    db::migrate(&pool).await?;
    let metrics = web::install_metrics()?;
    let state = AppState::new(pool.clone(), config);
    let config = state.config.clone();

    let bind = |port: u16| async move {
        TcpListener::bind(("0.0.0.0", port))
            .await
            .map_err(|e| format!("cannot listen on {port}: {e}"))
    };
    let app = bind(config.port).await?;
    let management = bind(config.management_port).await?;
    tracing::info!("listening on {} and {}", config.port, config.management_port);

    // a worker serves no streams, so it need not listen; only a worker keeps the schedule
    if config.role != "worker" {
        tokio::spawn(hub::listen(state.clone()));
    }
    if config.role != "web" {
        jobs::start(&state);
    }
    if config.e2e {
        tracing::warn!("ROX_E2E is set: anyone signed in can move the clock and run jobs");
    }

    let (stop, stopped) = tokio::sync::watch::channel(false);
    let hub = state.hub.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        hub.close();
        let _ = stop.send(true);
    });
    let until = |mut rx: tokio::sync::watch::Receiver<bool>| async move {
        let _ = rx.wait_for(|s| *s).await;
    };
    tokio::try_join!(
        axum::serve(
            app,
            app::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>()
        )
        .with_graceful_shutdown(until(stopped.clone())),
        axum::serve(management, web::management_router(pool, metrics)).with_graceful_shutdown(until(stopped)),
    )
    .map_err(|e| format!("server failed: {e}"))?;
    Ok(())
}

async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}
