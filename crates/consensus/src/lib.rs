pub mod bft;

pub use bft::*;

use monad_core::*;
use monad_crypto::Keypair;
use monad_execution::ExecutionEngine;
use monad_state::StateDB;
use parking_lot::RwLock;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::info;

/// Validator info
#[derive(Clone, Debug)]
pub struct Validator {
    pub address: Address,
    pub public_key: Vec<u8>,
}

/// MonadBFT-inspired consensus engine
pub struct ConsensusEngine {
    pub state: StateDB,
    pub chain: Arc<RwLock<Vec<Block>>>,
    pub validators: Vec<Validator>,
    pub pending_txs: Arc<RwLock<Vec<SignedTransaction>>>,
    pub receipts: Arc<RwLock<Vec<TransactionReceipt>>>,
    pub bft: Arc<RwLock<BftManager>>,
    keypair: Option<Keypair>,
    chain_id: u64,
    max_block_txs: usize,
}

impl ConsensusEngine {
    pub fn new(
        state: StateDB,
        chain_id: u64,
        validators: Vec<Validator>,
        keypair: Option<Keypair>,
        max_block_txs: usize,
    ) -> Self {
        // Create genesis block
        let genesis = Block::genesis(chain_id, state.compute_state_root());

        // Build BFT validator set
        let bft_validators: Vec<ValidatorInfo> = validators.iter().map(|v| ValidatorInfo {
            address: v.address,
            public_key: v.public_key.clone(),
            voting_power: 1,
        }).collect();
        let bft_set = ValidatorSet::new(bft_validators);
        let bft = BftManager::new(bft_set, keypair.clone());

        Self {
            state,
            chain: Arc::new(RwLock::new(vec![genesis])),
            validators,
            pending_txs: Arc::new(RwLock::new(Vec::new())),
            receipts: Arc::new(RwLock::new(Vec::new())),
            bft: Arc::new(RwLock::new(bft)),
            keypair,
            chain_id,
            max_block_txs,
        }
    }

    /// Submit a transaction to the mempool
    pub fn submit_transaction(&self, tx: SignedTransaction) {
        let mut pending = self.pending_txs.write();
        pending.push(tx);
    }

    /// Get current block number
    pub fn block_number(&self) -> u64 {
        let chain = self.chain.read();
        chain.last().map(|b| b.number()).unwrap_or(0)
    }

    /// Get block by number
    pub fn get_block(&self, number: u64) -> Option<Block> {
        let chain = self.chain.read();
        chain.get(number as usize).cloned()
    }

    /// Get the latest block
    pub fn latest_block(&self) -> Block {
        let chain = self.chain.read();
        chain.last().cloned().unwrap()
    }

    /// Get receipt by tx hash
    pub fn get_receipt(&self, tx_hash: &H256) -> Option<TransactionReceipt> {
        let receipts = self.receipts.read();
        receipts.iter().find(|r| r.tx_hash == *tx_hash).cloned()
    }

    /// Get the current leader for this round
    fn current_leader(&self, round: u64) -> Option<&Validator> {
        if self.validators.is_empty() {
            return None;
        }
        let idx = (round as usize) % self.validators.len();
        Some(&self.validators[idx])
    }

    /// Check if we are the leader for this round
    fn is_leader(&self, round: u64) -> bool {
        if let (Some(kp), Some(leader)) = (&self.keypair, self.current_leader(round)) {
            kp.address() == leader.address
        } else {
            // Single node mode — always leader
            self.validators.is_empty() && self.keypair.is_some()
        }
    }

