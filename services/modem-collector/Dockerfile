# Build stage
FROM golang:1.21-bookworm AS builder

# Create app directory
WORKDIR /app

# Copy go mod files
COPY go.mod go.sum ./

# Download dependencies
RUN go mod download

# Copy source code
COPY . .

# Build the application
RUN CGO_ENABLED=0 GOOS=linux go build -a -installsuffix cgo -o modem-collector .

# Runtime stage
FROM alpine:latest

# Install ca-certificates for HTTPS
RUN apk --no-cache add ca-certificates

# Create non-root user
RUN addgroup -g 1000 netdiag && \
    adduser -u 1000 -G netdiag -D netdiag

# Copy binary from builder
COPY --from=builder /app/modem-collector /usr/local/bin/modem-collector

# Switch to non-root user
USER netdiag

# Expose metrics port
EXPOSE 9005

# Set entrypoint
ENTRYPOINT ["/usr/local/bin/modem-collector"]