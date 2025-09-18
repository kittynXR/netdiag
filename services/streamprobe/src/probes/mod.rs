pub mod http;
pub mod rtmp;

use crate::metrics::MetricsRegistry;
use anyhow::Result;
use serde_yaml::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{interval_at, Instant};
use tracing::{info, warn};

pub struct StreamProbeScheduler {
    config: Value,
    metrics: Arc<MetricsRegistry>,
}

impl StreamProbeScheduler {
    pub fn new(config: Value, metrics: Arc<MetricsRegistry>) -> Self {
        Self { config, metrics }
    }

    pub async fn run(&self) -> Result<()> {
        info!("Starting stream probe scheduler");

        // Start HTTP timing probes
        let http_scheduler = self.clone();
        let http_task = tokio::spawn(async move {
            if let Err(e) = http_scheduler.run_http_probes().await {
                warn!("HTTP probe error: {}", e);
            }
        });

        // Start RTMP probes if enabled
        let rtmp_scheduler = self.clone();
        let rtmp_task = tokio::spawn(async move {
            if let Err(e) = rtmp_scheduler.run_rtmp_probes().await {
                warn!("RTMP probe error: {}", e);
            }
        });

        // Wait for all tasks
        let _ = tokio::join!(http_task, rtmp_task);

        Ok(())
    }

    async fn run_http_probes(&self) -> Result<()> {
        let interval_secs = self.config["schedules"]["http_timing"]["interval"]
            .as_str()
            .unwrap_or("15s")
            .trim_end_matches('s')
            .parse::<u64>()
            .unwrap_or(15);

        let mut interval = interval_at(
            Instant::now() + Duration::from_secs(1),
            Duration::from_secs(interval_secs),
        );

        info!("Starting HTTP probe schedule with {}s interval", interval_secs);

        loop {
            interval.tick().await;

            // Get streaming targets
            if let Some(twitch_config) = self.config["targets"]["streaming"]["twitch"].as_mapping() {
                if twitch_config["enabled"].as_bool().unwrap_or(false) {
                    for endpoint in twitch_config["api_endpoints"]
                        .as_sequence()
                        .unwrap_or(&Vec::new())
                    {
                        if let Some(endpoint_str) = endpoint.as_str() {
                            let http_probe = http::HttpProbe::new(self.metrics.clone());

                            // Test both H2 and H3 if enabled
                            if self.config["schedules"]["http_timing"]["h2_enabled"]
                                .as_bool()
                                .unwrap_or(true)
                            {
                                match http_probe.probe_http2(endpoint_str).await {
                                    Ok(result) => info!("HTTP/2 probe to {} successful: {:?}", endpoint_str, result),
                                    Err(e) => warn!("HTTP/2 probe to {} failed: {}", endpoint_str, e),
                                }
                            }

                            if self.config["schedules"]["http_timing"]["h3_enabled"]
                                .as_bool()
                                .unwrap_or(true)
                            {
                                match http_probe.probe_http3(endpoint_str).await {
                                    Ok(result) => info!("HTTP/3 probe to {} successful: {:?}", endpoint_str, result),
                                    Err(e) => warn!("HTTP/3 probe to {} failed: {}", endpoint_str, e),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    async fn run_rtmp_probes(&self) -> Result<()> {
        // RTMP probes would be implemented here
        // For now, just sleep
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    }
}

impl Clone for StreamProbeScheduler {
    fn clone(&self) -> Self {
        Self {
            config: self.config.clone(),
            metrics: self.metrics.clone(),
        }
    }
}