#!/usr/bin/env bash
set -euo pipefail

# ============================================================
# Local Testnet Launcher
# Starts a single dev node with auto-funded accounts
# ============================================================

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
RPC_PORT="${RPC_PORT:-8545}"
BLOCK_TIME="${BLOCK_TIME:-2000}"

echo "========================================"
echo "  Building monad-node..."
echo "========================================"
cd "$PROJECT_DIR"
cargo build --release 2>&1

BINARY="$PROJECT_DIR/target/release/monad-node"

if [ ! -f "$BINARY" ]; then
    echo "ERROR: Binary not found at $BINARY"
    exit 1
fi

echo ""
echo "========================================"
echo "  Starting Dev Node"
echo "  RPC: http://localhost:$RPC_PORT"
echo "  Block time: ${BLOCK_TIME}ms"
echo "========================================"
echo ""

exec "$BINARY" dev --rpc-port "$RPC_PORT" --block-time "$BLOCK_TIME"