    /// Produce a new block (called by the leader)
    pub fn produce_block(&self) -> Option<Block> {
        let round = self.block_number() + 1;

        // In single-validator or no-validator mode, always produce
        if !self.is_leader(round) && !self.validators.is_empty() {
            return None;
        }

        let mut pending = self.pending_txs.write();
        let count = pending.len().min(self.max_block_txs);
        let txs: Vec<SignedTransaction> = pending.drain(..count).collect();

        // Execute transactions
        let exec_results = ExecutionEngine::execute_block(&self.state, &txs);

        let state_root = self.state.compute_state_root();
        let parent_hash = self.latest_block().hash();

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let proposer = self
            .keypair
            .as_ref()
            .map(|kp| kp.address())
            .unwrap_or(Address::zero());

        let block = Block {
            header: BlockHeader {
                number: round,
                parent_hash,
                state_root,
                transactions_root: Block::compute_transactions_root(&txs),
                timestamp,
                proposer,
                chain_id: self.chain_id,
            },
            transactions: txs,
        };

        let block_hash = block.hash();

        // BFT voting (in single-node mode, self-vote immediately)
        {
            let mut bft = self.bft.write();
            bft.propose(block.clone());
            if let Some(prevote) = bft.create_vote(block_hash, VoteType::Prevote) {
                bft.add_prevote(prevote);
            }
            if let Some(precommit) = bft.create_vote(block_hash, VoteType::Precommit) {
                bft.add_precommit(precommit);
            }
            bft.advance();
        }

        // Store receipts
        {
            let mut receipts = self.receipts.write();
            for result in &exec_results {
                receipts.push(TransactionReceipt {
                    tx_hash: result.tx_hash,
                    block_number: round,
                    block_hash,
                    from: Address::zero(),
                    to: Address::zero(),
                    status: result.success,
                    gas_used: result.gas_used,
                });
            }
        }

        // Append block
        {
            let mut chain = self.chain.write();
            chain.push(block.clone());
        }

        info!(
            number = round,
            txs = block.transactions.len(),
            state_root = %state_root,
            "produced block"
        );

        Some(block)
    }

    /// Import a block from the network
    pub fn import_block(&self, block: Block) -> Result<(), ChainError> {
        let expected_number = self.block_number() + 1;
        if block.number() != expected_number {
            return Err(ChainError::InvalidBlock(format!(
                "expected block {}, got {}",
                expected_number,
                block.number()
            )));
        }

        let parent_hash = self.latest_block().hash();
        if block.header.parent_hash != parent_hash {
            return Err(ChainError::InvalidBlock("parent hash mismatch".into()));
        }

        // Execute transactions to verify state root
        let exec_results = ExecutionEngine::execute_block(&self.state, &block.transactions);
        let computed_root = self.state.compute_state_root();

        if computed_root != block.header.state_root {
            return Err(ChainError::InvalidBlock("state root mismatch".into()));
        }

        let block_hash = block.hash();

        // Store receipts
        {
            let mut receipts = self.receipts.write();
            for result in &exec_results {
                receipts.push(TransactionReceipt {
                    tx_hash: result.tx_hash,
                    block_number: block.number(),
                    block_hash,
                    from: Address::zero(),
                    to: Address::zero(),
                    status: result.success,
                    gas_used: result.gas_used,
                });
            }
        }

        let mut chain = self.chain.write();
        chain.push(block);
        Ok(())
    }

    /// Run the consensus loop (block production)
    pub async fn run(&self, block_time_ms: u64) {
        info!(chain_id = self.chain_id, "consensus engine started");
        loop {
            tokio::time::sleep(tokio::time::Duration::from_millis(block_time_ms)).await;
            if let Some(block) = self.produce_block() {
                info!(number = block.number(), "block finalized");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monad_crypto::Keypair;

    #[test]
    fn test_block_production() {
        let state = StateDB::new();
        let kp = Keypair::generate();
        state.set_balance(&kp.address(), U256::from_u64(10000));

        let engine = ConsensusEngine::new(state, 1, vec![], Some(kp.clone()), 100);
        assert_eq!(engine.block_number(), 0);

        let receiver = Keypair::generate();
        let tx = kp.sign_transaction(Transaction::transfer(
            kp.address(),
            receiver.address(),
            U256::from_u64(500),
            0,
        ));
        engine.submit_transaction(tx);

        let block = engine.produce_block().unwrap();
        assert_eq!(block.number(), 1);
        assert_eq!(block.transactions.len(), 1);
        assert_eq!(engine.block_number(), 1);
    }
}
