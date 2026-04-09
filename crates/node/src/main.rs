use anyhow::Result;
use clap::{Parser, Subcommand};
use monad_consensus::{ConsensusEngine, Validator};
use monad_core::*;
use monad_crypto::Keypair;
use monad_l2::L2Manager;
use monad_network::{NetworkMessage, NetworkNode};
use monad_rpc::{start_rpc_server, RpcState};
use monad_state::StateDB;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::{info, error};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "monad-node", about = "Monad-inspired L1 blockchain node")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run a validator/full node
    Run {
        /// RPC port
        #[arg(long, default_value = "8545")]
        rpc_port: u16,

        /// P2P port
        #[arg(long, default_value = "30303")]
        p2p_port: u16,

        /// Genesis config file
        #[arg(long, default_value = "configs/genesis.json")]
        genesis: String,

        /// Private key (hex, for validator mode)
        #[arg(long)]
        private_key: Option<String>,

        /// Boot peer addresses (comma-separated multiaddrs)
        #[arg(long)]
        boot_peers: Option<String>,

        /// Block time in milliseconds
        #[arg(long, default_value = "2000")]
        block_time: u64,

        /// Data directory for persistent state
        #[arg(long, default_value = "data")]
        data_dir: String,
    },

    /// Generate a new keypair
    Keygen,

    /// Run a local development testnet (single node)
    Dev {
        /// RPC port
        #[arg(long, default_value = "8545")]
        rpc_port: u16,

        /// Block time in milliseconds
        #[arg(long, default_value = "2000")]
        block_time: u64,

        /// Enable persistent state (saves to ./data)
        #[arg(long)]
        persist: bool,

        /// L2 sequencer batch interval in ms
        #[arg(long, default_value = "5000")]
        sequencer_interval: u64,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();

    match cli.command {
        Commands::Keygen => {
            let kp = Keypair::generate();
            println!("=== New Keypair ===");
            println!("Address:     {}", kp.address());
            println!("Private Key: 0x{}", kp.private_key_hex());
            println!("Public Key:  0x{}", hex::encode(kp.public_key_bytes()));
        }

        Commands::Dev { rpc_port, block_time, persist, sequencer_interval } => {
            info!("starting dev node (single validator)");

            let kp = Keypair::generate();
            info!(address = %kp.address(), "validator keypair generated");

            let state = if persist {
                let path = PathBuf::from("data/l1-state");
                std::fs::create_dir_all(&path)?;
                info!(path = %path.display(), "persistent state enabled");
                StateDB::open(&path).expect("failed to open state DB")
            } else {
                StateDB::new()
            };

            // Fund the dev account
            state.set_balance(&kp.address(), U256::from_u64(1_000_000_000));
            info!(address = %kp.address(), balance = 1_000_000_000u64, "funded dev account");

            let test_keys: Vec<Keypair> = (0..3).map(|_| Keypair::generate()).collect();
            for tk in &test_keys {
                state.set_balance(&tk.address(), U256::from_u64(1_000_000));
            }

            let consensus = Arc::new(ConsensusEngine::new(
                state,
                41454,
                vec![],
                Some(kp.clone()),
                1000,
            ));

            let l2_manager = Arc::new(
                L2Manager::new().with_batch_interval(sequencer_interval)
            );

            let dev_test_accounts: Vec<(String, String)> = test_keys.iter().map(|tk| {
                (format!("{}", tk.address()), format!("0x{}", tk.private_key_hex()))
            }).collect();

            let rpc_state = Arc::new(RpcState {
                consensus: consensus.clone(),
                l2_manager: l2_manager.clone(),
                dev_private_key: Some(format!("0x{}", kp.private_key_hex())),
                dev_test_accounts,
            });

            println!("\n========================================");
            println!("  Monad L1 Dev Node");
            println!("========================================");
            println!("  RPC:          http://localhost:{}", rpc_port);
            println!("  Chain ID:     41454");
            println!("  Block Time:   {}ms", block_time);
            println!("  Sequencer:    {}ms batch interval", sequencer_interval);
            println!("  Persistence:  {}", if persist { "ON (./data)" } else { "OFF (in-memory)" });
            println!("  Validator:    {}", kp.address());
            println!("  Private Key:  0x{}", kp.private_key_hex());
            println!("\n  Test Accounts:");
            for (i, tk) in test_keys.iter().enumerate() {
                println!("    [{}] Address: {}  Key: 0x{}", i, tk.address(), tk.private_key_hex());
            }
            println!("========================================\n");

            // Start consensus loop
            let consensus_handle = consensus.clone();
            tokio::spawn(async move {
                consensus_handle.run(block_time).await;
            });

            // Start L2 sequencer — auto-batches and queues settlements
            let l2_seq = l2_manager.clone();
            tokio::spawn(async move {
                l2_seq.run_sequencer().await;
            });

            // Settlement loop — picks up sequencer batches and posts to L1
            let l2_settle = l2_manager.clone();
            let consensus_settle = consensus.clone();
            let settle_kp = kp.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(tokio::time::Duration::from_millis(1000)).await;
                    let settlements = l2_settle.drain_settlements();
                    for (chain_id, state_root, batch_num) in settlements {
                        let nonce = consensus_settle.state.get_nonce(&settle_kp.address());
                        let tx = Transaction::l2_settlement(
                            settle_kp.address(),
                            chain_id,
                            state_root,
                            nonce,
                        );
                        let signed = settle_kp.sign_transaction(tx);
                        info!(
                            chain_id,
                            batch = batch_num,
                            state_root = %state_root,
                            "auto-settling L2 batch to L1"
                        );
                        consensus_settle.submit_transaction(signed);
                    }
                }
            });

            // Start RPC server
            start_rpc_server(rpc_state, rpc_port).await?;
        }

        Commands::Run {
            rpc_port,
            p2p_port,
            genesis,
            private_key,
            boot_peers,
            block_time,
            data_dir,
        } => {
            // Load genesis
            let genesis_str = std::fs::read_to_string(&genesis)
                .unwrap_or_else(|_| {
                    info!("no genesis file found, using defaults");
                    serde_json::to_string(&GenesisConfig::default_testnet()).unwrap()
                });
            let genesis_config: GenesisConfig = serde_json::from_str(&genesis_str)?;

            // Open persistent state
            let state_path = PathBuf::from(&data_dir).join("l1-state");
            std::fs::create_dir_all(&state_path)?;
            let state = StateDB::open(&state_path).expect("failed to open state DB");

            // Apply genesis allocations
            for (address, balance) in genesis_config.parse_alloc() {
                if !state.account_exists(&address) {
                    state.set_balance(&address, balance);
                    info!(address = %address, balance = %balance, "genesis allocation");
                }
            }

            // Setup keypair
            let keypair = private_key.map(|pk| {
                let pk = pk.strip_prefix("0x").unwrap_or(&pk);
                Keypair::from_private_key_hex(pk).expect("invalid private key")
            });

            if let Some(ref kp) = keypair {
                info!(address = %kp.address(), "running as validator");
            }

            let validators: Vec<Validator> = genesis_config
                .validators
                .iter()
                .filter_map(|v| {
                    let pk_hex = v.public_key.strip_prefix("0x").unwrap_or(&v.public_key);
                    let pk_bytes = hex::decode(pk_hex).ok()?;
                    let addr_hex = v.address.strip_prefix("0x").unwrap_or(&v.address);
                    let addr_bytes = hex::decode(addr_hex).ok()?;
                    Some(Validator {
                        address: Address::from_slice(&addr_bytes),
                        public_key: pk_bytes,
                    })
                })
                .collect();

            let consensus = Arc::new(ConsensusEngine::new(
                state,
                genesis_config.chain_id,
                validators,
                keypair.clone(),
                genesis_config.max_block_txs,
            ));

            let l2_manager = Arc::new(L2Manager::new());

            let rpc_state = Arc::new(RpcState {
                consensus: consensus.clone(),
                l2_manager: l2_manager.clone(),
                dev_private_key: keypair.as_ref().map(|kp| format!("0x{}", kp.private_key_hex())),
                dev_test_accounts: vec![],
            });

            println!("========================================");
            println!("  Monad L1 Node");
            println!("========================================");
            println!("  RPC:      http://localhost:{}", rpc_port);
            println!("  P2P:      port {}", p2p_port);
            println!("  Chain ID: {}", genesis_config.chain_id);
            println!("  Data:     {}", data_dir);
            println!("========================================\n");

            // Start P2P network
            let (_net_outbound_tx, net_outbound_rx) = tokio::sync::mpsc::channel(256);
            let (net_inbound_tx, mut net_inbound_rx) = tokio::sync::mpsc::channel(256);

            let boot_peer_list: Vec<String> = boot_peers
                .unwrap_or_default()
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| s.trim().to_string())
                .collect();

            let network = NetworkNode::new(p2p_port);
            tokio::spawn(async move {
                if let Err(e) = network.run(net_outbound_rx, net_inbound_tx, boot_peer_list).await {
                    error!("network error: {}", e);
                }
            });

            let consensus_for_net = consensus.clone();
            tokio::spawn(async move {
                while let Some(msg) = net_inbound_rx.recv().await {
                    match msg {
                        NetworkMessage::NewBlock(block) => {
                            if let Err(e) = consensus_for_net.import_block(block) {
                                error!("failed to import block: {}", e);
                            }
                        }
                        NetworkMessage::NewTransaction(tx) => {
                            consensus_for_net.submit_transaction(tx);
                        }
                    }
                }
            });

            // Start consensus
            let consensus_handle = consensus.clone();
            let bt = genesis_config.block_time_ms.max(block_time);
            tokio::spawn(async move {
                consensus_handle.run(bt).await;
            });

            // Start L2 sequencer
            let l2_seq = l2_manager.clone();
            tokio::spawn(async move {
                l2_seq.run_sequencer().await;
            });

            // Settlement loop
            if let Some(kp) = keypair {
                let l2_settle = l2_manager.clone();
                let consensus_settle = consensus.clone();
                tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(tokio::time::Duration::from_millis(1000)).await;
                        let settlements = l2_settle.drain_settlements();
                        for (chain_id, state_root, batch_num) in settlements {
                            let nonce = consensus_settle.state.get_nonce(&kp.address());
                            let tx = Transaction::l2_settlement(
                                kp.address(), chain_id, state_root, nonce,
                            );
                            let signed = kp.sign_transaction(tx);
                            info!(chain_id, batch = batch_num, "auto-settling L2 batch to L1");
                            consensus_settle.submit_transaction(signed);
                        }
                    }
                });
            }

            // Start RPC
            start_rpc_server(rpc_state, rpc_port).await?;
        }
    }

    Ok(())
}
