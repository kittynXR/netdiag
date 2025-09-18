use super::{Probe, ProbeData, ProbeError, ProbeResult, ProbeTarget, TracerouteHop, TracerouteResult};
use crate::metrics::MetricsRegistry;
use async_trait::async_trait;
use pnet::packet::icmp::{IcmpPacket, IcmpTypes};
use pnet::packet::ip::IpNextHeaderProtocols;
use pnet::packet::ipv4::Ipv4Packet;
use pnet::packet::{MutablePacket, Packet};
use pnet::transport::{
    icmp_packet_iter, transport_channel, TransportChannelType, TransportProtocol,
};
use rand::Rng;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};

const DEFAULT_MAX_HOPS: u8 = 30;
const DEFAULT_PROBES_PER_HOP: u8 = 3;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);
const PARIS_TRACEROUTE_PAYLOAD_SIZE: usize = 40;

pub struct TracerouteProbe {
    metrics: Arc<MetricsRegistry>,
    config: TracerouteConfig,
    route_cache: Arc<Mutex<HashMap<String, RouteInfo>>>,
}

#[derive(Clone)]
pub struct TracerouteConfig {
    pub max_hops: u8,
    pub probes_per_hop: u8,
    pub timeout: Duration,
    pub packet_size: u16,
    pub protocols: Vec<TracerouteProtocol>,
    pub paris_mode: bool,
}

#[derive(Clone, Debug)]
pub enum TracerouteProtocol {
    ICMP,
    TCP { port: u16 },
    UDP { port: u16 },
}

#[derive(Clone)]
struct RouteInfo {
    route_hash: u64,
    last_seen: Instant,
    hop_count: u8,
}

