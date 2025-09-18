# Build a lightweight CLI container
FROM alpine:3.19

# Install required tools
RUN apk add --no-cache \
    docker-cli \
    docker-compose \
    curl \
    jq \
    python3 \
    py3-pip \
    bash \
    coreutils

# Install Python dependencies for CLI
RUN pip3 install --break-system-packages \
    click==8.1.7 \
    requests==2.31.0 \
    pyyaml==6.0.1 \
    tabulate==0.9.0 \
    rich==13.7.0

# Create non-root user
RUN adduser -D -u 1000 netdiag

# Create CLI script
COPY netdiag /usr/local/bin/netdiag
RUN chmod +x /usr/local/bin/netdiag

# Switch to non-root user
USER netdiag

# Set working directory
WORKDIR /app

# Default entrypoint
ENTRYPOINT ["/usr/local/bin/netdiag"]