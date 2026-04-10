pub mod fraud;

pub use fraud::*;

use monad_core::*;
use monad_execution::ExecutionEngine;
use monad_state::StateDB;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::info;

/// L2 chain instance
pub struct L2Chain {
    pub chain_id: u64,
    pub name: String,
    pub state: StateDB,
    pub pending_txs: Vec<SignedTransaction>,
    pub batches: Vec<L2Batch>,
    pub block_number: u64,
}

/// A batch of L2 transactions settled to L1
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct L2Batch {
    pub batch_number: u64,
    pub chain_id: u64,
    pub state_root: H256,
    pub tx_count: usize,
    pub l1_tx_hash: Option<H256>,
}

/// L2 chain info (for RPC)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct L2ChainInfo {
    pub chain_id: u64,
    pub name: String,
    pub block_number: u64,
    pub state_root: String,
    pub pending_txs: usize,
    pub total_batches: usize,
    pub account_count: usize,
    pub sequencer_active: bool,
}

/// L2 chain summary (for listing)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct L2ChainSummary {
    pub chain_id: u64,
    pub name: String,
    pub block_number: u64,
    pub total_batches: usize,
    pub pending_txs: usize,
    pub sequencer_active: bool,
}

/// Sequencer status
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SequencerStatus {
    pub active: bool,
    pub chains_count: usize,
    pub total_batches: u64,
    pub batch_interval_ms: u64,
}

/// Manages multiple private L2 chains
pub struct L2Manager {
    chains: Arc<RwLock<HashMap<u64, L2Chain>>>,
    next_chain_id: Arc<RwLock<u64>>,
    /// Settlement transactions to post to L1 (chain_id, state_root, batch_number)
    settlement_queue: Arc<RwLock<Vec<(u64, H256, u64)>>>,
    sequencer_active: Arc<RwLock<bool>>,
    batch_interval_ms: u64,
}

impl L2Manager {
    pub fn new() -> Self {
        Self {
            chains: Arc::new(RwLock::new(HashMap::new())),
            next_chain_id: Arc::new(RwLock::new(100)),
            settlement_queue: Arc::new(RwLock::new(Vec::new())),
            sequencer_active: Arc::new(RwLock::new(false)),
            batch_interval_ms: 5000,
        }
    }

    pub fn with_batch_interval(mut self, ms: u64) -> Self {
        self.batch_interval_ms = ms;
        self
    }

    /// Create a new private L2 chain
    pub fn create_chain(&self, name: &str) -> u64 {
        let mut next_id = self.next_chain_id.write();
        let chain_id = *next_id;
        *next_id += 1;

        let chain = L2Chain {
            chain_id,
            name: name.to_string(),
            state: StateDB::new(),
            pending_txs: Vec::new(),
            batches: Vec::new(),
            block_number: 0,
        };

        self.chains.write().insert(chain_id, chain);
        info!(chain_id, name, "created L2 chain");
        chain_id
    }

    /// List all L2 chains
    pub fn list_chains(&self) -> Vec<L2ChainSummary> {
        let chains = self.chains.read();
        let seq_active = *self.sequencer_active.read();
        chains
            .values()
            .map(|c| L2ChainSummary {
                chain_id: c.chain_id,
                name: c.name.clone(),
                block_number: c.block_number,
                total_batches: c.batches.len(),
                pending_txs: c.pending_txs.len(),
                sequencer_active: seq_active,
            })
            .collect()
    }

    /// Get chain info
    pub fn get_chain_info(&self, chain_id: u64) -> Option<L2ChainInfo> {
        let chains = self.chains.read();
        let seq_active = *self.sequencer_active.read();
        chains.get(&chain_id).map(|c| L2ChainInfo {
            chain_id: c.chain_id,
            name: c.name.clone(),
            block_number: c.block_number,
            state_root: format!("{}", c.state.compute_state_root()),
            pending_txs: c.pending_txs.len(),
            total_batches: c.batches.len(),
            account_count: c.state.account_count(),
            sequencer_active: seq_active,
        })
    }

    /// Get sequencer status
    pub fn sequencer_status(&self) -> SequencerStatus {
        let chains = self.chains.read();
        let total_batches: u64 = chains.values().map(|c| c.batches.len() as u64).sum();
        SequencerStatus {
            active: *self.sequencer_active.read(),
            chains_count: chains.len(),
            total_batches,
            batch_interval_ms: self.batch_interval_ms,
        }
    }

    /// Drain pending settlement txs (called by consensus to post to L1)
    pub fn drain_settlements(&self) -> Vec<(u64, H256, u64)> {
        let mut queue = self.settlement_queue.write();
        queue.drain(..).collect()
    }

    /// Fund an address on an L2 chain (for testing)
    pub fn fund_l2_account(&self, chain_id: u64, address: &Address, amount: U256) -> Result<(), ChainError> {
        let chains = self.chains.read();
        let chain = chains.get(&chain_id).ok_or(ChainError::L2Error("chain not found".into()))?;
        let current = chain.state.get_balance(address);
        let new_balance = current.checked_add(&amount).ok_or(ChainError::L2Error("overflow".into()))?;
        chain.state.set_balance(address, new_balance);
        Ok(())
    }

