use anyhow::Result;
use clap::Parser;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::signal;
use tracing::{info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod config;
mod metrics;
mod probes;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to configuration file
    #[arg(short, long, default_value = "/etc/netdiag/config.yaml")]
    config: PathBuf,

    /// Address to listen on for metrics
    #[arg(short, long, default_value = "0.0.0.0:9002")]
    metrics_addr: SocketAddr,

    /// Address to listen on for gRPC
    #[arg(short, long, default_value = "0.0.0.0:9010")]
    grpc_addr: SocketAddr,

    /// Log level
    #[arg(short, long, default_value = "info")]
    log_level: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    // Initialize tracing
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| args.log_level.parse().unwrap()),
        )
        .with(tracing_subscriber::fmt::layer().json())
        .init();

    info!("Starting streamprobe service");

    // Load configuration
    let config = config::load_config(&args.config)?;
    info!(
        "Loaded configuration for deployment: {}",
        config["deployment"]["name"].as_str().unwrap_or("unknown")
    );

    // Initialize metrics registry
    let metrics = Arc::new(metrics::MetricsRegistry::new());

    // Start metrics server
    let metrics_server = metrics::start_metrics_server(args.metrics_addr, metrics.clone());
    tokio::spawn(metrics_server);
    info!("Metrics server listening on {}", args.metrics_addr);

    // Initialize probe scheduler
    let scheduler = probes::StreamProbeScheduler::new(config, metrics);

    // Start scheduler
    let scheduler_handle = tokio::spawn(async move {
        if let Err(e) = scheduler.run().await {
            warn!("Scheduler error: {}", e);
        }
    });

    // Wait for shutdown signal
    shutdown_signal().await;
    info!("Received shutdown signal");

    // Graceful shutdown
    scheduler_handle.abort();

    info!("streamprobe shutdown complete");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}