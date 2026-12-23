# =================================================================
# F1R3FLY RUST NODE - LOCAL DEVELOPMENT COMMANDS
# =================================================================
# Run `just` to see all available commands.
# Run `just <command>` to execute a command.
#
# Prerequisites:
#   - Rust toolchain (cargo)
#   - just command runner (included in nix flake)

# Configuration paths
local_dir := justfile_directory() / "run-local"
standalone_conf := local_dir / "conf/standalone.conf"
standalone_genesis := local_dir / "genesis/standalone"
standalone_data := local_dir / "data/standalone"
standalone_signing_record := local_dir / "signing/standalone/record"

# Default recipe - show available commands
default:
    @just --list

# =================================================================
# BUILD
# =================================================================

# Build the Rust node in release mode
build:
    cargo build --release -p node

# Build the Rust node in debug mode (faster compile, slower runtime)
build-debug:
    cargo build -p node

# =================================================================
# TESTS
# =================================================================

# Run workspace tests under the host-wide test lock (defaults to `cargo nextest run`; passes args through)
test *args:
    scripts/ci/run-tests.sh {{args}}

# =================================================================
# TEST COVERAGE
# =================================================================

# Enforce 80% unit-test line coverage (requires cargo-llvm-cov + llvm-tools-preview)
coverage *crates:
    scripts/coverage.sh {{crates}}

# =================================================================
# STANDALONE NODE
# =================================================================

# Setup standalone node data directory (run once before first start)
setup-standalone:
    @echo "Setting up standalone node data directory..."
    mkdir -p {{standalone_data}}/genesis
    cp {{standalone_genesis}}/bonds.txt {{standalone_data}}/genesis/
    cp {{standalone_genesis}}/wallets.txt {{standalone_data}}/genesis/
    @echo "Done. Data directory: {{standalone_data}}"

# Run standalone node locally
run-standalone standalone_private_key=env_var('STANDALONE_PRIVATE_KEY'): build setup-standalone
    @echo "Starting standalone Rust node..."
    @echo "  Config: {{standalone_conf}}"
    @echo "  Data:   {{standalone_data}}"
    @echo ""
    ./target/release/node run -s \
        --config-file={{standalone_conf}} \
        --validator-private-key={{standalone_private_key}} \
        --signing-record-path={{standalone_signing_record}} \
        --host=localhost \
        --no-upnp

# Run standalone node in debug mode (for development)
run-standalone-debug standalone_private_key=env_var('STANDALONE_PRIVATE_KEY'): build-debug setup-standalone
    ./target/debug/node run -s \
        --config-file={{standalone_conf}} \
        --validator-private-key={{standalone_private_key}} \
        --signing-record-path={{standalone_signing_record}} \
        --host=localhost \
        --no-upnp

# Clean standalone node data (fresh start from genesis)
clean-standalone:
    @echo "Removing standalone node data..."
    rm -rf {{standalone_data}}
    @echo "Done. Run 'just setup-standalone' or 'just run-standalone' to reinitialize."

# =================================================================
# DISTRIBUTED OCI TESTBED (EPOCH-009)
# =================================================================
# See docs/vps-cloud-testing.md for prerequisites and full walkthrough.
# Scripts default to dry-run when invoked directly; these Justfile
# recipes always pass --apply because that's the point of using them.

# Provision 2 OCI VPSes (VCN, subnet, security list, 2x arm64 A1.Flex)
vps-up:
    scripts/remote/oci-provision.sh --apply

# Render .env.remote, scp docker tree to both VPSes, start shard
vps-deploy:
    scripts/remote/deploy.sh --apply

# Health check every node (use `just vps-status target=vps1` to narrow)
vps-status target="both":
    scripts/remote/status.sh {{target}}

# Ship a Docker image from local daemon to both VPSes (parallel)
vps-image-push image="us-sanjose-1.ocir.io/axd0qezqa9z3/f1r3fly-rust:latest":
    scripts/remote/image-transfer.sh --apply {{image}}

# Stop containers on both VPSes, then terminate the OCI VPSes themselves
vps-down:
    scripts/remote/teardown.sh --apply
    scripts/remote/oci-destroy.sh --apply --force

# Run a latency benchmark against the shard (local if host="", remote via SSH otherwise)
vps-bench-latency host="" duration="60" rate="2":
    scripts/bench/latency-benchmark.sh --host {{host}} --duration {{duration}} --rate {{rate}} --apply

# =================================================================
# CI MAINTENANCE
# =================================================================

# Re-pin the trusted system-integration harness (updates all pin sites, runs checks)
repin-system-integration sha:
    scripts/repin-system-integration.sh {{sha}}

# Open a dev to master promotion PR from a temporary promote/* branch
promote:
    bash .github/scripts/open-promotion-pr.sh

# Open a master to dev back-merge PR from a temporary backmerge/* branch
backmerge:
    bash .github/scripts/open-backmerge-pr.sh

# Open a ca-canary to ca-release promotion PR from a temporary promote/* branch
ca-promote:
    PROMOTE_SOURCE=ca-canary PROMOTE_TARGET=ca-release bash .github/scripts/open-promotion-pr.sh

# Open a ca-release to ca-canary back-merge PR from a temporary backmerge/* branch
ca-backmerge:
    BACKMERGE_SOURCE=ca-release BACKMERGE_TARGET=ca-canary bash .github/scripts/open-backmerge-pr.sh

# Open an occasional dev to ca-canary sync PR from a temporary ca/sync-* branch
ca-sync:
    BACKMERGE_SOURCE=dev BACKMERGE_TARGET=ca-canary bash .github/scripts/open-backmerge-pr.sh

# Tag the soaked ca-release head as ca-v<version>, for example: just ca-tag 0.5.0-rc.1
ca-tag version:
    bash .github/scripts/tag-ca-release.sh {{version}}

# =================================================================
# HELP
# =================================================================

# Show node CLI help
help:
    ./target/release/node --help 2>/dev/null || cargo run --release -p node -- --help

# Show 'run' subcommand options
run-help:
    ./target/release/node run --help 2>/dev/null || cargo run --release -p node -- run --help
