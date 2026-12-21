#!/bin/bash
# Gas Benchmarking Script for PredictIQ Contract
# Tests CPU and memory limits with various market sizes
#
# Usage:
#   ./gas_benchmark.sh [--cpu-threshold <instructions>] [--mem-threshold <bytes>]
#
# Environment overrides:
#   CONTRACT_ID, NETWORK, ADMIN_SECRET
#   RPC_URL         RPC endpoint used for simulation; must serve NETWORK
#   CPU_THRESHOLD   Max CPU instructions per operation (default 100000000)
#   MEM_THRESHOLD   Max memory bytes per operation (default 41943040)
# Command-line flags take precedence over the environment.
#
# Requirements:
#   - soroban CLI >= 21.5 (needs `contract invoke --build-only`), curl, jq
#   - An RPC server whose simulateTransaction result includes `cost`. Newer RPC
#     releases, including the public testnet endpoint, no longer return it; use
#     a local network running an older release. Without it this script FAILS.
#
# Expected output format:
#   `soroban contract invoke --build-only` prints one base64 transaction envelope
#   on stdout. Simulating it must return JSON-RPC containing:
#     {"result":{"cost":{"cpuInsns":"1234567","memBytes":"234567"}, ...}}
#
# Exit status: 0 if every operation was measured within its thresholds; non-zero
# if a command fails, a figure is missing, or a threshold is exceeded.

set -euo pipefail

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

echo "=========================================="
echo "PredictIQ Gas Benchmarking Suite"
echo "=========================================="
echo ""

# Configuration
CONTRACT_ID="${CONTRACT_ID:-CDUMMYCONTRACTIDFORLOCALTESTING}"
NETWORK="${NETWORK:-testnet}"
ADMIN_SECRET="${ADMIN_SECRET:-SXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX}"

RPC_URL="${RPC_URL:-https://soroban-testnet.stellar.org}"
CPU_THRESHOLD="${CPU_THRESHOLD:-100000000}"
MEM_THRESHOLD="${MEM_THRESHOLD:-41943040}"

fail() {
    echo -e "${RED}✗ $1${NC}" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --cpu-threshold) CPU_THRESHOLD="${2:-}"; shift 2 || fail "$1 needs a value" ;;
        --mem-threshold) MEM_THRESHOLD="${2:-}"; shift 2 || fail "$1 needs a value" ;;
        *) fail "Unknown argument: $1" ;;
    esac
done

[[ "$CPU_THRESHOLD" =~ ^[1-9][0-9]*$ ]] || fail "Invalid CPU threshold: '$CPU_THRESHOLD'"
[[ "$MEM_THRESHOLD" =~ ^[1-9][0-9]*$ ]] || fail "Invalid memory threshold: '$MEM_THRESHOLD'"

for tool in soroban curl jq; do
    command -v "$tool" >/dev/null 2>&1 || fail "Required tool not found: $tool"
done

FAILURES=0
SUMMARY=()

# Build the contract
echo -e "${YELLOW}Building contract...${NC}"
cd "$(dirname "$0")/.."
cargo build --target wasm32-unknown-unknown --release
echo -e "${GREEN}✓ Build complete${NC}"
echo ""

# Deploy contract (if needed)
echo -e "${YELLOW}Deploying contract...${NC}"
WASM_PATH="../../target/wasm32-unknown-unknown/release/predict_iq.wasm"

if [ -f "$WASM_PATH" ]; then
    # Install the contract
    WASM_HASH=$(soroban contract install \
        --wasm "$WASM_PATH" \
        --network "$NETWORK" 2>&1 | tail -n 1)
    
    echo "WASM Hash: $WASM_HASH"
    
    # Deploy the contract
    CONTRACT_ID=$(soroban contract deploy \
        --wasm-hash "$WASM_HASH" \
        --network "$NETWORK" 2>&1 | tail -n 1)
    
    echo -e "${GREEN}✓ Contract deployed: $CONTRACT_ID${NC}"
else
    echo -e "${RED}✗ WASM file not found${NC}"
    exit 1
fi
echo ""

# Initialize contract
echo -e "${YELLOW}Initializing contract...${NC}"
soroban contract invoke \
    --id "$CONTRACT_ID" \
    --network "$NETWORK" \
    -- initialize \
    --admin "$ADMIN_SECRET" \
    --base_fee 100
echo -e "${GREEN}✓ Contract initialized${NC}"
echo ""

