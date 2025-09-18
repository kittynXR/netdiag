use crate::capture::{CaptureEngine, PacketInfo};
use crate::config::Config;
use crate::ebpf::EbpfProgram;
use crate::metrics::MetricsRegistry;
use crate::pcap_writer::PcapWriter;
use crate::ring_buffer::RingBuffer;
use anyhow::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::sync::RwLock;
use tracing::{debug, error, info, warn};

pub struct PacketAnalyzer {
    config: Config,
    metrics: Arc<MetricsRegistry>,
    capture_engine: Arc<CaptureEngine>,
    ebpf_program: Option<EbpfProgram>,
    ring_buffer: Arc<RingBuffer>,
    pcap_writer: Arc<RwLock<PcapWriter>>,
    anomaly_detector: AnomalyDetector,
}

impl PacketAnalyzer {
    pub async fn new(config: Config, metrics: Arc<MetricsRegistry>) -> Result<Self> {
        info!("Initializing packet analyzer");

        // Initialize ring buffer (900 seconds as configured)
        let ring_size = config.packet_capture.ring_size_mb * 1024 * 1024;
        let ring_buffer = Arc::new(RingBuffer::new(ring_size)?);

        // Initialize PCAP writer
        let pcap_writer = Arc::new(RwLock::new(
            PcapWriter::new(&config.packet_capture.pcap_dir, config.packet_capture.anonymize)?,
        ));

        // Initialize capture engine
        let capture_engine = Arc::new(CaptureEngine::new(
            &config.packet_capture.interface,
            config.packet_capture.snaplen,
            &config.packet_capture.bpf_filter,
        )?);

        // Try to initialize eBPF (may fail if not supported)
        let ebpf_program = match EbpfProgram::new(&config).await {
            Ok(prog) => {
                info!("eBPF program loaded successfully");
                Some(prog)
            }
            Err(e) => {
                warn!("Failed to load eBPF program: {}. Falling back to AF_PACKET", e);
                None
            }
        };

        let anomaly_detector = AnomalyDetector::new(metrics.clone());

        Ok(Self {
            config,
            metrics,
            capture_engine,
            ebpf_program,
            ring_buffer,
            pcap_writer,
            anomaly_detector,
        })
    }

    pub async fn run(&self) -> Result<()> {
        info!("Starting packet analyzer");

        // Create channels for packet flow
        let (packet_tx, mut packet_rx) = mpsc::channel::<PacketInfo>(10000);

        // Start capture engine
        let capture_handle = {
            let capture = self.capture_engine.clone();
            let tx = packet_tx.clone();
            tokio::spawn(async move {
                if let Err(e) = capture.start_capture(tx).await {
                    error!("Capture engine error: {}", e);
                }
            })
        };

        // Start eBPF stats collection if available
        if let Some(ebpf) = &self.ebpf_program {
            let ebpf_handle = {
                let ebpf = ebpf.clone();
                let metrics = self.metrics.clone();
                tokio::spawn(async move {
                    ebpf.collect_stats(metrics).await;
                })
            };
        }

        // Main packet processing loop
        let mut stats_timer = tokio::time::interval(Duration::from_secs(10));
        let mut last_stats = Instant::now();

        loop {
            tokio::select! {
                Some(packet) = packet_rx.recv() => {
                    self.process_packet(packet).await?;
                }

                _ = stats_timer.tick() => {
                    self.update_stats(last_stats.elapsed()).await;
                    last_stats = Instant::now();
                }
            }
        }
    }

    async fn process_packet(&self, packet: PacketInfo) -> Result<()> {
        // Update basic metrics
        self.metrics.packets_total.with_label_values(&[
            &packet.direction.to_string(),
        ]).inc();

        self.metrics.bytes_total.with_label_values(&[
            &packet.direction.to_string(),
        ]).inc_by(packet.length as u64);

        // Protocol classification
        let protocol = match packet.protocol {
            6 => "tcp",
            17 => "udp",
            1 => "icmp",
            _ => "other",
        };
        self.metrics.protocols.with_label_values(&[protocol]).inc();

        // Add to ring buffer
        self.ring_buffer.write_packet(&packet)?;

        // Check for anomalies
        if let Some(anomaly) = self.anomaly_detector.check_packet(&packet).await {
            warn!("Anomaly detected: {:?}", anomaly);
            self.metrics.anomaly_score.set(anomaly.score);
            self.metrics.anomaly_type.with_label_values(&[&anomaly.anomaly_type]).inc();

            // Trigger capture freeze if configured
            if self.config.packet_capture.trigger_on_alerts {
                self.freeze_capture("anomaly_detected").await?;
            }
        }

        // Update flow tracking
        self.update_flow_stats(&packet).await;

        Ok(())
    }

    async fn freeze_capture(&self, reason: &str) -> Result<()> {
        info!("Freezing packet capture due to: {}", reason);

        // Get packets from ring buffer
        let packets = self.ring_buffer.get_all_packets()?;

        // Write to PCAP file
        let mut writer = self.pcap_writer.write().await;
        let filename = writer.create_capture_file(reason).await?;

        for packet in packets {
            writer.write_packet(&packet)?;
        }

        writer.finalize().await?;

        info!("Capture frozen to file: {}", filename);

        // Update metrics
        self.metrics.capture_freezes.with_label_values(&[reason]).inc();

        Ok(())
    }

    async fn update_stats(&self, elapsed: Duration) {
        debug!("Updating packet analyzer statistics");

        // Get ring buffer stats
        let (current_size, packet_count) = self.ring_buffer.get_stats();

        self.metrics.ring_buffer_size_bytes.set(current_size as f64);
        self.metrics.ring_buffer_packets.set(packet_count as f64);

        // Calculate packet rate
        let packet_rate = packet_count as f64 / elapsed.as_secs_f64();
        info!("Packet rate: {:.2} pps, Ring buffer: {} packets", packet_rate, packet_count);
    }

    async fn update_flow_stats(&self, packet: &PacketInfo) {
        // Simple flow tracking - in production this would be more sophisticated
        self.metrics.active_flows.inc();
    }
}

struct AnomalyDetector {
    metrics: Arc<MetricsRegistry>,
    baseline_packet_rate: f64,
    baseline_byte_rate: f64,
}

impl AnomalyDetector {
    fn new(metrics: Arc<MetricsRegistry>) -> Self {
        Self {
            metrics,
            baseline_packet_rate: 1000.0,  // pps
            baseline_byte_rate: 1_000_000.0,  // bps
        }
    }

    async fn check_packet(&self, packet: &PacketInfo) -> Option<AnomalyInfo> {
        // Simple anomaly detection logic
        // In production, this would use more sophisticated algorithms

        // Check for suspicious patterns
        if packet.protocol == 1 && packet.length > 1000 {
            // Large ICMP packets might indicate ping flood
            return Some(AnomalyInfo {
                anomaly_type: "ping_flood".to_string(),
                score: 0.8,
                description: "Unusually large ICMP packet".to_string(),
            });
        }

        // Check for port scans (simplified)
        if packet.dst_port.is_some() && packet.flags == 0x02 {
            // SYN packet - could be part of port scan
            // In reality, we'd track multiple SYN packets to different ports
            return Some(AnomalyInfo {
                anomaly_type: "port_scan".to_string(),
                score: 0.6,
                description: "Potential port scan activity".to_string(),
            });
        }

        None
    }
}

#[derive(Debug)]
struct AnomalyInfo {
    anomaly_type: String,
    score: f64,
    description: String,
}