impl TracerouteProbe {
    pub fn new(
        metrics: Arc<MetricsRegistry>,
        config: TracerouteConfig,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            metrics,
            config,
            route_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    async fn trace_route(
        &self,
        target: &ProbeTarget,
        protocol: &TracerouteProtocol,
    ) -> Result<TracerouteResult, ProbeError> {
        let mut hops = Vec::new();
        let mut complete = false;
        let target_addr = target.address;

        // Generate Paris traceroute flow ID to ensure consistent path
        let flow_id = if self.config.paris_mode {
            self.generate_paris_flow_id(&target_addr, protocol)
        } else {
            0
        };

        info!(
            "Starting {} traceroute to {} with flow_id: {}",
            protocol_name(protocol),
            target_addr,
            flow_id
        );

        for ttl in 1..=self.config.max_hops {
            let hop_result = self
                .probe_hop(target_addr, ttl, protocol, flow_id)
                .await?;

            if hop_result.addresses.is_empty() {
                // No response at this hop
                hops.push(TracerouteHop {
                    hop_number: ttl,
                    addresses: vec![],
                    rtts: vec![],
                    loss_count: self.config.probes_per_hop as u32,
                    sent_count: self.config.probes_per_hop as u32,
                    asn: None,
                    name: None,
                });
            } else {
                hops.push(hop_result.clone());

                // Update metrics
                for (i, rtt) in hop_result.rtts.iter().enumerate() {
                    if let Some(addr) = hop_result.addresses.get(0) {
                        self.metrics
                            .trace_hop_rtt_ms
                            .with_label_values(&[
                                &target.name,
                                &ttl.to_string(),
                                &addr.to_string(),
                                protocol_name(protocol),
                            ])
                            .set(rtt.as_secs_f64() * 1000.0);
                    }
                }

                // Check if we reached the destination
                if hop_result.addresses.contains(&target_addr) {
                    complete = true;
                    break;
                }
            }

            // Timeout handling
            if hop_result.loss_count == hop_result.sent_count {
                self.metrics
                    .trace_hop_timeout
                    .with_label_values(&[&target.name, &ttl.to_string(), protocol_name(protocol)])
                    .inc();
            }
        }

        // Update route metrics
        let route_hash = self.calculate_route_hash(&hops);
        self.update_route_metrics(target, protocol, route_hash, hops.len())
            .await;

        Ok(TracerouteResult {
            hops,
            total_hops: hops.len(),
            complete,
            protocol: protocol_name(protocol).to_string(),
        })
    }

    async fn probe_hop(
        &self,
        target: IpAddr,
        ttl: u8,
        protocol: &TracerouteProtocol,
        flow_id: u32,
    ) -> Result<TracerouteHop, ProbeError> {
        let mut addresses = Vec::new();
        let mut rtts = Vec::new();
        let mut sent_count = 0;
        let mut loss_count = 0;

        for _ in 0..self.config.probes_per_hop {
            sent_count += 1;
            let start = Instant::now();

            match self.send_probe(target, ttl, protocol, flow_id).await {
                Ok(Some(reply_addr)) => {
                    let rtt = start.elapsed();
                    rtts.push(rtt);
                    if !addresses.contains(&reply_addr) {
                        addresses.push(reply_addr);
                    }
                }
                Ok(None) => {
                    // Timeout
                    loss_count += 1;
                }
                Err(e) => {
                    debug!("Probe failed for hop {}: {}", ttl, e);
                    loss_count += 1;
                }
            }

            // Small delay between probes
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        // TODO: ASN lookup would be implemented here
        let asn = None;
        let name = None;

        Ok(TracerouteHop {
            hop_number: ttl,
            addresses,
            rtts,
            loss_count,
            sent_count,
            asn,
            name,
        })
    }

    async fn send_probe(
        &self,
        target: IpAddr,
        ttl: u8,
        protocol: &TracerouteProtocol,
        flow_id: u32,
    ) -> Result<Option<IpAddr>, ProbeError> {
        match protocol {
            TracerouteProtocol::ICMP => self.send_icmp_probe(target, ttl, flow_id).await,
            TracerouteProtocol::TCP { port } => {
                self.send_tcp_probe(target, ttl, *port, flow_id).await
            }
            TracerouteProtocol::UDP { port } => {
                self.send_udp_probe(target, ttl, *port, flow_id).await
            }
        }
    }

    async fn send_icmp_probe(
        &self,
        target: IpAddr,
        ttl: u8,
        flow_id: u32,
    ) -> Result<Option<IpAddr>, ProbeError> {
        // This is a simplified implementation
        // In production, we'd use raw sockets for full control

        if let IpAddr::V4(target_v4) = target {
            // Create socket
            let socket = Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4))
                .map_err(|e| ProbeError::Other(format!("Socket creation failed: {}", e)))?;

            // Set TTL
            socket
                .set_ttl(ttl as u32)
                .map_err(|e| ProbeError::Other(format!("Failed to set TTL: {}", e)))?;

            // For Paris traceroute, we need consistent payload
            let mut payload = vec![0u8; PARIS_TRACEROUTE_PAYLOAD_SIZE];
            if self.config.paris_mode {
                // Embed flow ID in payload to ensure consistent hashing
                payload[0..4].copy_from_slice(&flow_id.to_be_bytes());
            }

            // In a real implementation, we'd:
            // 1. Craft ICMP echo request with specific ID/seq
            // 2. Send packet
            // 3. Listen for ICMP time exceeded or echo reply
            // 4. Parse response to get intermediate router IP

            // For now, return a timeout
            Ok(None)
        } else {
            Err(ProbeError::Other("IPv6 not yet implemented".to_string()))
        }
    }