# Benchmark function
# Usage: benchmark_operation <operation> <description> [contract args...]
benchmark_operation() {
    local operation=$1
    local description=$2
    shift 2
    local envelope request response cpu mem line status="PASS"
    local invoke=(soroban contract invoke
        --id "$CONTRACT_ID"
        --network "$NETWORK"
        --source "$ADMIN_SECRET")

    echo -e "${YELLOW}Benchmarking: $description${NC}"

    # Simulate first: the simulation result carries the metered resources.
    envelope=$("${invoke[@]}" --build-only -- "$operation" "$@") \
        || fail "$description: could not build the transaction"
    request=$(jq -n --arg tx "$envelope" \
        '{jsonrpc: "2.0", id: 1, method: "simulateTransaction", params: {transaction: $tx}}')
    response=$(curl -sS --fail --max-time 60 -H 'Content-Type: application/json' \
        -d "$request" "$RPC_URL") || fail "$description: simulation request failed"

    cpu=$(jq -r '.result.cost.cpuInsns? // empty' <<<"$response" 2>/dev/null) || cpu=""
    mem=$(jq -r '.result.cost.memBytes? // empty' <<<"$response" 2>/dev/null) || mem=""
    # A failed simulation can report zero cost, so check for errors first.
    if jq -e '.error // .result.error' <<<"$response" >/dev/null 2>&1; then
        echo "$response" >&2
        fail "$description: simulation returned an error"
    fi
    if ! [[ "$cpu" =~ ^[1-9][0-9]*$ && "$mem" =~ ^[1-9][0-9]*$ ]]; then
        echo "$response" >&2
        fail "$description: CPU/memory figures unavailable in the simulation result"
    fi

    if [ "$cpu" -gt "$CPU_THRESHOLD" ] || [ "$mem" -gt "$MEM_THRESHOLD" ]; then
        status="FAIL"
        FAILURES=$((FAILURES + 1))
    fi
    line="$status  $description: CPU $cpu / $CPU_THRESHOLD instructions, memory $mem / $MEM_THRESHOLD bytes"
    SUMMARY+=("$line")
    echo "$line"

    # Submit it so later operations see the resulting state.
    "${invoke[@]}" -- "$operation" "$@" || fail "$description: invocation failed"
    echo ""
}

# Test 1: Create market with 10 outcomes
echo "=========================================="
echo "Test 1: Small Market (10 outcomes)"
echo "=========================================="
benchmark_operation "create_market" "Create 10-outcome market" \
    --creator "$ADMIN_SECRET" \
    --description 'Test Market 10' \
    --options '["A","B","C","D","E","F","G","H","I","J"]' \
    --deadline 1735689600 \
    --resolution_deadline 1735776000

# Test 2: Create market with 50 outcomes
echo "=========================================="
echo "Test 2: Medium Market (50 outcomes)"
echo "=========================================="
OUTCOMES_50='['
for i in {1..50}; do
    OUTCOMES_50+="\"Option$i\""
    if [ $i -lt 50 ]; then
        OUTCOMES_50+=","
    fi
done
OUTCOMES_50+=']'

benchmark_operation "create_market" "Create 50-outcome market" \
    --creator "$ADMIN_SECRET" \
    --description 'Test Market 50' \
    --options "$OUTCOMES_50" \
    --deadline 1735689600 \
    --resolution_deadline 1735776000

# Test 3: Create market with 100 outcomes (max)
echo "=========================================="
echo "Test 3: Large Market (100 outcomes)"
echo "=========================================="
OUTCOMES_100='['
for i in {1..100}; do
    OUTCOMES_100+="\"Option$i\""
    if [ $i -lt 100 ]; then
        OUTCOMES_100+=","
    fi
done
OUTCOMES_100+=']'

benchmark_operation "create_market" "Create 100-outcome market" \
    --creator "$ADMIN_SECRET" \
    --description 'Test Market 100' \
    --options "$OUTCOMES_100" \
    --deadline 1735689600 \
    --resolution_deadline 1735776000

# Test 4: Place multiple bets
echo "=========================================="
echo "Test 4: Multiple Bet Placement"
echo "=========================================="
for i in {1..10}; do
    echo "Placing bet $i..."
    benchmark_operation "place_bet" "Place bet $i" \
        --bettor "$ADMIN_SECRET" \
        --market_id 1 \
        --outcome 0 \
        --amount 1000
done

# Test 5: Resolve market and measure gas
echo "=========================================="
echo "Test 5: Market Resolution"
echo "=========================================="
benchmark_operation "resolve_market" "Resolve market with winner" \
    --market_id 1 \
    --winning_outcome 0

# Test 6: Get resolution metrics
echo "=========================================="
echo "Test 6: Resolution Metrics"
echo "=========================================="
benchmark_operation "get_resolution_metrics" "Get resolution metrics" \
    --market_id 1 \
    --outcome 0

# Summary
echo "=========================================="
echo "Benchmark Summary (measured / threshold)"
echo "=========================================="
printf '%s\n' "${SUMMARY[@]}"
echo ""

if [ "$FAILURES" -gt 0 ]; then
    fail "$FAILURES operation(s) exceeded their thresholds"
fi
echo -e "${GREEN}✓ All ${#SUMMARY[@]} operations within thresholds${NC}"
