# NetDiag - Industrial-Grade Network Diagnostics Stack

## Project Overview

NetDiag is a comprehensive network diagnostics and monitoring system designed for industrial-grade accuracy, particularly focused on streaming performance, ISP troubleshooting, and last-mile network analysis.

### Key Features

- **Accurate Measurements**: ICMP/TCP/UDP probes, Paris traceroute, HTTP/2+3 timing, TWAMP light
- **Multi-Vantage Correlation**: Edge and cloud agents with cross-correlation
- **Last-Mile Telemetry**: DOCSIS/GPON/DSL device integration
- **Packet Capture**: Triggered PCAP-NG capture with anonymization
- **SLO Monitoring**: Multi-window burn-rate alerts for reliability
- **ISP-Ready Reports**: Professional PDF bundles with evidence

## Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                     User Interface Layer                     │
├─────────────────┬───────────────┬───────────────┬──────────┤
│   Web Dashboard │   CLI Tools   │   API Access  │  Alerts  │
│    (Grafana)    │  (netdiag)    │   (REST/WS)   │ (Multi)  │
└────────┬────────┴───────┬───────┴───────┬───────┴────┬─────┘
         │                │               │            │
┌────────▼────────────────▼───────────────▼────────────▼─────┐
│                    Data Processing Layer                     │
├─────────────────┬──────────────┬────────────┬──────────────┤
│ VictoriaMetrics │   vmalert    │   Loki      │   Reporter  │
│  (Time-Series)  │ (SLO Alerts) │   (Logs)    │  (PDF Gen)  │
└────────┬────────┴──────┬───────┴─────┬──────┴──────┬───────┘
         │               │             │             │
┌────────▼───────────────▼─────────────▼─────────────▼───────┐
│                    Data Collection Layer                     │
├────────────┬─────────────┬──────────────┬─────────────────┤
│  netprobe  │ streamprobe │   perftest   │ packetanalyzer │
│   (Rust)   │   (Rust)    │  (Rust/Go)   │  (Rust+eBPF)   │
├────────────┼─────────────┼──────────────┼─────────────────┤
│ICMP/TCP/UDP│RTMP/HLS/H2/3│iperf3/RRUL  │ AF_PACKET/BPF   │
└────────────┴─────────────┴──────────────┴─────────────────┘
```

## Service Components

### Core Probes (Rust)

#### netprobe
- **Purpose**: Network path analysis and quality measurement
- **Features**:
  - ICMP ping with multiple packet sizes and DSCP marking
  - Paris traceroute (avoiding ECMP artifacts)
  - TTL-scoped segmentation
  - TCP/UDP endpoint probing
  - TWAMP light for one-way delay
- **Metrics**: RTT, jitter, loss, reordering, route stability

#### streamprobe
- **Purpose**: Streaming-specific performance monitoring
- **Features**:
  - RTMP session testing
  - HLS segment monitoring
  - HTTP/2 and HTTP/3 timing comparison
  - TCP quality metrics
  - Optional OBS WebSocket integration
- **Metrics**: Connect time, buffer health, dropped frames, retransmits

#### perftest
- **Purpose**: Bandwidth and performance testing
- **Features**:
  - iperf3 orchestration
  - RRUL/Flent integration
  - Bufferbloat detection
  - Rate-limiting aware
- **Metrics**: Throughput, loaded latency, packet loss under load

#### packetanalyzer
- **Purpose**: Deep packet inspection and capture
- **Features**:
  - eBPF-based capture (aya framework)
  - AF_PACKET ring buffer
  - BPF filters with snaplen 96
  - Triggered freeze on alerts
  - CryptoPan anonymization
- **Output**: PCAP-NG files with JSON metadata

### Support Services

#### modem-collector (Go)
- **Purpose**: Last-mile device telemetry
- **Features**:
  - DOCSIS cable modem stats
  - GPON/ONT optical metrics
  - DSL line parameters
  - Event log parsing
- **Drivers**: HTTP/SNMP pluggable

#### reporter (Python)
- **Purpose**: Report generation and case bundles
- **Features**:
  - Query metrics from VictoriaMetrics
  - Jinja2 template rendering
  - PDF generation (WeasyPrint)
  - Evidence bundle creation
- **Output**: ZIP with PDF, PCAP, CSV, logs

## Configuration

### Schema Version 1.1

```yaml
version: "1.1"
deployment:
  name: "home-network"
  timezone: "America/New_York"

