use roxpust::platform::{config::Config, db, hub, jobs, logging, spa, state::AppState, web};
use roxpust::{app, identity};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let config = Config::from_env(|name| std::env::var(name).ok());
    logging::init(config.as_ref().map_or(true, |c| c.json_logs));
    let done = match std::env::args().nth(1).as_deref() {
        None | Some("serve") => run(config).await,
        Some("setup-link") => setup_link(config).await,
        Some(other) => Err(format!("unknown command '{other}': use serve (the default) or setup-link")),
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("refusing to run: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run(config: Result<Config, String>) -> Result<(), String> {
    let config = config?;
    spa::check(&config.static_dir, config.require_build_info)?;
    let pool = db::connect(&config.db).await?;
    db::migrate(&pool).await?;
    let metrics = web::install_metrics()?;
    let state = AppState::new(pool.clone(), config);
    let config = state.config.clone();
    if let Err(e) = identity::password::announce_setup(&state).await {
        tracing::warn!("could not check for a first account: {e:?}");
    }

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

/// `roxpust setup-link`: a new link for the first site admin, printed, while there are no accounts.
async fn setup_link(config: Result<Config, String>) -> Result<(), String> {
    let config = config?;
    if config.local.is_none() {
        return Err("password accounts are off (ROX_AUTH_LOCAL=false)".into());
    }
    let pool = db::connect(&config.db).await?;
    db::migrate(&pool).await?;
    let state = AppState::new(pool, config);
    let url = identity::password::new_setup_link(&state).await?;
    println!("{url}");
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
