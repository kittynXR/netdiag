use prometheus::{
    register_gauge_vec, register_histogram_vec, register_int_counter_vec, register_int_gauge_vec,
    Encoder, GaugeVec, HistogramVec, IntCounterVec, IntGaugeVec, TextEncoder,
};
use std::sync::Arc;
use warp::{Filter, Rejection, Reply};

pub struct MetricsRegistry {
    // ICMP metrics
    pub icmp_rtt_ms: HistogramVec,
    pub icmp_jitter_ms: GaugeVec,
    pub icmp_loss_percent: GaugeVec,
    pub icmp_duplicate_percent: GaugeVec,
    pub icmp_reorder_percent: GaugeVec,
    pub icmp_packets_sent: IntCounterVec,
    pub icmp_packets_received: IntCounterVec,

    // MTR/Traceroute metrics
    pub mtr_hop_rtt_avg_ms: GaugeVec,
    pub mtr_hop_rtt_best_ms: GaugeVec,
    pub mtr_hop_rtt_worst_ms: GaugeVec,
    pub mtr_hop_rtt_stdev_ms: GaugeVec,
    pub mtr_hop_loss_percent: GaugeVec,
    pub mtr_hop_packets_sent: IntCounterVec,
    pub mtr_route_hash: IntGaugeVec,
    pub mtr_route_changed: IntCounterVec,

    // Traceroute metrics
    pub trace_hop_count: IntGaugeVec,
    pub trace_hop_rtt_ms: GaugeVec,
    pub trace_hop_timeout: IntCounterVec,
    pub trace_asymmetric_path: IntGaugeVec,

    // TCP metrics
    pub tcp_connect_time_ms: HistogramVec,
    pub tcp_rtt_ms: GaugeVec,
    pub tcp_rtt_variance_ms: GaugeVec,

    // DNS metrics
    pub dns_query_time_ms: HistogramVec,
    pub dns_query_success: IntCounterVec,
    pub dns_query_failure: IntCounterVec,

    // TWAMP metrics (when enabled)
    pub twamp_one_way_delay_ms: GaugeVec,
    pub twamp_clock_offset_ms: GaugeVec,

    // Baseline metrics
    pub baseline_rtt_p50_ms: GaugeVec,
    pub baseline_rtt_p95_ms: GaugeVec,
    pub baseline_rtt_mad_ms: GaugeVec, // Median Absolute Deviation

    // Meta metrics
    pub probe_duration_ms: HistogramVec,
    pub probe_errors: IntCounterVec,
}

