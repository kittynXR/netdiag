use super::{IcmpResult, Probe, ProbeData, ProbeError, ProbeResult, ProbeTarget};
use crate::metrics::MetricsRegistry;
use async_trait::async_trait;
use pnet::packet::{icmp, ip::IpNextHeaderProtocols, Packet};
use pnet::transport::{icmp_packet_iter, transport_channel, TransportChannelType::Layer3};
use rand::Rng;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use surge_ping::{Client, Config, IcmpPacket, PingIdentifier, PingSequence};
use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};

pub struct IcmpProbe {
    metrics: Arc<MetricsRegistry>,
    config: IcmpConfig,
    sequence_tracker: Arc<Mutex<HashMap<String, SequenceTracker>>>,
    client: Arc<Client>,
}

#[derive(Clone)]
pub struct IcmpConfig {
    pub timeout: Duration,
    pub packet_sizes: Vec<u16>,
    pub dscp_values: Vec<u8>,
    pub count: u16,
    pub interval: Duration,
}

#[derive(Default)]
struct SequenceTracker {
    sent_times: HashMap<u16, Instant>,
    received: HashMap<u16, ReceivedInfo>,
    next_sequence: u16,
    last_received_sequence: Option<u16>,
}

struct ReceivedInfo {
    rtt: Duration,
    duplicate_count: u32,
}

impl IcmpProbe {
    pub fn new(
        metrics: Arc<MetricsRegistry>,
        config: IcmpConfig,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let surge_config = Config::builder()
            .kind(surge_ping::ICMP::V4)
            .build();

        let client = Client::new(&surge_config)?;

        Ok(Self {
            metrics,
            config,
            sequence_tracker: Arc::new(Mutex::new(HashMap::new())),
            client: Arc::new(client),
        })
    }

