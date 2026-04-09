# Monad L1 + Private L2 Blockchain

A Monad-inspired L1 blockchain with private L2 chain support, built in Rust.

## Features

- **Parallel Execution**: Rayon-based optimistic parallel transaction execution with conflict detection
- **MonadBFT-Inspired Consensus**: Leader rotation, block production, finality
- **Private L2 Chains**: Create isolated L2 chains that settle state roots to L1
- **JSON-RPC**: Ethereum-compatible RPC + L2 management endpoints
- **P2P Networking**: libp2p with gossipsub for block/tx propagation
- **Ed25519 Cryptography**: Transaction signing and verification

## Quick Start

### Prerequisites

- Rust 1.75+ (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`)
- macOS or Linux

### Build

```bash
cargo build --release
```

### Run Dev Node (Fastest Way to Test)

```bash
cargo run --release -p monad-node -- dev
```

This starts a single-node testnet with:
- Auto-generated validator keypair
- Pre-funded test accounts
- 2-second block time
- RPC on `http://localhost:8545`

The node prints the validator private key and test account keys on startup. Copy the private key for testing.

### Generate Keys

```bash
cargo run --release -p monad-node -- keygen
```

## Testing L1 + L2

### Step 1: Start the dev node

```bash
cargo run --release -p monad-node -- dev --block-time 2000
```

Copy the `Private Key` from the output (e.g., `0xabc123...`).

### Step 2: Test with curl

In another terminal, set your private key and run:

```bash
export PRIVATE_KEY=0x<your-key-from-step-1>
```

#### Check L1 block number

```bash
curl -s -X POST http://localhost:8545 -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"eth_blockNumber","params":[],"id":1}'
```

#### Send an L1 transfer

```bash
curl -s -X POST http://localhost:8545 -H "Content-Type: application/json" \
  -d "{\"jsonrpc\":\"2.0\",\"method\":\"eth_sendTransaction\",\"params\":[{\"to\":\"0x0000000000000000000000000000000000000001\",\"value\":1000,\"privateKey\":\"$PRIVATE_KEY\"}],\"id\":2}"
```

#### Create a private L2 chain

```bash
curl -s -X POST http://localhost:8545 -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"l2_createChain","params":[{"name":"my-private-chain"}],"id":3}'
```

Note the `chainId` from the response (e.g., `100`).

#### Send an L2 transaction

```bash
curl -s -X POST http://localhost:8545 -H "Content-Type: application/json" \
  -d "{\"jsonrpc\":\"2.0\",\"method\":\"l2_sendTransaction\",\"params\":[{\"chainId\":100,\"to\":\"0x0000000000000000000000000000000000000002\",\"value\":500,\"privateKey\":\"$PRIVATE_KEY\"}],\"id\":4}"
```

#### Settle L2 batch to L1

```bash
curl -s -X POST http://localhost:8545 -H "Content-Type: application/json" \
  -d "{\"jsonrpc\":\"2.0\",\"method\":\"l2_submitBatch\",\"params\":[{\"chainId\":100,\"privateKey\":\"$PRIVATE_KEY\"}],\"id\":5}"
```

This executes all pending L2 txs, computes the L2 state root, and submits a settlement transaction to L1.

#### View L1 block (with settlement tx)

```bash
# Wait a few seconds for the next block
curl -s -X POST http://localhost:8545 -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"eth_getBlockByNumber","params":["latest"],"id":6}'
```

#### Check L2 chain info

```bash
curl -s -X POST http://localhost:8545 -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"l2_getChainInfo","params":[100],"id":7}'
```

### Step 3: Run the full test script

```bash
PRIVATE_KEY=0x<key> ./scripts/test-rpc.sh
```

## Run Tests

```bash
cargo test
```

## Multi-Node Testnet

### Generate 3 validator keys

```bash
cargo run --release -p monad-node -- keygen  # Repeat 3 times
```

### Start 3 nodes

```bash
# Terminal 1
cargo run --release -p monad-node -- run --rpc-port 8545 --p2p-port 30303 --private-key 0x<key1>

# Terminal 2
cargo run --release -p monad-node -- run --rpc-port 8546 --p2p-port 30304 --private-key 0x<key2> \
  --boot-peers /ip4/127.0.0.1/tcp/30303

# Terminal 3
cargo run --release -p monad-node -- run --rpc-port 8547 --p2p-port 30305 --private-key 0x<key3> \
  --boot-peers /ip4/127.0.0.1/tcp/30303
```

Nodes discover each other via mDNS on localhost and sync blocks via gossipsub.

## Architecture

```
crates/
├── core/       — Shared types (Block, Transaction, Account, Address, H256, U256)
├── crypto/     — Ed25519 signing, keccak256 hashing, key management
├── state/      — In-memory state DB with Merkle root computation
├── execution/  — Parallel transaction execution engine
├── consensus/  — MonadBFT-inspired block production
├── network/    — libp2p P2P networking (gossipsub + mDNS)
├── rpc/        — JSON-RPC server (eth_* + l2_* methods)
├── l2/         — L2 chain manager with batch settlement
└── node/       — Main binary, CLI, node orchestration
```

## RPC Methods

### L1 (Ethereum-compatible)
| Method | Description |
|--------|-------------|
| `eth_blockNumber` | Current block height |
| `eth_getBalance` | Account balance |
| `eth_sendTransaction` | Send transfer (with privateKey) |
| `eth_sendRawTransaction` | Send signed transaction |
| `eth_getBlockByNumber` | Get block by number |
| `eth_getTransactionReceipt` | Get tx receipt |

### L2 Management
| Method | Description |
|--------|-------------|
| `l2_createChain` | Create a new private L2 chain |
| `l2_listChains` | List all L2 chains |
| `l2_sendTransaction` | Send tx on an L2 chain |
| `l2_getBalance` | Get balance on an L2 chain |
| `l2_submitBatch` | Execute L2 txs and settle state root to L1 |
| `l2_getChainInfo` | Get L2 chain details |
