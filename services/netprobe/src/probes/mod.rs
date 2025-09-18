pub mod icmp;
pub mod traceroute;
pub mod tcp;
pub mod dns;
pub mod baseline;

use async_trait::async_trait;
use std::net::IpAddr;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ProbeTarget {
    pub name: String,
    pub target_type: String,
    pub address: IpAddr,
}

#[derive(Debug)]
pub enum ProbeError {
    Timeout,
    NetworkUnreachable,
    HostUnreachable,
    PermissionDenied,
    InvalidPacket,
    Other(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::Timeout => write!(f, "Timeout"),
            ProbeError::NetworkUnreachable => write!(f, "Network unreachable"),
            ProbeError::HostUnreachable => write!(f, "Host unreachable"),
            ProbeError::PermissionDenied => write!(f, "Permission denied"),
            ProbeError::InvalidPacket => write!(f, "Invalid packet"),
            ProbeError::Other(msg) => write!(f, "Error: {}", msg),
        }
    }
}

impl std::error::Error for ProbeError {}

#[async_trait]
pub trait Probe: Send + Sync {
    async fn probe(&self, target: &ProbeTarget) -> Result<ProbeResult, ProbeError>;
    fn probe_type(&self) -> &str;
}

#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub target: String,
    pub probe_type: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub duration: Duration,
    pub data: ProbeData,
}

#[derive(Debug, Clone)]
pub enum ProbeData {
    Icmp(IcmpResult),
    Tcp(TcpResult),
    Dns(DnsResult),
    Traceroute(TracerouteResult),
}

#[derive(Debug, Clone)]
pub struct IcmpResult {
    pub rtt: Duration,
    pub ttl: u8,
    pub sequence: u16,
    pub packet_size: u16,
    pub dscp: u8,
    pub duplicate: bool,
    pub reordered: bool,
}

#[derive(Debug, Clone)]
pub struct TcpResult {
    pub connect_time: Duration,
    pub rtt: Option<Duration>,
    pub mss: Option<u16>,
    pub window_scale: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct DnsResult {
    pub query_time: Duration,
    pub answers: Vec<String>,
    pub server: String,
    pub protocol: String,
    pub query_type: String,
    pub response_code: u16,
}

#[derive(Debug, Clone)]
pub struct TracerouteResult {
    pub hops: Vec<TracerouteHop>,
    pub total_hops: usize,
    pub complete: bool,
    pub protocol: String,
}

#[derive(Debug, Clone)]
pub struct TracerouteHop {
    pub hop_number: u8,
    pub addresses: Vec<IpAddr>,
    pub rtts: Vec<Duration>,
    pub loss_count: u32,
    pub sent_count: u32,
    pub asn: Option<u32>,
    pub name: Option<String>,
}

// DSCP values
pub const DSCP_CS0: u8 = 0x00;
pub const DSCP_EF: u8 = 0x2E;  // Expedited Forwarding
pub const DSCP_AF41: u8 = 0x22; // Assured Forwarding 41
pub const DSCP_CS1: u8 = 0x08;
pub const DSCP_CS6: u8 = 0x30;