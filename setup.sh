#!/bin/bash
set -euo pipefail

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

# Print functions
print_header() {
    echo -e "${BLUE}===================================================${NC}"
    echo -e "${BLUE}$1${NC}"
    echo -e "${BLUE}===================================================${NC}"
}

print_success() {
    echo -e "${GREEN}✓ $1${NC}"
}

print_warning() {
    echo -e "${YELLOW}⚠ $1${NC}"
}

print_error() {
    echo -e "${RED}✗ $1${NC}"
}

print_info() {
    echo -e "${BLUE}ℹ $1${NC}"
}

# Main setup function
main() {
    print_header "NetDiag Setup - Industrial Network Diagnostics"

    # Check prerequisites
    check_prerequisites

    # Check network environment
    check_network

    # Check time synchronization
    check_time_sync

    # Setup directories
    setup_directories

    # Generate certificates for mTLS
    generate_certificates

    # Auto-discover network configuration
    discover_network_config

    # Validate configuration
    validate_config

    # Pull Docker images
    pull_docker_images

    # Start the stack
    start_stack

    # Wait for services to be healthy
    wait_for_healthy

    # Create initial baseline
    create_baseline

    # Show summary
    show_summary
}

check_prerequisites() {
    print_header "Checking Prerequisites"

    # Check Docker
    if ! command -v docker &> /dev/null; then
        print_error "Docker is not installed"
        exit 1
    fi
    print_success "Docker found: $(docker --version)"

    # Check Docker Compose
    if ! command -v docker-compose &> /dev/null && ! docker compose version &> /dev/null; then
        print_error "Docker Compose is not installed"
        exit 1
    fi
    print_success "Docker Compose found"

    # Check for root/sudo if needed for network operations
    if [[ $EUID -ne 0 ]] && ! sudo -n true 2>/dev/null; then
        print_warning "Some operations may require sudo access"
    fi

    # Check available memory
    TOTAL_MEM=$(free -m | awk 'NR==2{print $2}')
    if [ $TOTAL_MEM -lt 4000 ]; then
        print_warning "System has less than 4GB RAM ($TOTAL_MEM MB). Performance may be affected."
    else
        print_success "Memory check passed: ${TOTAL_MEM}MB available"
    fi

    # Check kernel capabilities
    if [ -f /proc/sys/net/core/rmem_max ]; then
        RMEM_MAX=$(cat /proc/sys/net/core/rmem_max)
        if [ $RMEM_MAX -lt 268435456 ]; then
            print_warning "Kernel network buffer may be too small. Consider increasing net.core.rmem_max"
        fi
    fi
}

check_network() {
    print_header "Checking Network Environment"

    # Get primary network interface
    PRIMARY_IFACE=$(ip route | grep default | awk '{print $5}' | head -n1)
    if [ -n "$PRIMARY_IFACE" ]; then
        print_success "Primary network interface: $PRIMARY_IFACE"

        # Get IP address
        IP_ADDR=$(ip -4 addr show $PRIMARY_IFACE | grep -oP '(?<=inet\s)\d+(\.\d+){3}')
        print_info "IP Address: $IP_ADDR"
    else
        print_error "Could not determine primary network interface"
    fi

    # Check connectivity
    if ping -c 1 -W 2 1.1.1.1 &> /dev/null; then
        print_success "Internet connectivity verified"
    else
        print_error "No internet connectivity detected"
    fi

    # Detect gateway
    GATEWAY=$(ip route | grep default | awk '{print $3}' | head -n1)
    if [ -n "$GATEWAY" ]; then
        print_success "Default gateway: $GATEWAY"
    fi
}

check_time_sync() {
    print_header "Checking Time Synchronization"

    # Check for chrony
    if command -v chronyc &> /dev/null; then
        if chronyc tracking | grep -q "Reference ID"; then
            print_success "Chrony is active and synchronized"
            OFFSET=$(chronyc tracking | grep "System time" | awk '{print $4}')
            print_info "Time offset: ${OFFSET} seconds"
        else
            print_warning "Chrony is installed but not synchronized"
        fi
    elif systemctl is-active --quiet systemd-timesyncd; then
        print_success "systemd-timesyncd is active"
        if timedatectl status | grep -q "synchronized: yes"; then
            print_success "System time is synchronized"
        else
            print_warning "System time is not synchronized"
        fi
    else
        print_error "No time synchronization service found!"
        print_info "Installing chrony is highly recommended for accurate measurements"
    fi
}

