use anyhow::Result;
use clap::Parser;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::signal;
use tracing::{info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod bufferbloat;
mod config;
mod iperf;
mod metrics;
mod rrul;
mod scheduler;

use crate::config::Config;
use crate::metrics::MetricsRegistry;
use crate::scheduler::PerfTestScheduler;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to configuration file
    #[arg(short, long, default_value = "/etc/netdiag/config.yaml")]
    config: PathBuf,

    /// Address to listen on for metrics
    #[arg(short, long, default_value = "0.0.0.0:9003")]
    metrics_addr: SocketAddr,

    /// Address to listen on for gRPC
    #[arg(short, long, default_value = "0.0.0.0:9020")]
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

    info!("Starting perftest service");

    // Check if we can run bandwidth tests
    check_prerequisites().await?;

    // Load configuration
    let config = Config::load(&args.config)?;
    info!("Loaded configuration for deployment: {}", config.deployment.name);

    // Initialize metrics registry
    let metrics = Arc::new(MetricsRegistry::new());

    // Start metrics server
    let metrics_server = metrics::start_metrics_server(args.metrics_addr, metrics.clone());
    tokio::spawn(metrics_server);
    info!("Metrics server listening on {}", args.metrics_addr);

    // Initialize scheduler
    let scheduler = PerfTestScheduler::new(config, metrics);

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

    info!("perftest shutdown complete");
    Ok(())
}

async fn check_prerequisites() -> Result<()> {
    // Check if iperf3 is available
    match tokio::process::Command::new("iperf3")
        .arg("--version")
        .output()
        .await
    {
        Ok(output) => {
            if output.status.success() {
                let version = String::from_utf8_lossy(&output.stdout);
                info!("iperf3 available: {}", version.lines().next().unwrap_or("unknown"));
            } else {
                warn!("iperf3 found but returned error");
            }
        }
        Err(_) => {
            warn!("iperf3 not found - some tests may fail");
        }
    }

    // Check if tc (traffic control) is available for bufferbloat tests
    match tokio::process::Command::new("tc")
        .arg("qdisc")
        .output()
        .await
    {
        Ok(_) => {
            info!("tc (traffic control) available for advanced tests");
        }
        Err(_) => {
            warn!("tc not available - bufferbloat detection will be limited");
        }
    }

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