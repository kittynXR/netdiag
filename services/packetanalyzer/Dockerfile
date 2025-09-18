# Build stage
FROM rust:1.81-bookworm AS builder

# Install dependencies including BPF/eBPF tools
RUN apt-get update && apt-get install -y \
    libssl-dev \
    pkg-config \
    protobuf-compiler \
    libpcap-dev \
    libbpf-dev \
    clang \
    llvm \
    && rm -rf /var/lib/apt/lists/*

# Create app directory
WORKDIR /app

# Copy manifests
COPY Cargo.toml Cargo.lock ./

# Copy source code
COPY src ./src
COPY build.rs ./

# Build eBPF programs first
RUN cargo build --release

# Runtime stage
FROM debian:bookworm-slim

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    libpcap0.8 \
    libbpf1 \
    iproute2 \
    && rm -rf /var/lib/apt/lists/*

# Create non-root user (but will need to run as root for eBPF)
RUN useradd -m -u 1000 netdiag

# Copy binary from builder
COPY --from=builder /app/target/release/packetanalyzer /usr/local/bin/packetanalyzer

# Create directories
RUN mkdir -p /data/pcap /var/log/packetanalyzer && \
    chown -R netdiag:netdiag /data/pcap /var/log/packetanalyzer

# Note: This service requires privileged mode and NET_ADMIN capability
# It cannot run as non-root user due to eBPF requirements

# Expose ports
EXPOSE 9030 9004

# Set entrypoint
ENTRYPOINT ["/usr/local/bin/packetanalyzer"]