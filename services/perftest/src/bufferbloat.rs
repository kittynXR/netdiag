use crate::metrics::MetricsRegistry;
use anyhow::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};
use surge_ping::{Client, Config as PingConfig, IcmpPacket, PingIdentifier, PingSequence};
use tokio::process::Command;
use tokio::time::sleep;
use tracing::{debug, error, info, warn};

pub struct BufferbloatDetector {
    metrics: Arc<MetricsRegistry>,
    ping_client: Client,
}

#[derive(Debug, Clone)]
pub struct BufferbloatTest {
    pub target: String,
    pub test_duration: Duration,
    pub bandwidth_load: Option<String>, // e.g., "50M" for 50 Mbps
    pub ping_interval: Duration,
}

#[derive(Debug)]
pub struct BufferbloatResult {
    pub unloaded_latency_ms: f64,
    pub loaded_latency_ms: f64,
    pub bufferbloat_ms: f64,
    pub packet_loss_percent: f64,
    pub grade: BufferbloatGrade,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug)]
pub enum BufferbloatGrade {
    A, // < 5ms additional latency
    B, // 5-25ms
    C, // 25-100ms
    D, // 100-300ms
    F, // > 300ms
}

impl BufferbloatDetector {
    pub async fn new(metrics: Arc<MetricsRegistry>) -> Result<Self> {
        let ping_config = PingConfig::builder()
            .kind(surge_ping::ICMP::V4)
            .build();

        let ping_client = Client::new(&ping_config)?;

        Ok(Self {
            metrics,
            ping_client,
        })
    }

    pub async fn run_test(&self, test: &BufferbloatTest) -> Result<BufferbloatResult> {
        info!("Starting bufferbloat test to {}", test.target);

        // Phase 1: Measure unloaded latency
        let unloaded_latency = self.measure_baseline_latency(&test.target).await?;
        info!("Unloaded latency: {:.2}ms", unloaded_latency);

        // Phase 2: Start bandwidth load and measure loaded latency
        let load_handle = if let Some(bandwidth) = &test.bandwidth_load {
            Some(self.start_bandwidth_load(&test.target, bandwidth).await?)
        } else {
            // If no specific bandwidth specified, use a reasonable default
            Some(self.start_bandwidth_load(&test.target, "50M").await?)
        };

        // Wait for load to stabilize
        sleep(Duration::from_secs(2)).await;

        // Measure loaded latency
        let loaded_latency = self.measure_loaded_latency(&test.target, test.test_duration).await?;
        info!("Loaded latency: {:.2}ms", loaded_latency);

        // Stop bandwidth load
        if let Some(mut child) = load_handle {
            let _ = child.kill().await;
        }

        // Calculate bufferbloat
        let bufferbloat_ms = loaded_latency - unloaded_latency;
        let grade = self.calculate_grade(bufferbloat_ms);

        let result = BufferbloatResult {
            unloaded_latency_ms: unloaded_latency,
            loaded_latency_ms: loaded_latency,
            bufferbloat_ms,
            packet_loss_percent: 0.0, // Would be calculated from ping loss
            grade,
            timestamp: chrono::Utc::now(),
        };

        // Update metrics
        self.update_metrics(&result, &test.target);

        info!(
            "Bufferbloat test complete: {:.2}ms additional latency (Grade: {:?})",
            bufferbloat_ms, result.grade
        );

        Ok(result)
    }

    async fn measure_baseline_latency(&self, target: &str) -> Result<f64> {
        let target_addr = tokio::net::lookup_host(format!("{}:80", target))
            .await?
            .next()
            .ok_or_else(|| anyhow::anyhow!("Could not resolve target"))?
            .ip();

        let mut rtts = Vec::new();

        // Send 10 pings to establish baseline
        for i in 0..10 {
            let packet = IcmpPacket::new(
                PingIdentifier(rand::random()),
                PingSequence(i),
                vec![0; 32],
            );

            let start = Instant::now();
            match self.ping_client.pinger(target_addr, packet).await.ping().await {
                Ok(_reply) => {
                    let rtt = start.elapsed().as_secs_f64() * 1000.0;
                    rtts.push(rtt);
                }
                Err(e) => {
                    warn!("Ping failed during baseline: {}", e);
                }
            }

            sleep(Duration::from_millis(100)).await;
        }

        if rtts.is_empty() {
            return Err(anyhow::anyhow!("No successful pings for baseline"));
        }

        // Calculate median RTT for baseline
        rtts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        Ok(rtts[rtts.len() / 2])
    }