setup_directories() {
    print_header "Setting Up Directories"

    # Create required directories
    DIRS=(
        "secrets"
        "certs"
        "data/pcap"
        "data/reports"
        "data/case_bundles"
        "logs"
    )

    for dir in "${DIRS[@]}"; do
        mkdir -p "$dir"
        print_success "Created directory: $dir"
    done

    # Set permissions
    chmod 700 secrets certs
    chmod 755 data logs
}

generate_certificates() {
    print_header "Generating mTLS Certificates"

    if [ -f "certs/ca.crt" ]; then
        print_info "Certificates already exist, skipping generation"
        return
    fi

    # Generate CA key and certificate
    openssl genrsa -out certs/ca.key 4096 2>/dev/null
    openssl req -new -x509 -days 3650 -key certs/ca.key -out certs/ca.crt \
        -subj "/C=US/ST=State/L=City/O=NetDiag/CN=NetDiag-CA" 2>/dev/null

    print_success "Generated CA certificate"

    # Generate server certificates for each service
    for service in netprobe streamprobe perftest packetanalyzer; do
        openssl genrsa -out certs/${service}.key 2048 2>/dev/null
        openssl req -new -key certs/${service}.key -out certs/${service}.csr \
            -subj "/C=US/ST=State/L=City/O=NetDiag/CN=${service}" 2>/dev/null
        openssl x509 -req -days 365 -in certs/${service}.csr -CA certs/ca.crt \
            -CAkey certs/ca.key -CAcreateserial -out certs/${service}.crt 2>/dev/null
        rm certs/${service}.csr
        print_success "Generated certificate for ${service}"
    done
}

discover_network_config() {
    print_header "Auto-Discovering Network Configuration"

    # Try to detect modem/router
    MODEM_IPS=("192.168.100.1" "192.168.1.1" "10.0.0.1" "192.168.0.1")
    DETECTED_MODEM=""

    for ip in "${MODEM_IPS[@]}"; do
        if ping -c 1 -W 1 $ip &> /dev/null; then
            print_success "Found device at $ip"
            DETECTED_MODEM=$ip

            # Try to detect device type
            if curl -s -m 2 http://$ip | grep -qi "docsis\|cable\|modem"; then
                print_info "Detected cable modem at $ip"
            elif curl -s -m 2 http://$ip | grep -qi "fiber\|ont\|gpon"; then
                print_info "Detected fiber ONT at $ip"
            elif curl -s -m 2 http://$ip | grep -qi "dsl\|adsl\|vdsl"; then
                print_info "Detected DSL modem at $ip"
            fi
            break
        fi
    done

    # Discover DNS servers
    DNS_SERVERS=$(grep "^nameserver" /etc/resolv.conf | awk '{print $2}' | tr '\n' ' ')
    if [ -n "$DNS_SERVERS" ]; then
        print_success "Detected DNS servers: $DNS_SERVERS"
    fi

    # Update config.yaml with discovered values if needed
    if [ -n "$DETECTED_MODEM" ] && [ -f "config.yaml" ]; then
        print_info "Updating config.yaml with discovered modem IP"
        # Note: In production, use proper YAML parser
        sed -i.bak "s|url: \"http://192.168.100.1/\"|url: \"http://${DETECTED_MODEM}/\"|" config.yaml
    fi
}

