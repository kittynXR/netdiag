# Build stage
FROM rust:1.81-bookworm AS builder

# Install dependencies
RUN apt-get update && apt-get install -y \
    libssl-dev \
    pkg-config \
    protobuf-compiler \
    && rm -rf /var/lib/apt/lists/*

# Create app directory
WORKDIR /app

# Copy manifests
COPY Cargo.toml Cargo.lock ./

# Copy source code
COPY src ./src
COPY build.rs ./

# Build for release
RUN cargo build --release

# Runtime stage
FROM debian:bookworm-slim

# Install runtime dependencies including iperf3
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    iperf3 \
    iproute2 \
    iputils-ping \
    && rm -rf /var/lib/apt/lists/*

# Create non-root user
RUN useradd -m -u 1000 netdiag

# Copy binary from builder
COPY --from=builder /app/target/release/perftest /usr/local/bin/perftest

# Copy health check probe
RUN apt-get update && apt-get install -y wget && \
    wget -O /bin/grpc_health_probe https://github.com/grpc-ecosystem/grpc-health-probe/releases/download/v0.4.26/grpc_health_probe-linux-amd64 && \
    chmod +x /bin/grpc_health_probe && \
    apt-get remove -y wget && apt-get autoremove -y && \
    rm -rf /var/lib/apt/lists/*

# Set capabilities for ping
RUN setcap cap_net_raw+ep /usr/local/bin/perftest

# Switch to non-root user
USER netdiag

# Expose ports
EXPOSE 9020 9003

# Set entrypoint
ENTRYPOINT ["/usr/local/bin/perftest"]