sites:
  - id: "home"
    role: "edge"
    agents:
      - id: "home-probe-1"
        capabilities: ["icmp","tcp","udp","pcap","twamp-reflector"]

targets:
  streaming:
    twitch:
      auto_discover_best: true
      protocols: ["rtmp","hls","quic"]

schedules:
  icmp_ping:
    interval: "2s"
    sizes: [64,256,1024,1460]
    dscp: ["CS0","EF"]
```

## Metrics

### Naming Convention

All metrics follow the pattern: `netdiag_<probe>_<measurement>_<unit>`

Examples:
- `netdiag_icmp_rtt_ms`
- `netdiag_tcp_retransmits_total`
- `netdiag_http_total_time_ms`

### Key SLIs

1. **Latency**: `netdiag_http_total_time_ms` (p95)
2. **Packet Loss**: `netdiag_icmp_loss_percent`
3. **Jitter**: `netdiag_icmp_jitter_ms` (p95)
4. **Route Stability**: `netdiag_mtr_route_changed`
5. **TCP Quality**: `netdiag_tcp_retransmits_total`

## Security

### mTLS Between Services
- Self-signed CA for development
- Certificate rotation support
- Mutual authentication required

### Container Security
- Minimal privileges (NET_RAW/NET_ADMIN only where needed)
- Rootless containers where possible
- Resource limits enforced
- No secrets in environment variables

### Supply Chain
- Images pinned by digest
- Signed with cosign
- SBOM generated with syft
- Regular vulnerability scanning

## Development Workflow

### Building Services

```bash
# Build all services
docker-compose build

# Build specific service
docker-compose build netprobe

# Run tests
docker-compose run --rm netprobe cargo test
```

### Local Development

```bash
# Start stack
./setup.sh

# Watch logs
docker-compose logs -f netprobe

# Run CLI
./netdiag status
```

### Testing Strategy

1. **Unit Tests**: Service-specific logic
2. **Integration Tests**: Docker compose with tc netem
3. **Golden Tests**: PDF report snapshots
4. **Performance Tests**: Resource usage validation

## Operations

### Deployment

```bash
# Initial setup
./setup.sh

# Validate configuration
netdiag config validate

# Start monitoring
netdiag start
```

### Monitoring

- Grafana dashboards auto-provisioned
- Prometheus metrics on `:9090/metrics`
- Health checks on service ports
- Log aggregation in Loki

### Troubleshooting

Common issues:
1. **High cardinality**: Check vmagent relabeling
2. **Clock drift**: Verify chrony status
3. **Packet drops**: Check ring buffer sizing
4. **Route changes**: Review BGP/routing logs

## CLI Reference

```bash
# Core commands
netdiag start              # Start monitoring
netdiag stop               # Stop monitoring
netdiag status             # Component health

# Testing
netdiag test all           # Run all tests
netdiag test streaming     # Streaming-specific
netdiag test reverse       # Inbound tests

# Analysis
netdiag analyze --last 1h  # Recent analysis
netdiag slo show          # SLO status
netdiag capture freeze     # Save packet ring

# Reporting
netdiag report isp --last 24h
netdiag device poll        # Force telemetry update
```

## Performance Tuning

### Network Stack
```bash
# Increase ring buffer
net.core.rmem_max = 268435456
net.core.wmem_max = 268435456

# Disable offloading for accuracy
ethtool -K eth0 gro off
ethtool -K eth0 tso off
```

### Container Resources
- CPU pinning for packet capture
- Memory limits per service
- Dedicated cores for eBPF

## Roadmap

### Phase 1 (Current)
- Core probe implementation
- Basic reporting
- Docker compose deployment

### Phase 2
- Kubernetes support
- Multi-site federation
- ML-based anomaly detection

### Phase 3
- BGP integration
- RPKI validation
- Streaming protocol extensions