validate_config() {
    print_header "Validating Configuration"

    if [ ! -f "config.yaml" ]; then
        print_error "config.yaml not found!"
        exit 1
    fi

    # Basic YAML validation
    if command -v yq &> /dev/null; then
        if yq eval . config.yaml &> /dev/null; then
            print_success "config.yaml is valid YAML"
        else
            print_error "config.yaml has syntax errors"
            exit 1
        fi
    else
        print_warning "yq not found, skipping YAML validation"
    fi

    # Check version
    if grep -q 'version: "1.1"' config.yaml; then
        print_success "Configuration version 1.1 confirmed"
    else
        print_error "Unsupported configuration version"
        exit 1
    fi

    # Create default modem password if not exists
    if [ ! -f "secrets/modem_pass.txt" ]; then
        echo "admin" > secrets/modem_pass.txt
        chmod 600 secrets/modem_pass.txt
        print_info "Created default modem password file (please update!)"
    fi
}

pull_docker_images() {
    print_header "Pulling Docker Images"

    print_info "This may take a few minutes on first run..."

    if docker-compose pull 2>/dev/null || docker compose pull 2>/dev/null; then
        print_success "Docker images pulled successfully"
    else
        print_warning "Some images could not be pulled (may need to be built)"
    fi
}

start_stack() {
    print_header "Starting NetDiag Stack"

    # Start core services first
    print_info "Starting core services..."
    if docker-compose up -d victoria-metrics vmagent 2>/dev/null || \
       docker compose up -d victoria-metrics vmagent 2>/dev/null; then
        print_success "Core metrics services started"
    else
        print_error "Failed to start core services"
        exit 1
    fi

    # Wait a bit for metrics services
    sleep 5

    # Start remaining services
    print_info "Starting monitoring services..."
    if docker-compose up -d 2>/dev/null || docker compose up -d 2>/dev/null; then
        print_success "All services started"
    else
        print_error "Failed to start some services"
    fi
}

wait_for_healthy() {
    print_header "Waiting for Services to be Healthy"

    SERVICES=("victoria-metrics" "grafana" "netprobe")
    MAX_WAIT=300  # 5 minutes
    ELAPSED=0

    while [ $ELAPSED -lt $MAX_WAIT ]; do
        ALL_HEALTHY=true

        for service in "${SERVICES[@]}"; do
            if docker ps --filter "name=netdiag-${service}" --filter "health=healthy" | grep -q netdiag-${service}; then
                print_success "${service} is healthy"
            else
                ALL_HEALTHY=false
                print_info "Waiting for ${service}..."
            fi
        done

        if [ "$ALL_HEALTHY" = true ]; then
            print_success "All services are healthy!"
            break
        fi

        sleep 10
        ELAPSED=$((ELAPSED + 10))
    done

    if [ $ELAPSED -ge $MAX_WAIT ]; then
        print_error "Timeout waiting for services to be healthy"
        docker-compose ps || docker compose ps
    fi
}

create_baseline() {
    print_header "Creating Initial Baseline"

    print_info "Running initial network tests..."

    # Give probes time to start collecting data
    sleep 30

    # Run quick test
    if docker-compose exec -T netprobe-cli netdiag test all --quick 2>/dev/null; then
        print_success "Initial baseline created"
    else
        print_info "Baseline will be created as data is collected"
    fi
}

show_summary() {
    print_header "Setup Complete!"

    echo ""
    print_success "NetDiag is now running"
    echo ""
    echo "📊 Grafana Dashboard: http://localhost:3000"
    echo "   Username: admin"
    echo "   Password: admin (change on first login)"
    echo ""
    echo "📈 Metrics API: http://localhost:8428"
    echo ""
    echo "🔧 Useful commands:"
    echo "   netdiag status    - Check service status"
    echo "   netdiag test all  - Run comprehensive tests"
    echo "   netdiag report    - Generate ISP report"
    echo ""
    echo "📖 Documentation: see CLAUDE.md"
    echo ""

    # Create netdiag CLI wrapper
    cat > netdiag << 'EOF'
#!/bin/bash
docker-compose exec -T netdiag-cli netdiag "$@" 2>/dev/null || \
docker compose exec -T netdiag-cli netdiag "$@" 2>/dev/null || \
echo "Error: netdiag CLI container not running. Use './setup.sh' to start."
EOF
    chmod +x netdiag
    print_info "Created 'netdiag' CLI wrapper"
}

# Error handler
error_handler() {
    print_error "Setup failed on line $1"
    exit 1
}

trap 'error_handler $LINENO' ERR

# Run main function
main "$@"