impl MetricsRegistry {
    pub fn new() -> Self {
        let icmp_rtt_buckets = vec![
            1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 40.0, 50.0, 75.0, 100.0, 150.0, 200.0, 300.0, 500.0,
            1000.0,
        ];

        let dns_buckets = vec![
            1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0,
        ];

        let tcp_connect_buckets = vec![
            10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0,
        ];

        let probe_duration_buckets = vec![
            10.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0, 10000.0,
        ];

        Self {
            // ICMP metrics
            icmp_rtt_ms: register_histogram_vec!(
                "netdiag_icmp_rtt_ms",
                "ICMP round-trip time in milliseconds",
                &["target", "target_type", "packet_size", "dscp", "ip_version"],
                icmp_rtt_buckets.clone()
            )
            .unwrap(),

            icmp_jitter_ms: register_gauge_vec!(
                "netdiag_icmp_jitter_ms",
                "ICMP jitter (RTT variation) in milliseconds",
                &["target", "target_type", "packet_size", "dscp"]
            )
            .unwrap(),

            icmp_loss_percent: register_gauge_vec!(
                "netdiag_icmp_loss_percent",
                "ICMP packet loss percentage",
                &["target", "target_type", "packet_size", "dscp"]
            )
            .unwrap(),

            icmp_duplicate_percent: register_gauge_vec!(
                "netdiag_icmp_duplicate_percent",
                "ICMP duplicate packet percentage",
                &["target", "target_type", "packet_size", "dscp"]
            )
            .unwrap(),

            icmp_reorder_percent: register_gauge_vec!(
                "netdiag_icmp_reorder_percent",
                "ICMP packet reordering percentage",
                &["target", "target_type", "packet_size", "dscp"]
            )
            .unwrap(),

            icmp_packets_sent: register_int_counter_vec!(
                "netdiag_icmp_packets_sent_total",
                "Total ICMP packets sent",
                &["target", "target_type", "packet_size", "dscp"]
            )
            .unwrap(),

            icmp_packets_received: register_int_counter_vec!(
                "netdiag_icmp_packets_received_total",
                "Total ICMP packets received",
                &["target", "target_type", "packet_size", "dscp"]
            )
            .unwrap(),

            // MTR metrics
            mtr_hop_rtt_avg_ms: register_gauge_vec!(
                "netdiag_mtr_hop_rtt_avg_ms",
                "MTR average RTT per hop in milliseconds",
                &["target", "hop", "hop_ip", "hop_name", "asn"]
            )
            .unwrap(),

            mtr_hop_rtt_best_ms: register_gauge_vec!(
                "netdiag_mtr_hop_rtt_best_ms",
                "MTR best RTT per hop in milliseconds",
                &["target", "hop", "hop_ip", "hop_name", "asn"]
            )
            .unwrap(),

            mtr_hop_rtt_worst_ms: register_gauge_vec!(
                "netdiag_mtr_hop_rtt_worst_ms",
                "MTR worst RTT per hop in milliseconds",
                &["target", "hop", "hop_ip", "hop_name", "asn"]
            )
            .unwrap(),

            mtr_hop_rtt_stdev_ms: register_gauge_vec!(
                "netdiag_mtr_hop_rtt_stdev_ms",
                "MTR RTT standard deviation per hop in milliseconds",
                &["target", "hop", "hop_ip", "hop_name", "asn"]
            )
            .unwrap(),

            mtr_hop_loss_percent: register_gauge_vec!(
                "netdiag_mtr_hop_loss_percent",
                "MTR packet loss percentage per hop",
                &["target", "hop", "hop_ip", "hop_name", "asn"]
            )
            .unwrap(),

            mtr_hop_packets_sent: register_int_counter_vec!(
                "netdiag_mtr_hop_packets_sent_total",
                "Total packets sent per hop",
                &["target", "hop", "hop_ip"]
            )
            .unwrap(),

            mtr_route_hash: register_int_gauge_vec!(
                "netdiag_mtr_route_hash",
                "Hash of the current route to target",
                &["target", "protocol"]
            )
            .unwrap(),

            mtr_route_changed: register_int_counter_vec!(
                "netdiag_mtr_route_changed_total",
                "Count of route changes detected",
                &["target", "protocol"]
            )
            .unwrap(),

            // Traceroute metrics
            trace_hop_count: register_int_gauge_vec!(
                "netdiag_trace_hop_count",
                "Number of hops to reach target",
                &["target", "protocol"]
            )
            .unwrap(),

            trace_hop_rtt_ms: register_gauge_vec!(
                "netdiag_trace_hop_rtt_ms",
                "Traceroute RTT per hop in milliseconds",
                &["target", "hop", "hop_ip", "protocol"]
            )
            .unwrap(),

            trace_hop_timeout: register_int_counter_vec!(
                "netdiag_trace_hop_timeout_total",
                "Traceroute timeouts per hop",
                &["target", "hop", "protocol"]
            )
            .unwrap(),

            trace_asymmetric_path: register_int_gauge_vec!(
                "netdiag_trace_asymmetric_path",
                "Indicates if forward and reverse paths differ (1=asymmetric, 0=symmetric)",
                &["target"]
            )
            .unwrap(),

            // TCP metrics
            tcp_connect_time_ms: register_histogram_vec!(
                "netdiag_tcp_connect_time_ms",
                "TCP connection establishment time in milliseconds",
                &["target", "port"],
                tcp_connect_buckets
            )
            .unwrap(),

            tcp_rtt_ms: register_gauge_vec!(
                "netdiag_tcp_rtt_ms",
                "TCP round-trip time in milliseconds",
                &["target", "port"]
            )
            .unwrap(),

            tcp_rtt_variance_ms: register_gauge_vec!(
                "netdiag_tcp_rtt_variance_ms",
                "TCP RTT variance in milliseconds",
                &["target", "port"]
            )
            .unwrap(),

            // DNS metrics
            dns_query_time_ms: register_histogram_vec!(
                "netdiag_dns_query_time_ms",
                "DNS query response time in milliseconds",
                &["server", "query_type", "domain", "protocol"],
                dns_buckets
            )
            .unwrap(),

            dns_query_success: register_int_counter_vec!(
                "netdiag_dns_query_success_total",
                "Total successful DNS queries",
                &["server", "query_type", "protocol"]
            )
            .unwrap(),

            dns_query_failure: register_int_counter_vec!(
                "netdiag_dns_query_failure_total",
                "Total failed DNS queries",
                &["server", "query_type", "protocol", "reason"]
            )
            .unwrap(),

            // TWAMP metrics
            twamp_one_way_delay_ms: register_gauge_vec!(
                "netdiag_twamp_one_way_delay_ms",
                "TWAMP one-way delay measurement in milliseconds",
                &["source", "target", "direction"]
            )
            .unwrap(),

            twamp_clock_offset_ms: register_gauge_vec!(
                "netdiag_twamp_clock_offset_ms",
                "Estimated clock offset between TWAMP endpoints in milliseconds",
                &["source", "target"]
            )
            .unwrap(),

            // Baseline metrics
            baseline_rtt_p50_ms: register_gauge_vec!(
                "netdiag_baseline_rtt_p50_ms",
                "Baseline RTT 50th percentile in milliseconds",
                &["target", "window"]
            )
            .unwrap(),

            baseline_rtt_p95_ms: register_gauge_vec!(
                "netdiag_baseline_rtt_p95_ms",
                "Baseline RTT 95th percentile in milliseconds",
                &["target", "window"]
            )
            .unwrap(),

            baseline_rtt_mad_ms: register_gauge_vec!(
                "netdiag_baseline_rtt_mad_ms",
                "Baseline RTT Median Absolute Deviation in milliseconds",
                &["target", "window"]
            )
            .unwrap(),

            // Meta metrics
            probe_duration_ms: register_histogram_vec!(
                "netdiag_probe_duration_ms",
                "Time taken to complete probe in milliseconds",
                &["probe_type", "target"],
                probe_duration_buckets
            )
            .unwrap(),

            probe_errors: register_int_counter_vec!(
                "netdiag_probe_errors_total",
                "Total probe errors by type",
                &["probe_type", "target", "error_type"]
            )
            .unwrap(),
        }
    }
}

pub async fn start_metrics_server(
    addr: std::net::SocketAddr,
    _metrics: Arc<MetricsRegistry>,
) -> Result<(), Box<dyn std::error::Error>> {
    let metrics_route = warp::path!("metrics")
        .and(warp::get())
        .and_then(metrics_handler);

    let health_route = warp::path!("health")
        .and(warp::get())
        .map(|| warp::reply::json(&serde_json::json!({"status": "healthy"})));

    let routes = metrics_route.or(health_route);

    warp::serve(routes).run(addr).await;
    Ok(())
}

async fn metrics_handler() -> Result<impl Reply, Rejection> {
    let encoder = TextEncoder::new();
    let metric_families = prometheus::gather();
    let mut buffer = vec![];

    encoder
        .encode(&metric_families, &mut buffer)
        .map_err(|_| warp::reject())?;

    Ok(warp::reply::with_header(
        buffer,
        "Content-Type",
        encoder.format_type(),
    ))
}