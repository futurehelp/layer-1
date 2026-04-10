# Monad L1 — High-Performance Blockchain with Private L2 Sequencer

A production-grade, Monad-inspired Layer 1 blockchain with a built-in L2 sequencer for private government and enterprise chains. Written entirely in Rust. Real EVM execution via [revm](https://github.com/bluealloy/revm). BFT consensus with cryptographic voting. Fraud-proof-verified L2 settlement.

> **This is not a toy.** Every block has a real hash. Every transaction is signed with real Ed25519 cryptography. The EVM executes real Solidity bytecode. The L2 sequencer batches, settles, and can be fraud-proven on L1.

---

## Architecture

```mermaid
graph TB
    subgraph "L1 — Public Chain"
        RPC["JSON-RPC Server<br/>:8545"]
        CON["MonadBFT Consensus<br/>Propose → Prevote → Precommit"]
        EXE["Parallel Execution Engine<br/>revm + Rayon"]
        STATE["State DB<br/>RocksDB + Merkle Roots"]
        NET["P2P Network<br/>libp2p + Gossipsub"]
    end

    subgraph "L2 — Private Chains"
        SEQ["L2 Sequencer<br/>Auto-batch every 5s"]
        L2A["Private Chain A<br/>Government"]
        L2B["Private Chain B<br/>Enterprise"]
        L2C["Private Chain C<br/>Healthcare"]
        FRAUD["Fraud Proof Verifier<br/>Replay + Verify"]
    end

    subgraph "Clients"
        UI["Dashboard UI<br/>:3000"]
        CLI["CLI / curl"]
    end

    UI -->|JSON-RPC| RPC
    CLI -->|JSON-RPC| RPC
    RPC --> CON
    RPC --> SEQ
    CON --> EXE
    EXE --> STATE
    CON <--> NET

    SEQ --> L2A
    SEQ --> L2B
    SEQ --> L2C
    SEQ -->|"State Root Settlement"| CON
    FRAUD -->|"Verify Batch"| L2A
    FRAUD -->|"Challenge"| CON

    style RPC fill:#6366f1,stroke:#4f46e5,color:#fff
    style CON fill:#a855f7,stroke:#9333ea,color:#fff
    style EXE fill:#06b6d4,stroke:#0891b2,color:#fff
    style STATE fill:#22c55e,stroke:#16a34a,color:#fff
    style NET fill:#f97316,stroke:#ea580c,color:#fff
    style SEQ fill:#ec4899,stroke:#db2777,color:#fff
    style FRAUD fill:#ef4444,stroke:#dc2626,color:#fff
    style UI fill:#8b5cf6,stroke:#7c3aed,color:#fff
```

## How It Works

### L1: The Public Chain

```mermaid
sequenceDiagram
    participant User
    participant RPC
    participant Mempool
    participant Consensus
    participant EVM
    participant State

    User->>RPC: eth_sendTransaction
    RPC->>Mempool: Add to pending
    Consensus->>Mempool: Drain txs for block
    Consensus->>EVM: Execute in parallel (Rayon)
    EVM->>State: Apply state changes
    EVM-->>Consensus: Execution results
    Consensus->>Consensus: BFT Vote (Prevote → Precommit)
    Consensus->>State: Compute state root
    Consensus-->>RPC: Block finalized
    RPC-->>User: Transaction receipt
```

Every 2 seconds, the consensus engine:
1. **Drains** pending transactions from the mempool
2. **Executes** them in parallel using Rayon (Monad-style optimistic parallelism)
3. **Detects conflicts** — if two txs touch the same account, re-executes sequentially
4. **Runs BFT voting** — Propose → Prevote → Precommit with 2/3+ quorum
5. **Computes** the Merkle state root
6. **Finalizes** the block

### L2: Private Government Chains

```mermaid
sequenceDiagram
    participant Gov as Government App
    participant L2 as L2 Chain (Private)
    participant SEQ as Sequencer
    participant L1 as L1 (Public)
    participant VP as Fraud Verifier

    Gov->>L2: Submit private transactions
    Note over L2: Data stays private<br/>Only the government sees it
    SEQ->>L2: Batch pending txs (every 5s)
    SEQ->>SEQ: Execute batch & compute state root
    SEQ->>L1: Post state root as settlement tx
    Note over L1: Only the hash goes public<br/>Not the private data
    L1->>L1: Include in next block
    VP->>L2: Replay batch transactions
    VP->>VP: Recompute state root
    VP-->>L1: Challenge if roots don't match
```

**The key insight:** Government transaction data stays completely private on the L2 chain. Only the **state root hash** (a 32-byte cryptographic commitment) is posted to L1. Anyone can verify the L2 is honest by replaying the batch, but nobody can see the actual data without L2 access.

## Crate Architecture

```mermaid
graph LR
    subgraph "crates/"
        CORE["core<br/>Types, Block, Tx"]
        CRYPTO["crypto<br/>Ed25519, Keccak256"]
        STATE["state<br/>RocksDB + Merkle"]
        EXEC["execution<br/>revm + Parallel"]
        CON["consensus<br/>BFT + Block Production"]
        NET["network<br/>libp2p"]
        RPC["rpc<br/>JSON-RPC + Status Page"]
        L2["l2<br/>Sequencer + Fraud Proofs"]
        NODE["node<br/>Main Binary"]
    end

    NODE --> CON
    NODE --> RPC
    NODE --> NET
    NODE --> L2
    CON --> EXEC
    EXEC --> STATE
    EXEC --> CRYPTO
    L2 --> EXEC
    L2 --> STATE
    RPC --> CON
    RPC --> L2
    CORE --> CRYPTO

    style EXEC fill:#06b6d4,stroke:#0891b2,color:#fff
    style CON fill:#a855f7,stroke:#9333ea,color:#fff
    style L2 fill:#ec4899,stroke:#db2777,color:#fff
```

| Crate | Purpose |
|-------|---------|
| `core` | Shared types — `Block`, `Transaction`, `Account`, `Address`, `H256`, `U256` |
| `crypto` | Ed25519 signing/verification, Keccak256 hashing, key management |
| `state` | In-memory + RocksDB state DB with Merkle root computation |
| `execution` | **Real EVM via revm** + Monad-style parallel execution with conflict detection |
| `consensus` | MonadBFT — leader rotation, Propose/Prevote/Precommit, 2/3+ quorum |
| `network` | libp2p with Gossipsub for block/tx propagation, mDNS for peer discovery |
| `rpc` | Ethereum-compatible JSON-RPC + L2 management + live status page |
| `l2` | L2 chain manager, auto-batching sequencer, fraud proof verifier |
| `node` | Main binary — CLI, orchestration, dev mode |

## Features

### Post-Quantum Cryptography (NIST FIPS 204)

```mermaid
graph LR
    subgraph "Hybrid Signature Scheme"
        TX[Transaction Data] --> ED[Ed25519<br/>Classical Signature]
        TX --> DIL[CRYSTALS-Dilithium3<br/>Quantum Signature]
        ED --> VERIFY{Both Must<br/>Validate}
        DIL --> VERIFY
        VERIFY --> ACCEPT[Transaction Accepted]
    end

    style ED fill:#f97316,stroke:#ea580c,color:#fff
    style DIL fill:#22c55e,stroke:#16a34a,color:#fff
    style VERIFY fill:#a855f7,stroke:#9333ea,color:#fff
```

Every transaction and BFT consensus vote uses a **hybrid signature scheme**: both Ed25519 (classical) and CRYSTALS-Dilithium3 (post-quantum) must validate. If a quantum computer breaks Ed25519, Dilithium holds. If Dilithium has an unforeseen weakness, Ed25519 holds.

| Property | Value |
|----------|-------|
| Algorithm | CRYSTALS-Dilithium3 (NIST FIPS 204) |
| NIST Security Level | 3 (128-bit post-quantum) |
| Hardness Assumption | Module-LWE (Lattice-based) |
| Public Key Size | 1,952 bytes |
| Signature Size | 3,293 bytes |
| Hybrid Total | 3,357 bytes (Ed25519 + Dilithium3) |

### Real EVM Execution
Powered by [revm](https://github.com/bluealloy/revm) (the same EVM used by Reth and Foundry). Deploy Solidity contracts, call functions, emit events — all running on real EVM bytecode.

### MonadBFT Consensus
Three-phase commit with cryptographic voting:
- **Propose** — Leader creates block with executed transactions
- **Prevote** — Validators vote on the proposed block
- **Precommit** — After 2/3+ prevotes, validators commit
- **Finality** — Block is finalized after 2/3+ precommits

### Parallel Execution (Monad-style)
Transactions execute in parallel using Rayon. The engine optimistically runs all transactions concurrently, detects read/write conflicts, and re-executes conflicting transactions sequentially. Non-conflicting transactions achieve full parallelism.

### Private L2 Chains
Create unlimited private L2 chains. Each has its own isolated state, accounts, and balances. Only the state root hash is posted to L1 — private data never leaves the L2.

### L2 Sequencer
Auto-batches pending L2 transactions every 5 seconds. Executes the batch, computes the state root, and posts a settlement transaction to L1. Fully automatic.

### Fraud Proofs
Anyone can challenge an L2 state root by replaying the batch transactions against the pre-state. If the recomputed state root doesn't match the claimed root, the fraud is proven on-chain.

### Persistent State
Optional RocksDB persistence with `--persist` flag. State survives restarts.

## Quick Start

### Prerequisites
- Rust 1.75+ (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`)
- Node.js 20+ (for dashboard UI)

### Build & Run

```bash
# Build the blockchain
cargo build --release

# Start the dev node
cargo run --release -p monad-node -- dev

# In another terminal, start the dashboard
cd ui && npm install && npm run dev
```

Open:
- **http://localhost:3000** — Interactive dashboard
- **http://localhost:8545** — Live node status

Click **Run Full Demo** — creates an L2 chain, fires 20 transactions, and settles the batch to L1. Watch both tabs update in real time.

### CLI Options

```bash
# Dev mode (single validator, pre-funded accounts)
cargo run --release -p monad-node -- dev

# With persistent state
cargo run --release -p monad-node -- dev --persist

# Custom block time and sequencer interval
cargo run --release -p monad-node -- dev --block-time 1000 --sequencer-interval 3000

# Generate a new keypair
cargo run --release -p monad-node -- keygen

# Multi-node mode
cargo run --release -p monad-node -- run \
  --rpc-port 8545 \
  --p2p-port 30303 \
  --private-key 0x... \
  --data-dir ./data
```

## JSON-RPC API

### L1 (Ethereum-compatible)

| Method | Description |
|--------|-------------|
| `eth_blockNumber` | Current block height |
| `eth_getBalance` | Account balance |
| `eth_sendTransaction` | Send transfer (with privateKey in dev mode) |
| `eth_sendRawTransaction` | Send signed transaction |
| `eth_getBlockByNumber` | Get block by number or "latest" |
| `eth_getTransactionReceipt` | Get transaction receipt |
| `eth_call` | Read-only EVM call (no state change) |

### L2 Management

| Method | Description |
|--------|-------------|
| `l2_createChain` | Create a new private L2 chain |
| `l2_listChains` | List all L2 chains with status |
| `l2_sendTransaction` | Send transaction on an L2 chain |
| `l2_getBalance` | Get balance on an L2 chain |
| `l2_submitBatch` | Execute pending txs and settle to L1 |
| `l2_getChainInfo` | Get detailed L2 chain info |
| `l2_sequencerStatus` | Get sequencer status |

### Dev

| Method | Description |
|--------|-------------|
| `dev_getInfo` | Get dev node private key and test accounts |

## Data Flow

```mermaid
flowchart LR
    TX[Transaction] --> MEMPOOL[Mempool]
    MEMPOOL --> PAR{Parallel\nExecution}
    PAR --> OK[No Conflict]
    PAR --> CONFLICT[Conflict\nDetected]
    CONFLICT --> SEQ_EXEC[Sequential\nRe-execution]
    OK --> STATE[State DB]
    SEQ_EXEC --> STATE
    STATE --> ROOT[Merkle\nState Root]
    ROOT --> BLOCK[Block]
    BLOCK --> BFT{BFT\nVoting}
    BFT --> FINAL[Finalized\nBlock]
    FINAL --> CHAIN[Blockchain]

    style PAR fill:#06b6d4,stroke:#0891b2,color:#fff
    style BFT fill:#a855f7,stroke:#9333ea,color:#fff
    style FINAL fill:#22c55e,stroke:#16a34a,color:#fff
```

## Tests

```bash
cargo test
```

**30 tests** across all modules:
- `core` — U256 arithmetic, address encoding, keccak256
- `crypto` — Key generation, sign/verify, private key roundtrip
- `quantum` — Dilithium3 keypair, quantum sign/verify, hybrid sign/verify, tamper detection
- `state` — Balance operations, snapshots, rollbacks, RocksDB persistence
- `execution` — Simple transfers, parallel non-conflicting, EVM calls
- `consensus` — Block production, single-validator BFT, 3-validator quorum, leader rotation
- `l2` — Chain creation, L2 transactions, settlement queue
- `fraud` — Valid batch verification, fraud detection with fake roots

## Deployment

### Railway (Node)
The repo includes a `Dockerfile`. Deploy to Railway:
1. Connect GitHub repo
2. Railway auto-detects Dockerfile
3. Set port to `8545`
4. Generate domain

### Vercel (Dashboard)
1. Import repo, set root directory to `ui`
2. Add env var: `NEXT_PUBLIC_RPC_URL=https://your-railway-url.up.railway.app`
3. Deploy

## Tech Stack

| Component | Technology |
|-----------|-----------|
| Language | Rust |
| EVM | revm 19.7 |
| Consensus | Custom MonadBFT (Propose/Prevote/Precommit) |
| Execution | Rayon parallel + revm |
| Storage | RocksDB |
| Networking | libp2p (Gossipsub + mDNS) |
| Cryptography | Ed25519 + CRYSTALS-Dilithium3 (hybrid quantum-safe) |
| RPC Server | Axum |
| Dashboard | Next.js 16 + Framer Motion + Tailwind |
| Serialization | serde + JSON |

## License

MIT
