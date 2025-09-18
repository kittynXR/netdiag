# NetDiag - Network Diagnostics Stack

Industrial-grade network diagnostics for streaming, ISP troubleshooting, and performance analysis.

## Quick Start

```bash
# One-command setup
./setup.sh

# Check status
netdiag status

# View dashboard
open http://localhost:3000
```

## Features

- 🎯 **Accurate Measurements**: Sub-millisecond precision with clock discipline
- 🌐 **Multi-Vantage**: Correlate metrics from edge and cloud agents
- 📊 **Streaming Focus**: RTMP, HLS, HTTP/2+3 monitoring
- 🔍 **Deep Analysis**: Packet capture with eBPF, Paris traceroute
- 📈 **SLO Tracking**: Multi-window burn-rate alerting
- 📄 **ISP Reports**: Professional PDF bundles with evidence

## Documentation

- [CLAUDE.md](CLAUDE.md) - Architecture and development guide
- [Configuration](docs/configuration.md) - Config schema reference
- [Metrics](docs/metrics.md) - All metrics explained
- [Troubleshooting](docs/troubleshooting.md) - Common issues

## Requirements

- Docker & Docker Compose
- Linux with NET_RAW/NET_ADMIN capabilities
- Chrony for time synchronization
- 4GB RAM minimum, 8GB recommended

## License

MIT