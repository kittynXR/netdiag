use anyhow::Result;
use clap::Parser;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::signal;
use tracing::{error, info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod analyzer;
mod capture;
mod config;
mod ebpf;
mod metrics;
mod pcap_writer;
mod ring_buffer;

use crate::config::Config;
use crate::metrics::MetricsRegistry;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to configuration file
    #[arg(short, long, default_value = "/etc/netdiag/config.yaml")]
    config: PathBuf,

    /// Address to listen on for metrics
    #[arg(short, long, default_value = "0.0.0.0:9004")]
    metrics_addr: SocketAddr,

    /// Address to listen on for gRPC control
    #[arg(short, long, default_value = "0.0.0.0:9030")]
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

    info!("Starting packetanalyzer service");

    // Check for required capabilities
    check_capabilities()?;

    // Load configuration
    let config = Config::load(&args.config)?;
    info!("Loaded configuration for deployment: {}", config.deployment.name);

    // Initialize metrics registry
    let metrics = Arc::new(MetricsRegistry::new());

    // Start metrics server
    let metrics_server = metrics::start_metrics_server(args.metrics_addr, metrics.clone());
    tokio::spawn(metrics_server);
    info!("Metrics server listening on {}", args.metrics_addr);

    // Initialize packet analyzer
    let analyzer = analyzer::PacketAnalyzer::new(config.clone(), metrics.clone()).await?;

    // Start analyzer
    let analyzer_handle = tokio::spawn(async move {
        if let Err(e) = analyzer.run().await {
            error!("Packet analyzer error: {}", e);
        }
    });

    // Start gRPC control server
    let grpc_server = start_grpc_server(args.grpc_addr, config, metrics);
    tokio::spawn(grpc_server);
    info!("gRPC server listening on {}", args.grpc_addr);

    // Wait for shutdown signal
    shutdown_signal().await;
    info!("Received shutdown signal");

    // Graceful shutdown
    analyzer_handle.abort();

    info!("packetanalyzer shutdown complete");
    Ok(())
}

fn check_capabilities() -> Result<()> {
    // Check if we have necessary capabilities
    let caps = caps::read(None, caps::CapSet::Effective)?;

    if !caps.contains(&caps::Capability::CAP_NET_ADMIN) {
        warn!("CAP_NET_ADMIN not available - eBPF features may be limited");
    }

    if !caps.contains(&caps::Capability::CAP_NET_RAW) {
        return Err(anyhow::anyhow!("CAP_NET_RAW is required for packet capture"));
    }

    Ok(())
}

async fn start_grpc_server(
    addr: SocketAddr,
    config: Config,
    metrics: Arc<MetricsRegistry>,
) -> Result<()> {
    // gRPC server implementation would go here
    // This would handle:
    // - Freeze capture requests
    // - Status queries
    // - Configuration updates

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