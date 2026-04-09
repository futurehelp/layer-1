#!/usr/bin/env bash
set -euo pipefail

# ============================================================
# Test RPC Endpoints
# Run this while the dev node is running
# ============================================================

RPC="http://localhost:${RPC_PORT:-8545}"

# You must replace PRIVATE_KEY with the one printed when the node starts
PRIVATE_KEY="${PRIVATE_KEY:-}"

if [ -z "$PRIVATE_KEY" ]; then
    echo "Usage: PRIVATE_KEY=0x... ./scripts/test-rpc.sh"
    echo ""
    echo "Copy the private key from the dev node output"
    exit 1
fi

echo "=== L1 Tests ==="
echo ""

echo "1. Get block number:"
curl -s -X POST "$RPC" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"eth_blockNumber","params":[],"id":1}' | python3 -m json.tool
echo ""

echo "2. Send a transfer on L1:"
# First, get the address from the private key
RESULT=$(curl -s -X POST "$RPC" -H "Content-Type: application/json" \
  -d "{\"jsonrpc\":\"2.0\",\"method\":\"eth_sendTransaction\",\"params\":[{\"to\":\"0x0000000000000000000000000000000000000001\",\"value\":1000,\"privateKey\":\"$PRIVATE_KEY\"}],\"id\":2}")
echo "$RESULT" | python3 -m json.tool
TX_HASH=$(echo "$RESULT" | python3 -c "import sys,json; print(json.load(sys.stdin).get('result',''))" 2>/dev/null || echo "")
echo ""

echo "3. Wait for block..."
sleep 3

echo "4. Get latest block:"
curl -s -X POST "$RPC" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"eth_getBlockByNumber","params":["latest"],"id":3}' | python3 -m json.tool
echo ""

if [ -n "$TX_HASH" ]; then
    CLEAN_HASH=$(echo "$TX_HASH" | sed 's/^0x//')
    echo "5. Get transaction receipt:"
    curl -s -X POST "$RPC" -H "Content-Type: application/json" \
      -d "{\"jsonrpc\":\"2.0\",\"method\":\"eth_getTransactionReceipt\",\"params\":[\"$TX_HASH\"],\"id\":4}" | python3 -m json.tool
    echo ""
fi

echo ""
echo "=== L2 Tests ==="
echo ""

echo "6. Create L2 chain:"
L2_RESULT=$(curl -s -X POST "$RPC" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"l2_createChain","params":[{"name":"test-private-chain"}],"id":5}')
echo "$L2_RESULT" | python3 -m json.tool
L2_CHAIN_ID=$(echo "$L2_RESULT" | python3 -c "import sys,json; print(json.load(sys.stdin).get('result',{}).get('chainId',''))" 2>/dev/null || echo "")
echo ""

echo "7. List L2 chains:"
curl -s -X POST "$RPC" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"l2_listChains","params":[],"id":6}' | python3 -m json.tool
echo ""

if [ -n "$L2_CHAIN_ID" ]; then
    echo "8. Send L2 transaction (chain $L2_CHAIN_ID):"
    curl -s -X POST "$RPC" -H "Content-Type: application/json" \
      -d "{\"jsonrpc\":\"2.0\",\"method\":\"l2_sendTransaction\",\"params\":[{\"chainId\":$L2_CHAIN_ID,\"to\":\"0x0000000000000000000000000000000000000002\",\"value\":500,\"privateKey\":\"$PRIVATE_KEY\"}],\"id\":7}" | python3 -m json.tool
    echo ""

    echo "9. Submit L2 batch to L1 (settlement):"
    curl -s -X POST "$RPC" -H "Content-Type: application/json" \
      -d "{\"jsonrpc\":\"2.0\",\"method\":\"l2_submitBatch\",\"params\":[{\"chainId\":$L2_CHAIN_ID,\"privateKey\":\"$PRIVATE_KEY\"}],\"id\":8}" | python3 -m json.tool
    echo ""

    echo "10. Wait for L1 settlement block..."
    sleep 3

    echo "11. Get latest L1 block (should contain settlement tx):"
    curl -s -X POST "$RPC" -H "Content-Type: application/json" \
      -d '{"jsonrpc":"2.0","method":"eth_getBlockByNumber","params":["latest"],"id":9}' | python3 -m json.tool
    echo ""

    echo "12. Get L2 chain info:"
    curl -s -X POST "$RPC" -H "Content-Type: application/json" \
      -d "{\"jsonrpc\":\"2.0\",\"method\":\"l2_getChainInfo\",\"params\":[$L2_CHAIN_ID],\"id\":10}" | python3 -m json.tool
    echo ""
fi

echo "=== All tests complete ==="
