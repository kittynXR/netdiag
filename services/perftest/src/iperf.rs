use crate::metrics::MetricsRegistry;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tracing::{debug, error, info, warn};

pub struct IperfClient {
    metrics: Arc<MetricsRegistry>,
}

#[derive(Debug, Clone)]
pub struct IperfConfig {
    pub server: String,
    pub port: u16,
    pub duration: Duration,
    pub parallel_streams: u8,
    pub direction: TestDirection,
    pub protocol: IperfProtocol,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TestDirection {
    Upload,
    Download,
    Bidirectional,
}

#[derive(Debug, Clone)]
pub enum IperfProtocol {
    TCP,
    UDP { bitrate: Option<String> },
}

#[derive(Debug, Clone)]
pub struct IperfResult {
    pub direction: TestDirection,
    pub protocol: IperfProtocol,
    pub throughput_mbps: f64,
    pub jitter_ms: Option<f64>,
    pub packet_loss_percent: Option<f64>,
    pub cpu_utilization_percent: Option<f64>,
    pub retransmissions: Option<u64>,
    pub duration: Duration,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

impl IperfClient {
    pub fn new(metrics: Arc<MetricsRegistry>) -> Self {
        Self { metrics }
    }

    pub async fn run_test(&self, config: &IperfConfig) -> Result<IperfResult> {
        info!(
            "Starting iperf3 test to {}:{} ({:?}, {:?})",
            config.server, config.port, config.direction, config.protocol
        );

        let start = Instant::now();

        match config.direction {
            TestDirection::Upload => self.run_upload_test(config).await,
            TestDirection::Download => self.run_download_test(config).await,
            TestDirection::Bidirectional => self.run_bidirectional_test(config).await,
        }
    }

    async fn run_upload_test(&self, config: &IperfConfig) -> Result<IperfResult> {
        let mut cmd = Command::new("iperf3");

        // Basic arguments
        cmd.args([
            "--client", &config.server,
            "--port", &config.port.to_string(),
            "--time", &config.duration.as_secs().to_string(),
            "--parallel", &config.parallel_streams.to_string(),
            "--json",
            "--verbose",
        ]);

        // Protocol-specific arguments
        match &config.protocol {
            IperfProtocol::TCP => {
                // TCP-specific options
                cmd.args(["--congestion", "bbr"]); // Use BBR if available
            }
            IperfProtocol::UDP { bitrate } => {
                cmd.arg("--udp");
                if let Some(rate) = bitrate {
                    cmd.args(["--bitrate", rate]);
                }
            }
        }

        let output = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?
            .wait_with_output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            error!("iperf3 upload test failed: {}", stderr);
            return Err(anyhow::anyhow!("iperf3 test failed: {}", stderr));
        }

        let json_output = String::from_utf8_lossy(&output.stdout);
        self.parse_iperf_output(&json_output, &config, TestDirection::Upload)
    }

    async fn run_download_test(&self, config: &IperfConfig) -> Result<IperfResult> {
        let mut cmd = Command::new("iperf3");

        // Basic arguments for download (reverse)
        cmd.args([
            "--client", &config.server,
            "--port", &config.port.to_string(),
            "--time", &config.duration.as_secs().to_string(),
            "--parallel", &config.parallel_streams.to_string(),
            "--reverse", // Download mode
            "--json",
            "--verbose",
        ]);

        // Protocol-specific arguments
        match &config.protocol {
            IperfProtocol::TCP => {
                cmd.args(["--congestion", "bbr"]);
            }
            IperfProtocol::UDP { bitrate } => {
                cmd.arg("--udp");
                if let Some(rate) = bitrate {
                    cmd.args(["--bitrate", rate]);
                }
            }
        }

        let output = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?
            .wait_with_output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            error!("iperf3 download test failed: {}", stderr);
            return Err(anyhow::anyhow!("iperf3 test failed: {}", stderr));
        }

        let json_output = String::from_utf8_lossy(&output.stdout);
        self.parse_iperf_output(&json_output, &config, TestDirection::Download)
    }

