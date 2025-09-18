use prometheus::{
    register_gauge_vec, register_histogram_vec, register_int_counter_vec, Encoder, GaugeVec,
    HistogramVec, IntCounterVec, TextEncoder,
};
use std::sync::Arc;
use warp::{Filter, Rejection, Reply};

pub struct MetricsRegistry {
    // RTMP metrics
    pub rtmp_connect_time_ms: HistogramVec,
    pub rtmp_handshake_time_ms: HistogramVec,
    pub rtmp_upload_bandwidth_mbps: GaugeVec,
    pub rtmp_upload_stability_score: GaugeVec,
    pub rtmp_buffer_health: GaugeVec,
    pub rtmp_dropped_frames: IntCounterVec,
    pub rtmp_stream_delay_ms: GaugeVec,

    // TCP quality metrics
    pub tcp_rtt_ms: GaugeVec,
    pub tcp_rtt_variance_ms: GaugeVec,
    pub tcp_retransmits: IntCounterVec,
    pub tcp_out_of_order: IntCounterVec,
    pub tcp_window_scale: GaugeVec,
    pub tcp_congestion_events: IntCounterVec,

    // HTTP/HTTPS metrics
    pub http_dns_lookup_ms: HistogramVec,
    pub http_tcp_connect_ms: HistogramVec,
    pub http_tls_handshake_ms: HistogramVec,
    pub http_first_byte_ms: HistogramVec,
    pub http_download_time_ms: HistogramVec,
    pub http_total_time_ms: HistogramVec,
    pub http_response_code: IntCounterVec,

    // HTTP/2 specific
    pub h2_streams_active: GaugeVec,
    pub h2_window_size: GaugeVec,
    pub h2_ping_rtt_ms: GaugeVec,

    // HTTP/3 (QUIC) specific
    pub h3_handshake_time_ms: HistogramVec,
    pub h3_0rtt_success: IntCounterVec,
    pub h3_migration_count: IntCounterVec,
    pub h3_loss_recovery_ms: HistogramVec,

    // HLS specific
    pub hls_segment_download_time_ms: HistogramVec,
    pub hls_playlist_age_seconds: GaugeVec,
    pub hls_buffer_seconds: GaugeVec,
    pub hls_bitrate_switches: IntCounterVec,

    // General streaming health
    pub stream_health_score: GaugeVec,
    pub stream_connection_failures: IntCounterVec,
    pub probe_duration_ms: HistogramVec,
    pub probe_errors: IntCounterVec,
}

