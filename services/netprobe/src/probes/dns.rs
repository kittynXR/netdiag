use super::{DnsResult, Probe, ProbeData, ProbeError, ProbeResult, ProbeTarget};
use crate::metrics::MetricsRegistry;
use async_trait::async_trait;
use hickory_resolver::config::{ResolverConfig, ResolverOpts};
use hickory_resolver::proto::rr::RecordType;
use hickory_resolver::{AsyncResolver, TokioAsyncResolver};
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::timeout;
use tracing::{debug, error, info, warn};

pub struct DnsProbe {
    metrics: Arc<MetricsRegistry>,
    config: DnsConfig,
    resolvers: Vec<DnsResolver>,
}

#[derive(Clone)]
pub struct DnsConfig {
    pub timeout: Duration,
    pub query_types: Vec<RecordType>,
    pub test_domains: Vec<String>,
    pub parallel_queries: bool,
}

struct DnsResolver {
    name: String,
    resolver: TokioAsyncResolver,
    protocol: String,
}

impl DnsProbe {
    pub async fn new(
        metrics: Arc<MetricsRegistry>,
        config: DnsConfig,
        dns_servers: Vec<DnsServerConfig>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut resolvers = Vec::new();

        for server in dns_servers {
            // Create resolver for each DNS server and protocol
            for protocol in &server.protocols {
                let resolver = match protocol.as_str() {
                    "udp" => Self::create_udp_resolver(&server.ips)?,
                    "tcp" => Self::create_tcp_resolver(&server.ips)?,
                    "doh" => Self::create_doh_resolver(&server.doh_url)?,
                    _ => continue,
                };

                resolvers.push(DnsResolver {
                    name: server.name.clone(),
                    resolver,
                    protocol: protocol.clone(),
                });
            }
        }

        Ok(Self {
            metrics,
            config,
            resolvers,
        })
    }

    fn create_udp_resolver(ips: &[String]) -> Result<TokioAsyncResolver, Box<dyn std::error::Error>> {
        let mut config = ResolverConfig::new();

        for ip_str in ips {
            if let Ok(ip) = IpAddr::from_str(ip_str) {
                let addr = SocketAddr::new(ip, 53);
                config.add_name_server(hickory_resolver::config::NameServerConfig {
                    socket_addr: addr,
                    protocol: hickory_resolver::config::Protocol::Udp,
                    tls_dns_name: None,
                    trust_negative_responses: true,
                    bind_addr: None,
                });
            }
        }

        let opts = ResolverOpts::default();
        Ok(TokioAsyncResolver::tokio(config, opts))
    }

    fn create_tcp_resolver(ips: &[String]) -> Result<TokioAsyncResolver, Box<dyn std::error::Error>> {
        let mut config = ResolverConfig::new();

        for ip_str in ips {
            if let Ok(ip) = IpAddr::from_str(ip_str) {
                let addr = SocketAddr::new(ip, 53);
                config.add_name_server(hickory_resolver::config::NameServerConfig {
                    socket_addr: addr,
                    protocol: hickory_resolver::config::Protocol::Tcp,
                    tls_dns_name: None,
                    trust_negative_responses: true,
                    bind_addr: None,
                });
            }
        }

        let opts = ResolverOpts::default();
        Ok(TokioAsyncResolver::tokio(config, opts))
    }

    fn create_doh_resolver(_doh_url: &Option<String>) -> Result<TokioAsyncResolver, Box<dyn std::error::Error>> {
        // DoH resolver would be implemented here
        // For now, fallback to Cloudflare DoH
        let config = ResolverConfig::cloudflare_https();
        let opts = ResolverOpts::default();
        Ok(TokioAsyncResolver::tokio(config, opts))
    }