    async fn run_bidirectional_test(&self, config: &IperfConfig) -> Result<IperfResult> {
        // Run upload and download tests sequentially
        let upload_result = self.run_upload_test(config).await?;
        let download_result = self.run_download_test(config).await?;

        // Combine results (simplified - in practice might want separate metrics)
        Ok(IperfResult {
            direction: TestDirection::Bidirectional,
            protocol: config.protocol.clone(),
            throughput_mbps: (upload_result.throughput_mbps + download_result.throughput_mbps) / 2.0,
            jitter_ms: upload_result.jitter_ms.or(download_result.jitter_ms),
            packet_loss_percent: upload_result.packet_loss_percent.or(download_result.packet_loss_percent),
            cpu_utilization_percent: upload_result.cpu_utilization_percent.or(download_result.cpu_utilization_percent),
            retransmissions: match (upload_result.retransmissions, download_result.retransmissions) {
                (Some(a), Some(b)) => Some(a + b),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
            duration: config.duration,
            timestamp: chrono::Utc::now(),
        })
    }

    fn parse_iperf_output(
        &self,
        json_output: &str,
        config: &IperfConfig,
        direction: TestDirection,
    ) -> Result<IperfResult> {
        // Parse JSON output from iperf3
        let json: serde_json::Value = serde_json::from_str(json_output)?;

        // Extract end statistics
        let end_stats = json.get("end")
            .ok_or_else(|| anyhow::anyhow!("No end statistics in iperf3 output"))?;

        let sum_sent = end_stats.get("sum_sent")
            .ok_or_else(|| anyhow::anyhow!("No sum_sent in iperf3 output"))?;

        // Extract throughput (bits per second)
        let bits_per_second = sum_sent.get("bits_per_second")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| anyhow::anyhow!("No bits_per_second in iperf3 output"))?;

        let throughput_mbps = bits_per_second / 1_000_000.0; // Convert to Mbps

        // Extract additional metrics
        let jitter_ms = match &config.protocol {
            IperfProtocol::UDP { .. } => {
                sum_sent.get("jitter_ms").and_then(|v| v.as_f64())
            }
            IperfProtocol::TCP => None,
        };

        let packet_loss_percent = match &config.protocol {
            IperfProtocol::UDP { .. } => {
                sum_sent.get("lost_percent").and_then(|v| v.as_f64())
            }
            IperfProtocol::TCP => None,
        };

        let retransmissions = match &config.protocol {
            IperfProtocol::TCP => {
                sum_sent.get("retransmits").and_then(|v| v.as_u64())
            }
            IperfProtocol::UDP { .. } => None,
        };

        // Extract CPU utilization
        let cpu_utilization = end_stats.get("cpu_utilization_percent")
            .and_then(|cpu| cpu.get("host_total"))
            .and_then(|v| v.as_f64());

        let result = IperfResult {
            direction,
            protocol: config.protocol.clone(),
            throughput_mbps,
            jitter_ms,
            packet_loss_percent,
            cpu_utilization_percent: cpu_utilization,
            retransmissions,
            duration: config.duration,
            timestamp: chrono::Utc::now(),
        };

        // Update metrics
        self.update_metrics(&result, &config.server);

        debug!("iperf3 test completed: {:.2} Mbps", result.throughput_mbps);
        Ok(result)
    }

    fn update_metrics(&self, result: &IperfResult, server: &str) {
        let direction_str = match result.direction {
            TestDirection::Upload => "upload",
            TestDirection::Download => "download",
            TestDirection::Bidirectional => "bidirectional",
        };

        let protocol_str = match result.protocol {
            IperfProtocol::TCP => "tcp",
            IperfProtocol::UDP { .. } => "udp",
        };

        // Update throughput metric
        self.metrics
            .iperf_throughput_mbps
            .with_label_values(&[server, direction_str, protocol_str])
            .set(result.throughput_mbps);

        // Update jitter if available
        if let Some(jitter) = result.jitter_ms {
            self.metrics
                .iperf_jitter_ms
                .with_label_values(&[server, direction_str])
                .set(jitter);
        }

        // Update packet loss if available
        if let Some(loss) = result.packet_loss_percent {
            self.metrics
                .iperf_lost_packets
                .with_label_values(&[server, direction_str])
                .set(loss);
        }

        // Update CPU utilization if available
        if let Some(cpu) = result.cpu_utilization_percent {
            self.metrics
                .iperf_cpu_usage_percent
                .with_label_values(&[server])
                .set(cpu);
        }

        // Update retransmissions if available
        if let Some(retrans) = result.retransmissions {
            self.metrics
                .tcp_retransmissions
                .with_label_values(&[server])
                .inc_by(retrans);
        }
    }
}

impl Default for IperfConfig {
    fn default() -> Self {
        Self {
            server: "iperf.he.net".to_string(), // Hurricane Electric public server
            port: 5201,
            duration: Duration::from_secs(10),
            parallel_streams: 1,
            direction: TestDirection::Download,
            protocol: IperfProtocol::TCP,
        }
    }
}