    async fn start_bandwidth_load(&self, target: &str, bandwidth: &str) -> Result<tokio::process::Child> {
        info!("Starting bandwidth load: {} to {}", bandwidth, target);

        // Use iperf3 to generate load
        let child = Command::new("iperf3")
            .args([
                "--client", target,
                "--time", "3600", // Long duration, we'll kill it manually
                "--bitrate", bandwidth,
                "--parallel", "4", // Multiple streams for better saturation
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;

        Ok(child)
    }

    async fn measure_loaded_latency(&self, target: &str, duration: Duration) -> Result<f64> {
        let target_addr = tokio::net::lookup_host(format!("{}:80", target))
            .await?
            .next()
            .ok_or_else(|| anyhow::anyhow!("Could not resolve target"))?
            .ip();

        let mut rtts = Vec::new();
        let start_time = Instant::now();

        // Ping continuously during load
        let mut sequence = 0;
        while start_time.elapsed() < duration {
            let packet = IcmpPacket::new(
                PingIdentifier(rand::random()),
                PingSequence(sequence),
                vec![0; 32],
            );

            let ping_start = Instant::now();
            match self.ping_client.pinger(target_addr, packet).await.ping().await {
                Ok(_reply) => {
                    let rtt = ping_start.elapsed().as_secs_f64() * 1000.0;
                    rtts.push(rtt);
                }
                Err(e) => {
                    debug!("Ping failed during load test: {}", e);
                }
            }

            sequence += 1;
            sleep(Duration::from_millis(100)).await;
        }

        if rtts.is_empty() {
            return Err(anyhow::anyhow!("No successful pings during load test"));
        }

        // Calculate median RTT during load
        rtts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        Ok(rtts[rtts.len() / 2])
    }

    fn calculate_grade(&self, bufferbloat_ms: f64) -> BufferbloatGrade {
        match bufferbloat_ms {
            x if x < 5.0 => BufferbloatGrade::A,
            x if x < 25.0 => BufferbloatGrade::B,
            x if x < 100.0 => BufferbloatGrade::C,
            x if x < 300.0 => BufferbloatGrade::D,
            _ => BufferbloatGrade::F,
        }
    }

    fn update_metrics(&self, result: &BufferbloatResult, target: &str) {
        self.metrics
            .bandwidth_latency_unloaded_ms
            .with_label_values(&[target])
            .set(result.unloaded_latency_ms);

        self.metrics
            .bandwidth_latency_loaded_ms
            .with_label_values(&[target])
            .set(result.loaded_latency_ms);

        self.metrics
            .bandwidth_buffer_bloat_ms
            .with_label_values(&[target])
            .set(result.bufferbloat_ms);

        // Set grade as numeric value for alerting
        let grade_value = match result.grade {
            BufferbloatGrade::A => 1.0,
            BufferbloatGrade::B => 2.0,
            BufferbloatGrade::C => 3.0,
            BufferbloatGrade::D => 4.0,
            BufferbloatGrade::F => 5.0,
        };

        self.metrics
            .bufferbloat_grade
            .with_label_values(&[target])
            .set(grade_value);
    }
}

impl Default for BufferbloatTest {
    fn default() -> Self {
        Self {
            target: "8.8.8.8".to_string(),
            test_duration: Duration::from_secs(30),
            bandwidth_load: Some("50M".to_string()),
            ping_interval: Duration::from_millis(100),
        }
    }
}