    async fn query_dns(
        &self,
        resolver_info: &DnsResolver,
        domain: &str,
        query_type: RecordType,
    ) -> Result<DnsResult, ProbeError> {
        let start = Instant::now();

        let query_result = timeout(
            self.config.timeout,
            resolver_info.resolver.lookup(domain, query_type),
        )
        .await;

        let query_time = start.elapsed();

        match query_result {
            Ok(Ok(lookup)) => {
                // Extract answers
                let answers: Vec<String> = lookup
                    .iter()
                    .map(|rdata| rdata.to_string())
                    .collect();

                // Update metrics
                self.metrics
                    .dns_query_time_ms
                    .with_label_values(&[
                        &resolver_info.name,
                        &query_type.to_string(),
                        domain,
                        &resolver_info.protocol,
                    ])
                    .observe(query_time.as_secs_f64() * 1000.0);

                self.metrics
                    .dns_query_success
                    .with_label_values(&[
                        &resolver_info.name,
                        &query_type.to_string(),
                        &resolver_info.protocol,
                    ])
                    .inc();

                Ok(DnsResult {
                    query_time,
                    answers,
                    server: resolver_info.name.clone(),
                    protocol: resolver_info.protocol.clone(),
                    query_type: query_type.to_string(),
                    response_code: 0, // NOERROR
                })
            }
            Ok(Err(e)) => {
                // DNS resolution failed
                warn!(
                    "DNS query failed for {} ({}): {}",
                    domain, query_type, e
                );

                self.metrics
                    .dns_query_failure
                    .with_label_values(&[
                        &resolver_info.name,
                        &query_type.to_string(),
                        &resolver_info.protocol,
                        "resolution_error",
                    ])
                    .inc();

                Err(ProbeError::Other(format!("DNS resolution failed: {}", e)))
            }
            Err(_) => {
                // Timeout
                self.metrics
                    .dns_query_failure
                    .with_label_values(&[
                        &resolver_info.name,
                        &query_type.to_string(),
                        &resolver_info.protocol,
                        "timeout",
                    ])
                    .inc();

                Err(ProbeError::Timeout)
            }
        }
    }
}

#[async_trait]
impl Probe for DnsProbe {
    async fn probe(&self, target: &ProbeTarget) -> Result<ProbeResult, ProbeError> {
        let start = Instant::now();

        // For DNS probe, we use the first test domain
        // In a real implementation, we might resolve the target itself
        let domain = self.config.test_domains.first()
            .ok_or_else(|| ProbeError::Other("No test domains configured".to_string()))?;

        // Use the first resolver and query type for this probe
        let resolver = self.resolvers.first()
            .ok_or_else(|| ProbeError::Other("No DNS resolvers configured".to_string()))?;

        let query_type = self.config.query_types.first()
            .copied()
            .unwrap_or(RecordType::A);

        let dns_result = self.query_dns(resolver, domain, query_type).await?;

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
            data: ProbeData::Dns(dns_result),
        })
    }

    fn probe_type(&self) -> &str {
        "dns"
    }
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(2),
            query_types: vec![RecordType::A, RecordType::AAAA],
            test_domains: vec![
                "example.com".to_string(),
                "cloudflare.com".to_string(),
            ],
            parallel_queries: true,
        }
    }
}

#[derive(Clone)]
pub struct DnsServerConfig {
    pub name: String,
    pub ips: Vec<String>,
    pub protocols: Vec<String>,
    pub doh_url: Option<String>,
}

// DNS monitoring for continuous resolution testing
pub struct DnsMonitor {
    probe: DnsProbe,
    metrics: Arc<MetricsRegistry>,
}

impl DnsMonitor {
    pub fn new(probe: DnsProbe, metrics: Arc<MetricsRegistry>) -> Self {
        Self { probe, metrics }
    }

    pub async fn run_continuous(&self) {
        info!("Starting continuous DNS monitoring");

        loop {
            // Test all configured domains against all resolvers
            for resolver in &self.probe.resolvers {
                for domain in &self.probe.config.test_domains {
                    for query_type in &self.probe.config.query_types {
                        match self.probe.query_dns(resolver, domain, *query_type).await {
                            Ok(result) => {
                                debug!(
                                    "DNS query successful: {} {} via {} ({}): {} answers in {:?}",
                                    domain,
                                    query_type,
                                    resolver.name,
                                    resolver.protocol,
                                    result.answers.len(),
                                    result.query_time
                                );
                            }
                            Err(e) => {
                                warn!(
                                    "DNS query failed: {} {} via {} ({}): {}",
                                    domain,
                                    query_type,
                                    resolver.name,
                                    resolver.protocol,
                                    e
                                );
                            }
                        }
                    }
                }
            }

            // Sleep between rounds
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    }
}