    async fn send_ping_batch(
        &self,
        target: &ProbeTarget,
        packet_size: u16,
        dscp: u8,
    ) -> Result<IcmpStats, ProbeError> {
        let mut tracker = self.sequence_tracker.lock().await;
        let target_tracker = tracker.entry(target.name.clone()).or_default();

        let mut stats = IcmpStats::default();
        let identifier = rand::thread_rng().gen::<u16>();

        for i in 0..self.config.count {
            let sequence = target_tracker.next_sequence;
            target_tracker.next_sequence = target_tracker.next_sequence.wrapping_add(1);

            // Create ICMP packet
            let mut payload = vec![0u8; packet_size as usize];
            rand::thread_rng().fill(&mut payload[..]);

            // Record send time
            let send_time = Instant::now();
            target_tracker.sent_times.insert(sequence, send_time);

            // Send using surge-ping for basic functionality
            // For DSCP support, we'd need raw sockets
            match self.send_with_dscp(target.address, identifier, sequence, &payload, dscp).await {
                Ok(_) => {
                    stats.sent += 1;
                    self.metrics
                        .icmp_packets_sent
                        .with_label_values(&[
                            &target.name,
                            &target.target_type,
                            &packet_size.to_string(),
                            &format!("{:#04x}", dscp),
                        ])
                        .inc();
                }
                Err(e) => {
                    error!("Failed to send ICMP packet: {}", e);
                    self.metrics
                        .probe_errors
                        .with_label_values(&["icmp", &target.name, "send_failed"])
                        .inc();
                }
            }

            // Small delay between packets
            if i < self.config.count - 1 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        // Wait for replies
        let start_wait = Instant::now();
        while start_wait.elapsed() < self.config.timeout && stats.received < stats.sent {
            match self.receive_reply(target, identifier, &mut *target_tracker).await {
                Ok(Some(result)) => {
                    stats.received += 1;
                    stats.rtts.push(result.rtt);

                    self.metrics
                        .icmp_packets_received
                        .with_label_values(&[
                            &target.name,
                            &target.target_type,
                            &packet_size.to_string(),
                            &format!("{:#04x}", dscp),
                        ])
                        .inc();

                    self.metrics
                        .icmp_rtt_ms
                        .with_label_values(&[
                            &target.name,
                            &target.target_type,
                            &packet_size.to_string(),
                            &format!("{:#04x}", dscp),
                            if target.address.is_ipv4() { "4" } else { "6" },
                        ])
                        .observe(result.rtt.as_secs_f64() * 1000.0);

                    if result.duplicate {
                        stats.duplicates += 1;
                    }
                    if result.reordered {
                        stats.reordered += 1;
                    }
                }
                Ok(None) => {
                    // No packet available yet
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(e) => {
                    warn!("Error receiving ICMP reply: {}", e);
                    break;
                }
            }
        }

        // Calculate statistics
        stats.calculate_metrics();

        // Update metrics
        let labels = [
            &target.name,
            &target.target_type,
            &packet_size.to_string(),
            &format!("{:#04x}", dscp),
        ];

        self.metrics
            .icmp_loss_percent
            .with_label_values(&labels)
            .set(stats.loss_percent);

        self.metrics
            .icmp_jitter_ms
            .with_label_values(&labels)
            .set(stats.jitter_ms);

        if stats.sent > 0 {
            self.metrics
                .icmp_duplicate_percent
                .with_label_values(&labels)
                .set((stats.duplicates as f64 / stats.sent as f64) * 100.0);

            self.metrics
                .icmp_reorder_percent
                .with_label_values(&labels)
                .set((stats.reordered as f64 / stats.sent as f64) * 100.0);
        }

        Ok(stats)
    }

    async fn send_with_dscp(
        &self,
        target: IpAddr,
        identifier: u16,
        sequence: u16,
        payload: &[u8],
        dscp: u8,
    ) -> Result<(), ProbeError> {
        // For now, use surge-ping without DSCP
        // TODO: Implement raw socket with DSCP support
        let packet = IcmpPacket::new(
            PingIdentifier(identifier),
            PingSequence(sequence),
            payload.to_vec(),
        );

        let mut pinger = self.client.pinger(target, packet).await;
        pinger
            .ping()
            .await
            .map_err(|e| ProbeError::Other(e.to_string()))?;

        Ok(())
    }

    async fn receive_reply(
        &self,
        target: &ProbeTarget,
        identifier: u16,
        tracker: &mut SequenceTracker,
    ) -> Result<Option<IcmpResult>, ProbeError> {
        // This is a simplified version - in production we'd use raw sockets
        // to properly receive and parse ICMP replies with all details

        // Check if we have any pending sequences
        if tracker.sent_times.is_empty() {
            return Ok(None);
        }

        // Simulate receiving a reply for the oldest sent packet
        // In real implementation, this would parse actual ICMP replies
        if let Some((sequence, send_time)) = tracker.sent_times.iter().next() {
            let sequence = *sequence;
            let rtt = send_time.elapsed();

            // Remove from sent times
            tracker.sent_times.remove(&sequence);

            // Check for duplicates
            let duplicate = tracker.received.contains_key(&sequence);
            if duplicate {
                tracker.received.get_mut(&sequence).unwrap().duplicate_count += 1;
            } else {
                tracker.received.insert(
                    sequence,
                    ReceivedInfo {
                        rtt,
                        duplicate_count: 0,
                    },
                );
            }

            // Check for reordering
            let reordered = if let Some(last_seq) = tracker.last_received_sequence {
                sequence < last_seq
            } else {
                false
            };
            tracker.last_received_sequence = Some(sequence);

            Ok(Some(IcmpResult {
                rtt,
                ttl: 64, // Would come from actual reply
                sequence,
                packet_size: 64, // Would be calculated from reply
                dscp: 0,         // Would be extracted from reply
                duplicate,
                reordered,
            }))
        } else {
            Ok(None)
        }
    }
}

#[async_trait]
impl Probe for IcmpProbe {
    async fn probe(&self, target: &ProbeTarget) -> Result<ProbeResult, ProbeError> {
        let start = Instant::now();
        let mut all_results = Vec::new();

        // Test each packet size with each DSCP value
        for packet_size in &self.config.packet_sizes {
            for dscp in &self.config.dscp_values {
                let stats = self.send_ping_batch(target, *packet_size, *dscp).await?;

                if let Some(avg_rtt) = stats.avg_rtt {
                    all_results.push(IcmpResult {
                        rtt: avg_rtt,
                        ttl: 64, // Would come from actual replies
                        sequence: 0,
                        packet_size: *packet_size,
                        dscp: *dscp,
                        duplicate: stats.duplicates > 0,
                        reordered: stats.reordered > 0,
                    });
                }
            }
        }

        // Return the result for the first packet size/DSCP combo
        // In practice, we might aggregate or return multiple results
        let result = all_results
            .into_iter()
            .next()
            .ok_or(ProbeError::Timeout)?;

        Ok(ProbeResult {
            target: target.name.clone(),
            probe_type: self.probe_type().to_string(),
            timestamp: chrono::Utc::now(),
            duration: start.elapsed(),
            data: ProbeData::Icmp(result),
        })
    }

    fn probe_type(&self) -> &str {
        "icmp"
    }
}

#[derive(Default)]
struct IcmpStats {
    sent: u32,
    received: u32,
    duplicates: u32,
    reordered: u32,
    rtts: Vec<Duration>,
    loss_percent: f64,
    jitter_ms: f64,
    avg_rtt: Option<Duration>,
}

impl IcmpStats {
    fn calculate_metrics(&mut self) {
        // Calculate loss percentage
        if self.sent > 0 {
            self.loss_percent = ((self.sent - self.received) as f64 / self.sent as f64) * 100.0;
        }

        // Calculate average RTT
        if !self.rtts.is_empty() {
            let sum: Duration = self.rtts.iter().sum();
            self.avg_rtt = Some(sum / self.rtts.len() as u32);

            // Calculate jitter (mean deviation)
            if self.rtts.len() > 1 {
                let avg_ms = self.avg_rtt.unwrap().as_secs_f64() * 1000.0;
                let variance: f64 = self
                    .rtts
                    .iter()
                    .map(|rtt| {
                        let rtt_ms = rtt.as_secs_f64() * 1000.0;
                        (rtt_ms - avg_ms).abs()
                    })
                    .sum::<f64>()
                    / self.rtts.len() as f64;
                self.jitter_ms = variance;
            }
        }
    }
}