    async fn send_tcp_probe(
        &self,
        target: IpAddr,
        ttl: u8,
        port: u16,
        flow_id: u32,
    ) -> Result<Option<IpAddr>, ProbeError> {
        // TCP traceroute sends SYN packets with increasing TTL
        // We expect ICMP time exceeded from intermediate hops
        // or SYN-ACK/RST from the destination

        let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))
            .map_err(|e| ProbeError::Other(format!("Socket creation failed: {}", e)))?;

        socket
            .set_ttl(ttl as u32)
            .map_err(|e| ProbeError::Other(format!("Failed to set TTL: {}", e)))?;

        // For Paris traceroute with TCP, we use consistent source port
        let src_port = if self.config.paris_mode {
            33434 + (flow_id % 1000) as u16
        } else {
            rand::thread_rng().gen_range(33434..33534)
        };

        // In real implementation:
        // 1. Bind to specific source port
        // 2. Set socket to non-blocking
        // 3. Attempt connect to target:port
        // 4. Listen for ICMP or TCP response

        Ok(None)
    }

    async fn send_udp_probe(
        &self,
        target: IpAddr,
        ttl: u8,
        port: u16,
        flow_id: u32,
    ) -> Result<Option<IpAddr>, ProbeError> {
        // UDP traceroute sends packets to high ports
        // expecting ICMP port unreachable from destination

        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .map_err(|e| ProbeError::Other(format!("Socket creation failed: {}", e)))?;

        socket
            .set_ttl(ttl as u32)
            .map_err(|e| ProbeError::Other(format!("Failed to set TTL: {}", e)))?;

        // Use consistent ports for Paris mode
        let dst_port = if self.config.paris_mode {
            port + (ttl as u16)
        } else {
            port + (ttl as u16) + rand::thread_rng().gen_range(0..100)
        };

        // Send UDP packet
        // In real implementation, we'd also need to listen for ICMP responses

        Ok(None)
    }

    fn generate_paris_flow_id(&self, target: &IpAddr, protocol: &TracerouteProtocol) -> u32 {
        // Generate consistent flow ID based on target and protocol
        // This ensures packets follow the same path through ECMP routers
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        target.hash(&mut hasher);
        protocol_name(protocol).hash(&mut hasher);
        hasher.finish() as u32
    }

    fn calculate_route_hash(&self, hops: &[TracerouteHop]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();

        for hop in hops {
            hop.hop_number.hash(&mut hasher);
            for addr in &hop.addresses {
                addr.hash(&mut hasher);
            }
        }

        hasher.finish()
    }

    async fn update_route_metrics(
        &self,
        target: &ProbeTarget,
        protocol: &TracerouteProtocol,
        route_hash: u64,
        hop_count: usize,
    ) {
        let mut cache = self.route_cache.lock().await;
        let key = format!("{}-{}", target.name, protocol_name(protocol));

        let changed = if let Some(info) = cache.get(&key) {
            info.route_hash != route_hash
        } else {
            false
        };

        if changed {
            self.metrics
                .mtr_route_changed
                .with_label_values(&[&target.name, protocol_name(protocol)])
                .inc();
            warn!(
                "Route change detected for {} via {}",
                target.name,
                protocol_name(protocol)
            );
        }

        cache.insert(
            key,
            RouteInfo {
                route_hash,
                last_seen: Instant::now(),
                hop_count: hop_count as u8,
            },
        );

        self.metrics
            .mtr_route_hash
            .with_label_values(&[&target.name, protocol_name(protocol)])
            .set(route_hash as i64);

        self.metrics
            .trace_hop_count
            .with_label_values(&[&target.name, protocol_name(protocol)])
            .set(hop_count as i64);
    }
}

#[async_trait]
impl Probe for TracerouteProbe {
    async fn probe(&self, target: &ProbeTarget) -> Result<ProbeResult, ProbeError> {
        let start = Instant::now();

        // For now, just use ICMP protocol
        let protocol = &self.config.protocols[0];
        let result = self.trace_route(target, protocol).await?;

        Ok(ProbeResult {
            target: target.name.clone(),
            probe_type: self.probe_type().to_string(),
            timestamp: chrono::Utc::now(),
            duration: start.elapsed(),
            data: ProbeData::Traceroute(result),
        })
    }

    fn probe_type(&self) -> &str {
        "traceroute"
    }
}

fn protocol_name(protocol: &TracerouteProtocol) -> &'static str {
    match protocol {
        TracerouteProtocol::ICMP => "icmp",
        TracerouteProtocol::TCP { .. } => "tcp",
        TracerouteProtocol::UDP { .. } => "udp",
    }
}

impl Default for TracerouteConfig {
    fn default() -> Self {
        Self {
            max_hops: DEFAULT_MAX_HOPS,
            probes_per_hop: DEFAULT_PROBES_PER_HOP,
            timeout: DEFAULT_TIMEOUT,
            packet_size: 60,
            protocols: vec![
                TracerouteProtocol::ICMP,
                TracerouteProtocol::UDP { port: 33434 },
            ],
            paris_mode: true,
        }
    }
}