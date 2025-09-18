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
mod scheduler;
mod server;

use crate::config::Config;
use crate::metrics::MetricsRegistry;
use crate::scheduler::ProbeScheduler;
use crate::server::ProbeServer;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to configuration file
    #[arg(short, long, default_value = "/etc/netdiag/config.yaml")]
    config: PathBuf,

    /// Address to listen on for metrics
    #[arg(short, long, default_value = "0.0.0.0:9001")]
    metrics_addr: SocketAddr,

    /// Address to listen on for gRPC
    #[arg(short, long, default_value = "0.0.0.0:9000")]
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

    info!("Starting netprobe service");

    // Load configuration
    let config = Config::load(&args.config)?;
    info!("Loaded configuration for deployment: {}", config.deployment.name);

    // Check time synchronization
    check_time_sync(&config).await?;

    // Initialize metrics registry
    let metrics = Arc::new(MetricsRegistry::new());

    // Start metrics server
    let metrics_server = metrics::start_metrics_server(args.metrics_addr, metrics.clone());
    tokio::spawn(metrics_server);
    info!("Metrics server listening on {}", args.metrics_addr);

    // Initialize probe scheduler
    let scheduler = ProbeScheduler::new(config.clone(), metrics.clone());

    // Start gRPC server
    let server = ProbeServer::new(scheduler.clone());
    let grpc_server = server.start(args.grpc_addr);

    info!("gRPC server listening on {}", args.grpc_addr);

    // Start probe scheduler
    let scheduler_handle = tokio::spawn(async move {
        scheduler.run().await
    });

    // Wait for shutdown signal
    shutdown_signal().await;
    info!("Received shutdown signal");

    // Graceful shutdown
    scheduler_handle.abort();
    grpc_server.abort();

    info!("netprobe shutdown complete");
    Ok(())
}

async fn check_time_sync(config: &Config) -> Result<()> {
    if !config.timesync.ntp.enabled {
        warn!("NTP synchronization is disabled - measurements may be inaccurate!");
        return Ok(());
    }

    // Check chrony status
    match tokio::process::Command::new("chronyc")
        .arg("tracking")
        .output()
        .await
    {
        Ok(output) => {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if stdout.contains("Reference ID") {
                    info!("Time synchronization verified via chrony");

                    // Parse offset
                    for line in stdout.lines() {
                        if line.contains("System time") {
                            info!("Chrony: {}", line.trim());
                        }
                    }

                    return Ok(());
                }
            }
        }
        Err(_) => {
            warn!("chrony not found - checking systemd-timesyncd");
        }
    }

    // Fallback to systemd-timesyncd
    match tokio::process::Command::new("timedatectl")
        .arg("status")
        .output()
        .await
    {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if stdout.contains("synchronized: yes") {
                info!("Time synchronization verified via systemd-timesyncd");
                return Ok(());
            }
        }
        Err(_) => {}
    }

    warn!("No time synchronization detected - measurements may be inaccurate!");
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