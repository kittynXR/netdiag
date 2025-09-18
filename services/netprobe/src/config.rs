use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Config {
    pub version: String,
    pub deployment: Deployment,
    pub sites: Vec<Site>,
    pub timesync: TimeSync,
    pub targets: Targets,
    pub schedules: Schedules,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Deployment {
    pub name: String,
    pub timezone: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Site {
    pub id: String,
    pub role: String,
    pub location: Option<String>,
    pub agents: Vec<Agent>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Agent {
    pub id: String,
    pub interface: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TimeSync {
    pub ntp: NtpConfig,
    pub ptp: PtpConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NtpConfig {
    pub enabled: bool,
    pub servers: Vec<String>,
    pub required_accuracy_ms: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PtpConfig {
    pub enabled: bool,
    pub interface: String,
    pub domain: u8,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Targets {
    pub streaming: StreamingTargets,
    pub reference: ReferenceTargets,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StreamingTargets {
    pub twitch: Option<TwitchConfig>,
    pub youtube: Option<YoutubeConfig>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TwitchConfig {
    pub enabled: bool,
    pub auto_discover_best: bool,
    pub protocols: Vec<String>,
    pub ingest_servers: Vec<String>,
    pub api_endpoints: Vec<String>,
    pub test_stream_key: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct YoutubeConfig {
    pub enabled: bool,
    pub rtmp_servers: Vec<String>,
    pub hls_endpoints: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReferenceTargets {
    pub dns: Vec<DnsTarget>,
    pub cdn: Vec<CdnTarget>,
    pub speed_test: Vec<SpeedTestTarget>,
    pub isp_control: Vec<IspControlTarget>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DnsTarget {
    pub name: String,
    pub ips: Vec<String>,
    pub protocols: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CdnTarget {
    pub name: String,
    pub endpoints: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SpeedTestTarget {
    pub name: String,
    pub endpoint: String,
    pub protocols: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IspControlTarget {
    pub name: String,
    pub ip: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Schedules {
    pub icmp_ping: IcmpSchedule,
    pub paris_trace: ParisTraceSchedule,
    pub ttl_probe: TtlProbeSchedule,
    pub dns_test: DnsTestSchedule,
    pub http_timing: HttpTimingSchedule,
    pub tcp_quality: TcpQualitySchedule,
    pub twamp: Option<TwampSchedule>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IcmpSchedule {
    #[serde(with = "humantime_serde")]
    pub interval: Duration,
    #[serde(with = "humantime_serde")]
    pub timeout: Duration,
    pub packet_sizes: Vec<u16>,
    pub dscp: Vec<String>,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ParisTraceSchedule {
    #[serde(with = "humantime_serde")]
    pub interval: Duration,
    pub cycles: u16,
    pub packet_size: u16,
    pub protocols: Vec<String>,
    pub flow_id_algo: String,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TtlProbeSchedule {
    #[serde(with = "humantime_serde")]
    pub interval: Duration,
    pub ttl_values: Vec<u8>,
    pub packet_size: u16,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DnsTestSchedule {
    #[serde(with = "humantime_serde")]
    pub interval: Duration,
    #[serde(with = "humantime_serde")]
    pub timeout: Duration,
    pub queries: Vec<String>,
    pub test_domains: Vec<String>,
    pub parallel_queries: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HttpTimingSchedule {
    #[serde(with = "humantime_serde")]
    pub interval: Duration,
    pub methods: Vec<String>,
    pub h2_enabled: bool,
    pub h3_enabled: bool,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TcpQualitySchedule {
    pub interval: String,
    pub connections: u32,
    #[serde(with = "humantime_serde")]
    pub test_duration: Duration,
    pub metrics: Vec<String>,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TwampSchedule {
    pub enabled: bool,
    #[serde(with = "humantime_serde")]
    pub interval: Duration,
    pub packet_count: u32,
    pub packet_size: u16,
    pub mode: String,
    pub targets: Vec<String>,
}

impl Config {
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self> {
        let contents = std::fs::read_to_string(path)?;
        let config: Config = serde_yaml::from_str(&contents)?;

        // Validate version
        if !config.version.starts_with("1.") {
            anyhow::bail!("Unsupported config version: {}", config.version);
        }

        Ok(config)
    }

    pub fn get_local_site(&self) -> Option<&Site> {
        self.sites.iter().find(|s| s.role == "edge")
    }

    pub fn get_all_targets(&self) -> Vec<(String, String)> {
        let mut targets = Vec::new();

        // Streaming targets
        if let Some(twitch) = &self.targets.streaming.twitch {
            if twitch.enabled {
                for server in &twitch.ingest_servers {
                    targets.push((format!("streaming.twitch.{}", server), server.clone()));
                }
            }
        }

        // Reference DNS
        for dns in &self.targets.reference.dns {
            for ip in &dns.ips {
                targets.push((format!("reference.dns.{}", dns.name), ip.clone()));
            }
        }

        // CDN endpoints
        for cdn in &self.targets.reference.cdn {
            for endpoint in &cdn.endpoints {
                targets.push((format!("reference.cdn.{}", cdn.name), endpoint.clone()));
            }
        }

        // ISP control
        for isp in &self.targets.reference.isp_control {
            targets.push((format!("reference.isp.{}", isp.name), isp.ip.clone()));
        }

        targets
    }
}