impl MetricsRegistry {
    pub fn new() -> Self {
        let connect_buckets = vec![
            10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0,
        ];

        let http_timing_buckets = vec![
            5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0,
        ];

        Self {
            // RTMP metrics
            rtmp_connect_time_ms: register_histogram_vec!(
                "netdiag_rtmp_connect_time_ms",
                "RTMP connection establishment time in milliseconds",
                &["server", "ingest"],
                connect_buckets.clone()
            )
            .unwrap(),

            rtmp_handshake_time_ms: register_histogram_vec!(
                "netdiag_rtmp_handshake_time_ms",
                "RTMP handshake completion time in milliseconds",
                &["server", "ingest"],
                connect_buckets.clone()
            )
            .unwrap(),

            rtmp_upload_bandwidth_mbps: register_gauge_vec!(
                "netdiag_rtmp_upload_bandwidth_mbps",
                "RTMP upload bandwidth in Mbps",
                &["server", "ingest"]
            )
            .unwrap(),

            rtmp_upload_stability_score: register_gauge_vec!(
                "netdiag_rtmp_upload_stability_score",
                "RTMP upload stability score (0-100)",
                &["server", "ingest"]
            )
            .unwrap(),

            rtmp_buffer_health: register_gauge_vec!(
                "netdiag_rtmp_buffer_health",
                "RTMP buffer health percentage",
                &["server", "ingest"]
            )
            .unwrap(),

            rtmp_dropped_frames: register_int_counter_vec!(
                "netdiag_rtmp_dropped_frames_total",
                "Total RTMP frames dropped",
                &["server", "ingest", "reason"]
            )
            .unwrap(),

            rtmp_stream_delay_ms: register_gauge_vec!(
                "netdiag_rtmp_stream_delay_ms",
                "RTMP stream delay in milliseconds",
                &["server", "ingest"]
            )
            .unwrap(),

            // TCP quality metrics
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

            tcp_retransmits: register_int_counter_vec!(
                "netdiag_tcp_retransmits_total",
                "Total TCP retransmissions",
                &["target", "port"]
            )
            .unwrap(),

            tcp_out_of_order: register_int_counter_vec!(
                "netdiag_tcp_out_of_order_total",
                "Total TCP out-of-order packets",
                &["target", "port"]
            )
            .unwrap(),

            tcp_window_scale: register_gauge_vec!(
                "netdiag_tcp_window_scale",
                "TCP window scale factor",
                &["target", "port"]
            )
            .unwrap(),

            tcp_congestion_events: register_int_counter_vec!(
                "netdiag_tcp_congestion_events_total",
                "Total TCP congestion events",
                &["target", "port", "type"]
            )
            .unwrap(),

            // HTTP metrics
            http_dns_lookup_ms: register_histogram_vec!(
                "netdiag_http_dns_lookup_ms",
                "HTTP DNS lookup time in milliseconds",
                &["target", "protocol"],
                http_timing_buckets.clone()
            )
            .unwrap(),

            http_tcp_connect_ms: register_histogram_vec!(
                "netdiag_http_tcp_connect_ms",
                "HTTP TCP connection time in milliseconds",
                &["target", "protocol"],
                http_timing_buckets.clone()
            )
            .unwrap(),

            http_tls_handshake_ms: register_histogram_vec!(
                "netdiag_http_tls_handshake_ms",
                "HTTP TLS handshake time in milliseconds",
                &["target", "protocol"],
                http_timing_buckets.clone()
            )
            .unwrap(),

            http_first_byte_ms: register_histogram_vec!(
                "netdiag_http_first_byte_ms",
                "HTTP time to first byte in milliseconds",
                &["target", "protocol"],
                http_timing_buckets.clone()
            )
            .unwrap(),

            http_download_time_ms: register_histogram_vec!(
                "netdiag_http_download_time_ms",
                "HTTP download time in milliseconds",
                &["target", "protocol"],
                http_timing_buckets.clone()
            )
            .unwrap(),

            http_total_time_ms: register_histogram_vec!(
                "netdiag_http_total_time_ms",
                "HTTP total request time in milliseconds",
                &["target", "protocol"],
                http_timing_buckets.clone()
            )
            .unwrap(),

            http_response_code: register_int_counter_vec!(
                "netdiag_http_response_code_total",
                "HTTP response codes",
                &["target", "protocol", "code"]
            )
            .unwrap(),

            // HTTP/2 specific
            h2_streams_active: register_gauge_vec!(
                "netdiag_h2_streams_active",
                "Active HTTP/2 streams",
                &["target"]
            )
            .unwrap(),

            h2_window_size: register_gauge_vec!(
                "netdiag_h2_window_size_bytes",
                "HTTP/2 flow control window size",
                &["target", "type"]
            )
            .unwrap(),

            h2_ping_rtt_ms: register_gauge_vec!(
                "netdiag_h2_ping_rtt_ms",
                "HTTP/2 PING frame RTT in milliseconds",
                &["target"]
            )
            .unwrap(),

            // HTTP/3 specific
            h3_handshake_time_ms: register_histogram_vec!(
                "netdiag_h3_handshake_time_ms",
                "HTTP/3 QUIC handshake time in milliseconds",
                &["target"],
                connect_buckets.clone()
            )
            .unwrap(),

            h3_0rtt_success: register_int_counter_vec!(
                "netdiag_h3_0rtt_success_total",
                "HTTP/3 0-RTT successful connections",
                &["target"]
            )
            .unwrap(),

            h3_migration_count: register_int_counter_vec!(
                "netdiag_h3_migration_count_total",
                "HTTP/3 connection migrations",
                &["target", "reason"]
            )
            .unwrap(),

            h3_loss_recovery_ms: register_histogram_vec!(
                "netdiag_h3_loss_recovery_ms",
                "HTTP/3 loss recovery time in milliseconds",
                &["target"],
                vec![1.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0]
            )
            .unwrap(),

            // HLS specific
            hls_segment_download_time_ms: register_histogram_vec!(
                "netdiag_hls_segment_download_time_ms",
                "HLS segment download time in milliseconds",
                &["server", "quality"],
                http_timing_buckets.clone()
            )
            .unwrap(),

            hls_playlist_age_seconds: register_gauge_vec!(
                "netdiag_hls_playlist_age_seconds",
                "HLS playlist age in seconds",
                &["server"]
            )
            .unwrap(),

            hls_buffer_seconds: register_gauge_vec!(
                "netdiag_hls_buffer_seconds",
                "HLS buffer duration in seconds",
                &["server"]
            )
            .unwrap(),

            hls_bitrate_switches: register_int_counter_vec!(
                "netdiag_hls_bitrate_switches_total",
                "Total HLS bitrate switches",
                &["server", "direction"]
            )
            .unwrap(),

            // General metrics
            stream_health_score: register_gauge_vec!(
                "netdiag_stream_health_score",
                "Overall streaming health score (0-100)",
                &["target", "protocol"]
            )
            .unwrap(),

            stream_connection_failures: register_int_counter_vec!(
                "netdiag_stream_connection_failures_total",
                "Total streaming connection failures",
                &["target", "protocol", "reason"]
            )
            .unwrap(),

            probe_duration_ms: register_histogram_vec!(
                "netdiag_probe_duration_ms",
                "Time taken to complete probe in milliseconds",
                &["probe_type", "target"],
                vec![10.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0, 10000.0]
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