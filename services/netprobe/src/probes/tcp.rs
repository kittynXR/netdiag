use super::{Probe, ProbeData, ProbeError, ProbeResult, ProbeTarget, TcpResult};
use crate::metrics::MetricsRegistry;
use async_trait::async_trait;
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpSocket;
use tokio::time::timeout;
use tracing::{debug, error, info, warn};

pub struct TcpProbe {
    metrics: Arc<MetricsRegistry>,
    config: TcpConfig,
}

#[derive(Clone)]
pub struct TcpConfig {
    pub timeout: Duration,
    pub ports: Vec<u16>,
    pub extract_tcp_info: bool,
}

impl TcpProbe {
    pub fn new(metrics: Arc<MetricsRegistry>, config: TcpConfig) -> Self {
        Self { metrics, config }
    }

    async fn probe_tcp_port(
        &self,
        target: &ProbeTarget,
        port: u16,
    ) -> Result<TcpResult, ProbeError> {
        let addr = SocketAddr::new(target.address, port);
        let start = Instant::now();

        // Create socket based on IP version
        let socket = match target.address {
            IpAddr::V4(_) => TcpSocket::new_v4()
                .map_err(|e| ProbeError::Other(format!("Socket creation failed: {}", e)))?,
            IpAddr::V6(_) => TcpSocket::new_v6()
                .map_err(|e| ProbeError::Other(format!("Socket creation failed: {}", e)))?,
        };

        // Set socket options for TCP info extraction
        if self.config.extract_tcp_info {
            // On Linux, we can extract TCP_INFO after connection
            #[cfg(target_os = "linux")]
            {
                let raw_socket = socket2::Socket::from(socket.into_std().unwrap());
                raw_socket
                    .set_tcp_user_timeout(Some(self.config.timeout))
                    .ok();
                // Convert back to tokio socket
                // This is a simplified version - proper implementation would keep the socket2 wrapper
            }
        }

        // Attempt connection with timeout
        let connect_result = timeout(self.config.timeout, socket.connect(addr)).await;

        let connect_time = start.elapsed();

        match connect_result {
            Ok(Ok(stream)) => {
                // Connection successful
                self.metrics
                    .tcp_connect_time_ms
                    .with_label_values(&[&target.name, &port.to_string()])
                    .observe(connect_time.as_secs_f64() * 1000.0);

                // Extract TCP info if available
                let (rtt, mss, window_scale) = self.extract_tcp_info(&stream).await;

                if let Some(rtt_val) = rtt {
                    self.metrics
                        .tcp_rtt_ms
                        .with_label_values(&[&target.name, &port.to_string()])
                        .set(rtt_val.as_secs_f64() * 1000.0);

                    // Calculate RTT variance (simplified - would track over time)
                    self.metrics
                        .tcp_rtt_variance_ms
                        .with_label_values(&[&target.name, &port.to_string()])
                        .set(0.0); // Placeholder
                }

                Ok(TcpResult {
                    connect_time,
                    rtt,
                    mss,
                    window_scale,
                })
            }
            Ok(Err(e)) => {
                // Connection failed
                warn!("TCP connection to {}:{} failed: {}", target.name, port, e);
                Err(ProbeError::HostUnreachable)
            }
            Err(_) => {
                // Timeout
                warn!("TCP connection to {}:{} timed out", target.name, port);
                Err(ProbeError::Timeout)
            }
        }
    }

    async fn extract_tcp_info(
        &self,
        _stream: &TcpStream,
    ) -> (Option<Duration>, Option<u16>, Option<u8>) {
        // On Linux, we would use TCP_INFO socket option to extract:
        // - tcpi_rtt: smoothed round trip time
        // - tcpi_advmss: advertised MSS
        // - tcpi_snd_wscale: send window scale

        #[cfg(target_os = "linux")]
        {
            // Simplified - would use libc to call getsockopt with TCP_INFO
            // let tcp_info = unsafe { /* getsockopt call */ };
            // return (Some(Duration::from_micros(tcp_info.tcpi_rtt as u64)), ...)
        }

        // For now, return None for all values
        (None, None, None)
    }
}

#[async_trait]
impl Probe for TcpProbe {
    async fn probe(&self, target: &ProbeTarget) -> Result<ProbeResult, ProbeError> {
        let start = Instant::now();

        // Probe the first configured port
        // In production, we might probe multiple ports
        let port = self.config.ports.first().copied().unwrap_or(443);

        let tcp_result = self.probe_tcp_port(target, port).await?;

        // Record overall probe duration
        self.metrics
            .probe_duration_ms
            .with_label_values(&[self.probe_type(), &target.name])
            .observe(start.elapsed().as_secs_f64() * 1000.0);

        Ok(ProbeResult {
            target: target.name.clone(),
            probe_type: self.probe_type().to_string(),
            timestamp: chrono::Utc::now(),
            duration: start.elapsed(),
            data: ProbeData::Tcp(tcp_result),
        })
    }

    fn probe_type(&self) -> &str {
        "tcp"
    }
}

impl Default for TcpConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(5),
            ports: vec![443, 80, 22],
            extract_tcp_info: true,
        }
    }
}

// TCP quality monitor that tracks ongoing connections
pub struct TcpQualityMonitor {
    metrics: Arc<MetricsRegistry>,
}

impl TcpQualityMonitor {
    pub fn new(metrics: Arc<MetricsRegistry>) -> Self {
        Self { metrics }
    }

    pub async fn monitor_connection(&self, target: &str, port: u16, duration: Duration) {
        // This would:
        // 1. Establish a TCP connection
        // 2. Periodically extract TCP_INFO
        // 3. Track retransmissions, RTT changes, congestion events
        // 4. Update metrics continuously

        info!(
            "Starting TCP quality monitoring for {}:{} for {:?}",
            target, port, duration
        );

        // Simplified implementation
        let addr = format!("{}:{}", target, port);

        match TcpStream::connect(&addr).await {
            Ok(mut stream) => {
                let start = Instant::now();
                let mut last_retrans = 0u64;

                while start.elapsed() < duration {
                    // In real implementation, extract TCP_INFO here
                    // Check for retransmissions, out-of-order packets, etc.

                    // Simulate metric updates
                    let current_retrans = 0; // Would come from TCP_INFO

                    if current_retrans > last_retrans {
                        let delta = current_retrans - last_retrans;
                        self.metrics
                            .tcp_retransmits
                            .with_label_values(&[target, &port.to_string()])
                            .inc_by(delta);
                    }

                    last_retrans = current_retrans;

                    // Sleep before next check
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            Err(e) => {
                error!("Failed to establish TCP connection for monitoring: {}", e);
            }
        }
    }
}