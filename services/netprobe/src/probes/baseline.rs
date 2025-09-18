use crate::metrics::MetricsRegistry;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use parking_lot::RwLock;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use tracing::{debug, info, warn};

const WINDOW_1H: usize = 3600;    // 1 hour in seconds
const WINDOW_24H: usize = 86400;  // 24 hours in seconds
const WINDOW_7D: usize = 604800;  // 7 days in seconds

#[derive(Clone)]
pub struct BaselineTracker {
    metrics: Arc<MetricsRegistry>,
    baselines: Arc<RwLock<HashMap<String, TargetBaseline>>>,
}

#[derive(Debug, Clone)]
struct TargetBaseline {
    // Rolling windows of measurements
    window_1h: RollingWindow,
    window_24h: RollingWindow,
    window_7d: RollingWindow,

    // Time-of-day patterns (24 hourly buckets)
    hourly_patterns: [HourlyStats; 24],

    // Last update time
    last_update: DateTime<Utc>,
}

#[derive(Debug, Clone)]
struct RollingWindow {
    values: VecDeque<TimedValue>,
    max_age: Duration,

    // Cached statistics
    cached_p50: Option<f64>,
    cached_p95: Option<f64>,
    cached_mad: Option<f64>,
    cache_time: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
struct TimedValue {
    timestamp: DateTime<Utc>,
    value: f64,
}

#[derive(Debug, Clone, Default)]
struct HourlyStats {
    values: Vec<f64>,
    p50: Option<f64>,
    p95: Option<f64>,
    mad: Option<f64>,
}

impl BaselineTracker {
    pub fn new(metrics: Arc<MetricsRegistry>) -> Self {
        Self {
            metrics,
            baselines: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Record a new measurement for a target
    pub fn record_measurement(&self, target: &str, metric_type: &str, value: f64) {
        let key = format!("{}-{}", target, metric_type);
        let mut baselines = self.baselines.write();

        let baseline = baselines.entry(key.clone()).or_insert_with(|| {
            TargetBaseline::new()
        });

        baseline.add_measurement(value);

        // Update metrics with current baseline values
        self.update_metrics(&key, baseline, "1h", &baseline.window_1h);
        self.update_metrics(&key, baseline, "24h", &baseline.window_24h);
        self.update_metrics(&key, baseline, "7d", &baseline.window_7d);
    }

    /// Get baseline statistics for a target
    pub fn get_baseline(&self, target: &str, metric_type: &str) -> Option<BaselineStats> {
        let key = format!("{}-{}", target, metric_type);
        let baselines = self.baselines.read();

        baselines.get(&key).map(|baseline| {
            BaselineStats {
                p50_1h: baseline.window_1h.get_p50(),
                p95_1h: baseline.window_1h.get_p95(),
                mad_1h: baseline.window_1h.get_mad(),
                p50_24h: baseline.window_24h.get_p50(),
                p95_24h: baseline.window_24h.get_p95(),
                mad_24h: baseline.window_24h.get_mad(),
                p50_7d: baseline.window_7d.get_p50(),
                p95_7d: baseline.window_7d.get_p95(),
                mad_7d: baseline.window_7d.get_mad(),
            }
        })
    }

    /// Check if a value is anomalous compared to baseline
    pub fn is_anomalous(&self, target: &str, metric_type: &str, value: f64) -> AnomalyResult {
        let key = format!("{}-{}", target, metric_type);
        let baselines = self.baselines.read();

        if let Some(baseline) = baselines.get(&key) {
            // Check against multiple windows
            let anomaly_1h = baseline.window_1h.is_anomalous(value);
            let anomaly_24h = baseline.window_24h.is_anomalous(value);
            let anomaly_7d = baseline.window_7d.is_anomalous(value);

            // Check time-of-day pattern
            let hour = Utc::now().hour() as usize;
            let anomaly_hourly = baseline.hourly_patterns[hour].is_anomalous(value);

            AnomalyResult {
                is_anomalous: anomaly_1h || anomaly_24h || anomaly_hourly,
                deviation_1h: anomaly_1h,
                deviation_24h: anomaly_24h,
                deviation_7d: anomaly_7d,
                deviation_hourly: anomaly_hourly,
                score: self.calculate_anomaly_score(value, baseline),
            }
        } else {
            // No baseline yet
            AnomalyResult::default()
        }
    }

    fn update_metrics(&self, key: &str, baseline: &TargetBaseline, window: &str, rolling: &RollingWindow) {
        if let Some(p50) = rolling.get_p50() {
            self.metrics
                .baseline_rtt_p50_ms
                .with_label_values(&[key, window])
                .set(p50);
        }

        if let Some(p95) = rolling.get_p95() {
            self.metrics
                .baseline_rtt_p95_ms
                .with_label_values(&[key, window])
                .set(p95);
        }

        if let Some(mad) = rolling.get_mad() {
            self.metrics
                .baseline_rtt_mad_ms
                .with_label_values(&[key, window])
                .set(mad);
        }
    }

    fn calculate_anomaly_score(&self, value: f64, baseline: &TargetBaseline) -> f64 {
        let mut score = 0.0;
        let mut weight_sum = 0.0;

        // Weight recent data more heavily
        if let Some(mad) = baseline.window_1h.get_mad() {
            if let Some(median) = baseline.window_1h.get_p50() {
                let deviation = (value - median).abs() / (mad + 0.1); // Avoid division by zero
                score += deviation * 0.5;
                weight_sum += 0.5;
            }
        }

        if let Some(mad) = baseline.window_24h.get_mad() {
            if let Some(median) = baseline.window_24h.get_p50() {
                let deviation = (value - median).abs() / (mad + 0.1);
                score += deviation * 0.3;
                weight_sum += 0.3;
            }
        }

        // Time-of-day component
        let hour = Utc::now().hour() as usize;
        if let Some(mad) = baseline.hourly_patterns[hour].mad {
            if let Some(median) = baseline.hourly_patterns[hour].p50 {
                let deviation = (value - median).abs() / (mad + 0.1);
                score += deviation * 0.2;
                weight_sum += 0.2;
            }
        }

        if weight_sum > 0.0 {
            score / weight_sum
        } else {
            0.0
        }
    }
}

impl TargetBaseline {
    fn new() -> Self {
        Self {
            window_1h: RollingWindow::new(Duration::from_secs(WINDOW_1H as u64)),
            window_24h: RollingWindow::new(Duration::from_secs(WINDOW_24H as u64)),
            window_7d: RollingWindow::new(Duration::from_secs(WINDOW_7D as u64)),
            hourly_patterns: Default::default(),
            last_update: Utc::now(),
        }
    }

    fn add_measurement(&mut self, value: f64) {
        let now = Utc::now();

        // Add to rolling windows
        self.window_1h.add_value(value, now);
        self.window_24h.add_value(value, now);
        self.window_7d.add_value(value, now);

        // Add to hourly pattern
        let hour = now.hour() as usize;
        self.hourly_patterns[hour].add_value(value);

        self.last_update = now;
    }
}

impl RollingWindow {
    fn new(max_age: Duration) -> Self {
        Self {
            values: VecDeque::new(),
            max_age,
            cached_p50: None,
            cached_p95: None,
            cached_mad: None,
            cache_time: None,
        }
    }

    fn add_value(&mut self, value: f64, timestamp: DateTime<Utc>) {
        // Remove old values
        let cutoff = timestamp - ChronoDuration::from_std(self.max_age).unwrap();
        self.values.retain(|v| v.timestamp > cutoff);

        // Add new value
        self.values.push_back(TimedValue { timestamp, value });

        // Invalidate cache
        self.cached_p50 = None;
        self.cached_p95 = None;
        self.cached_mad = None;
        self.cache_time = None;
    }

    fn get_p50(&mut self) -> Option<f64> {
        self.update_cache();
        self.cached_p50
    }

    fn get_p95(&mut self) -> Option<f64> {
        self.update_cache();
        self.cached_p95
    }

    fn get_mad(&mut self) -> Option<f64> {
        self.update_cache();
        self.cached_mad
    }

    fn update_cache(&mut self) {
        // Check if cache is still valid
        if let Some(cache_time) = self.cache_time {
            if Utc::now() - cache_time < ChronoDuration::seconds(10) {
                return;
            }
        }

        if self.values.is_empty() {
            return;
        }

        // Extract values and sort
        let mut values: Vec<f64> = self.values.iter().map(|v| v.value).collect();
        values.sort_by(|a, b| a.partial_cmp(b).unwrap());

        // Calculate percentiles
        let len = values.len();
        self.cached_p50 = Some(values[len / 2]);
        self.cached_p95 = Some(values[(len * 95) / 100]);

        // Calculate Median Absolute Deviation (MAD)
        let median = self.cached_p50.unwrap();
        let mut deviations: Vec<f64> = values.iter()
            .map(|v| (v - median).abs())
            .collect();
        deviations.sort_by(|a, b| a.partial_cmp(b).unwrap());
        self.cached_mad = Some(deviations[deviations.len() / 2]);

        self.cache_time = Some(Utc::now());
    }

    fn is_anomalous(&mut self, value: f64) -> bool {
        if let (Some(median), Some(mad)) = (self.get_p50(), self.get_mad()) {
            // Use 3 MADs as threshold (similar to 3 sigma for normal distribution)
            let threshold = 3.0 * mad;
            (value - median).abs() > threshold
        } else {
            false
        }
    }
}

impl HourlyStats {
    fn add_value(&mut self, value: f64) {
        self.values.push(value);

        // Keep only last 30 days of hourly data
        if self.values.len() > 30 {
            self.values.remove(0);
        }

        // Recalculate statistics
        self.update_stats();
    }

    fn update_stats(&mut self) {
        if self.values.is_empty() {
            return;
        }

        let mut sorted = self.values.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());

        let len = sorted.len();
        self.p50 = Some(sorted[len / 2]);
        self.p95 = Some(sorted[(len * 95) / 100]);

        // Calculate MAD
        let median = self.p50.unwrap();
        let mut deviations: Vec<f64> = sorted.iter()
            .map(|v| (v - median).abs())
            .collect();
        deviations.sort_by(|a, b| a.partial_cmp(b).unwrap());
        self.mad = Some(deviations[deviations.len() / 2]);
    }

    fn is_anomalous(&self, value: f64) -> bool {
        if let (Some(median), Some(mad)) = (self.p50, self.mad) {
            let threshold = 3.0 * mad;
            (value - median).abs() > threshold
        } else {
            false
        }
    }
}

#[derive(Debug, Clone)]
pub struct BaselineStats {
    pub p50_1h: Option<f64>,
    pub p95_1h: Option<f64>,
    pub mad_1h: Option<f64>,
    pub p50_24h: Option<f64>,
    pub p95_24h: Option<f64>,
    pub mad_24h: Option<f64>,
    pub p50_7d: Option<f64>,
    pub p95_7d: Option<f64>,
    pub mad_7d: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct AnomalyResult {
    pub is_anomalous: bool,
    pub deviation_1h: bool,
    pub deviation_24h: bool,
    pub deviation_7d: bool,
    pub deviation_hourly: bool,
    pub score: f64,
}