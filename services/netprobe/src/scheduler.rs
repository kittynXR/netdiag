use crate::config::Config;
use crate::metrics::MetricsRegistry;
use crate::probes::{
    icmp::{IcmpConfig, IcmpProbe},
    Probe, ProbeTarget,
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tokio::time::{interval_at, Instant as TokioInstant};
use tracing::{debug, error, info, warn};

pub struct ProbeScheduler {
    config: Config,
    metrics: Arc<MetricsRegistry>,
    probes: Arc<RwLock<HashMap<String, Box<dyn Probe>>>>,
    targets: Arc<RwLock<Vec<ProbeTarget>>>,
}

impl ProbeScheduler {
    pub fn new(config: Config, metrics: Arc<MetricsRegistry>) -> Self {
        Self {
            config,
            metrics,
            probes: Arc::new(RwLock::new(HashMap::new())),
            targets: Arc::new(RwLock::new(Vec::new())),
        }
    }

    pub async fn initialize(&self) -> Result<(), Box<dyn std::error::Error>> {
        info!("Initializing probe scheduler");

        // Initialize probes
        self.setup_probes().await?;

        // Initialize targets
        self.setup_targets().await?;

        Ok(())
    }

    async fn setup_probes(&self) -> Result<(), Box<dyn std::error::Error>> {
        let mut probes = self.probes.write().await;

        // Setup ICMP probe
        let icmp_config = IcmpConfig {
            timeout: self.config.schedules.icmp_ping.timeout,
            packet_sizes: self.config.schedules.icmp_ping.packet_sizes.clone(),
            dscp_values: self
                .config
                .schedules
                .icmp_ping
                .dscp
                .iter()
                .map(|s| match s.as_str() {
                    "CS0" => 0x00,
                    "EF" => 0x2E,
                    "AF41" => 0x22,
                    "CS1" => 0x08,
                    "CS6" => 0x30,
                    _ => 0x00,
                })
                .collect(),
            count: 5,
            interval: Duration::from_millis(100),
        };

        let icmp_probe = IcmpProbe::new(self.metrics.clone(), icmp_config)?;
        probes.insert("icmp".to_string(), Box::new(icmp_probe));

        info!("Initialized {} probe types", probes.len());
        Ok(())
    }

    async fn setup_targets(&self) -> Result<(), Box<dyn std::error::Error>> {
        let mut targets = self.targets.write().await;

        // Get all configured targets
        for (name, address_str) in self.config.get_all_targets() {
            // Resolve target address
            match tokio::net::lookup_host(&format!("{}:443", address_str))
                .await
                .and_then(|mut addrs| addrs.next().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound)))
            {
                Ok(socket_addr) => {
                    let target_type = if name.starts_with("streaming.") {
                        "streaming"
                    } else if name.starts_with("reference.dns") {
                        "dns"
                    } else if name.starts_with("reference.cdn") {
                        "cdn"
                    } else if name.starts_with("reference.isp") {
                        "isp"
                    } else {
                        "other"
                    };

                    targets.push(ProbeTarget {
                        name: name.clone(),
                        target_type: target_type.to_string(),
                        address: socket_addr.ip(),
                    });

                    debug!("Added target: {} -> {}", name, socket_addr.ip());
                }
                Err(e) => {
                    warn!("Failed to resolve target {}: {}", address_str, e);
                }
            }
        }

        info!("Configured {} targets", targets.len());
        Ok(())
    }

    pub async fn run(self: Arc<Self>) -> Result<(), Box<dyn std::error::Error>> {
        info!("Starting probe scheduler");

        // Initialize probes and targets
        self.initialize().await?;

        // Start scheduled tasks
        let mut tasks = Vec::new();

        // ICMP ping schedule
        let icmp_scheduler = self.clone();
        let icmp_task = tokio::spawn(async move {
            icmp_scheduler
                .run_probe_schedule("icmp", icmp_scheduler.config.schedules.icmp_ping.interval)
                .await;
        });
        tasks.push(icmp_task);

        // TODO: Add other probe schedules (traceroute, DNS, etc.)

        // Wait for all tasks
        for task in tasks {
            if let Err(e) = task.await {
                error!("Probe task failed: {}", e);
            }
        }

        Ok(())
    }

    async fn run_probe_schedule(&self, probe_name: &str, interval: Duration) {
        let start = TokioInstant::now() + Duration::from_secs(1);
        let mut interval = interval_at(start, interval);

        info!(
            "Starting {} probe schedule with interval {:?}",
            probe_name, interval
        );

        loop {
            interval.tick().await;

            // Add jitter to prevent thundering herd
            let jitter = Duration::from_millis(rand::random::<u64>() % 1000);
            tokio::time::sleep(jitter).await;

            let probe_start = Instant::now();
            let mut success_count = 0;
            let mut error_count = 0;

            // Get current probe and targets
            let probes = self.probes.read().await;
            let targets = self.targets.read().await;

            if let Some(probe) = probes.get(probe_name) {
                // Probe each target
                for target in targets.iter() {
                    if should_probe_target(probe_name, target, &self.config) {
                        match probe.probe(target).await {
                            Ok(result) => {
                                success_count += 1;
                                debug!(
                                    "Probe {} to {} completed in {:?}",
                                    probe_name, target.name, result.duration
                                );

                                self.metrics
                                    .probe_duration_ms
                                    .with_label_values(&[probe_name, &target.name])
                                    .observe(result.duration.as_secs_f64() * 1000.0);
                            }
                            Err(e) => {
                                error_count += 1;
                                warn!("Probe {} to {} failed: {}", probe_name, target.name, e);

                                self.metrics
                                    .probe_errors
                                    .with_label_values(&[probe_name, &target.name, &e.to_string()])
                                    .inc();
                            }
                        }
                    }
                }
            }

            let total_duration = probe_start.elapsed();
            info!(
                "Probe cycle {} completed: {} success, {} errors, duration: {:?}",
                probe_name, success_count, error_count, total_duration
            );
        }
    }
}

fn should_probe_target(probe_type: &str, target: &ProbeTarget, config: &Config) -> bool {
    // Check if this probe type should target this specific target
    match probe_type {
        "icmp" => {
            // ICMP probes all targets by default
            config
                .schedules
                .icmp_ping
                .targets
                .contains(&"all".to_string())
                || config
                    .schedules
                    .icmp_ping
                    .targets
                    .iter()
                    .any(|t| target.name.contains(t))
        }
        _ => true,
    }
}

impl Clone for ProbeScheduler {
    fn clone(&self) -> Self {
        Self {
            config: self.config.clone(),
            metrics: self.metrics.clone(),
            probes: self.probes.clone(),
            targets: self.targets.clone(),
        }
    }
}