    /// Submit a transaction to an L2 chain
    pub fn submit_transaction(&self, chain_id: u64, tx: SignedTransaction) -> Result<H256, ChainError> {
        let mut chains = self.chains.write();
        let chain = chains
            .get_mut(&chain_id)
            .ok_or(ChainError::L2Error("chain not found".into()))?;

        let tx_hash = tx.hash();
        chain.pending_txs.push(tx);
        Ok(tx_hash)
    }

    /// Get balance on an L2 chain
    pub fn get_balance(&self, chain_id: u64, address: &Address) -> U256 {
        let chains = self.chains.read();
        chains
            .get(&chain_id)
            .map(|c| c.state.get_balance(address))
            .unwrap_or(U256::zero())
    }

    /// Get nonce on an L2 chain
    pub fn get_nonce(&self, chain_id: u64, address: &Address) -> u64 {
        let chains = self.chains.read();
        chains
            .get(&chain_id)
            .map(|c| c.state.get_nonce(address))
            .unwrap_or(0)
    }

    /// Produce a batch: execute pending L2 txs and return batch info
    pub fn produce_batch(&self, chain_id: u64) -> Result<L2Batch, ChainError> {
        let mut chains = self.chains.write();
        let chain = chains
            .get_mut(&chain_id)
            .ok_or(ChainError::L2Error("chain not found".into()))?;

        let txs: Vec<SignedTransaction> = chain.pending_txs.drain(..).collect();
        let tx_count = txs.len();

        let _results = ExecutionEngine::execute_block(&chain.state, &txs);
        chain.block_number += 1;

        let state_root = chain.state.compute_state_root();
        let batch_number = chain.batches.len() as u64 + 1;

        let batch = L2Batch {
            batch_number,
            chain_id,
            state_root,
            tx_count,
            l1_tx_hash: None,
        };

        chain.batches.push(batch.clone());

        info!(
            chain_id,
            batch_number,
            tx_count,
            state_root = %state_root,
            "produced L2 batch"
        );

        Ok(batch)
    }

    /// Run the sequencer loop — auto-batches pending txs and queues settlements for L1
    pub async fn run_sequencer(self: &Arc<Self>) {
        *self.sequencer_active.write() = true;
        info!(interval_ms = self.batch_interval_ms, "L2 sequencer started");

        loop {
            tokio::time::sleep(tokio::time::Duration::from_millis(self.batch_interval_ms)).await;

            // Get chain IDs that have pending txs
            let chain_ids: Vec<u64> = {
                let chains = self.chains.read();
                chains
                    .values()
                    .filter(|c| !c.pending_txs.is_empty())
                    .map(|c| c.chain_id)
                    .collect()
            };

            for chain_id in chain_ids {
                match self.produce_batch(chain_id) {
                    Ok(batch) => {
                        // Queue settlement for L1
                        let mut queue = self.settlement_queue.write();
                        queue.push((chain_id, batch.state_root, batch.batch_number));
                        info!(
                            chain_id,
                            batch = batch.batch_number,
                            txs = batch.tx_count,
                            "sequencer: batch produced, queued for L1 settlement"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(chain_id, error = %e, "sequencer: batch failed");
                    }
                }
            }
        }
    }
}

impl Default for L2Manager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monad_crypto::Keypair;

    #[test]
    fn test_create_l2_chain() {
        let mgr = L2Manager::new();
        let id = mgr.create_chain("test-chain");
        assert!(id >= 100);
        let chains = mgr.list_chains();
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0].name, "test-chain");
    }

    #[test]
    fn test_l2_transactions() {
        let mgr = L2Manager::new();
        let chain_id = mgr.create_chain("test");
        let sender = Keypair::generate();
        let receiver = Keypair::generate();

        mgr.fund_l2_account(chain_id, &sender.address(), U256::from_u64(5000)).unwrap();

        let tx = Transaction::transfer(
            sender.address(),
            receiver.address(),
            U256::from_u64(100),
            0,
        );
        let signed = sender.sign_transaction(tx);
        mgr.submit_transaction(chain_id, signed).unwrap();

        let batch = mgr.produce_batch(chain_id).unwrap();
        assert_eq!(batch.tx_count, 1);
        assert_eq!(batch.batch_number, 1);

        assert_eq!(mgr.get_balance(chain_id, &sender.address()).to_u64(), 4900);
        assert_eq!(mgr.get_balance(chain_id, &receiver.address()).to_u64(), 100);
    }

    #[test]
    fn test_settlement_queue() {
        let mgr = L2Manager::new();
        let chain_id = mgr.create_chain("test");
        let sender = Keypair::generate();
        mgr.fund_l2_account(chain_id, &sender.address(), U256::from_u64(1000)).unwrap();

        let tx = sender.sign_transaction(Transaction::transfer(
            sender.address(), Address::zero(), U256::from_u64(10), 0,
        ));
        mgr.submit_transaction(chain_id, tx).unwrap();
        let batch = mgr.produce_batch(chain_id).unwrap();

        // Manually queue settlement
        mgr.settlement_queue.write().push((chain_id, batch.state_root, batch.batch_number));
        let settlements = mgr.drain_settlements();
        assert_eq!(settlements.len(), 1);
        assert_eq!(settlements[0].0, chain_id);
    }
}
