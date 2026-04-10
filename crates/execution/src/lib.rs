pub mod evm;

use monad_core::*;
use monad_crypto::verify_signature;
use monad_state::StateDB;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// Result of executing a single transaction
#[derive(Clone, Debug)]
pub struct ExecResult {
    pub tx_hash: H256,
    pub success: bool,
    pub gas_used: u64,
    pub reads: HashSet<Address>,
    pub writes: HashSet<Address>,
    pub error: Option<String>,
    pub output: Vec<u8>,
    pub contract_address: Option<Address>,
    pub logs: Vec<EvmLog>,
}

/// EVM log entry
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EvmLog {
    pub address: Address,
    pub topics: Vec<H256>,
    pub data: Vec<u8>,
}

/// Parallel execution engine (Monad-style optimistic parallel execution)
pub struct ExecutionEngine;

impl ExecutionEngine {
    /// Execute a block's transactions with optimistic parallelism
    pub fn execute_block(state: &StateDB, txs: &[SignedTransaction]) -> Vec<ExecResult> {
        if txs.is_empty() {
            return vec![];
        }

        // Phase 1: Optimistic parallel execution
        let results: Vec<ExecResult> = txs
            .par_iter()
            .map(|tx| Self::execute_single(state, tx))
            .collect();

        // Phase 2: Detect conflicts
        let conflicts = Self::detect_conflicts(&results);

        if conflicts.is_empty() {
            for (tx, result) in txs.iter().zip(results.iter()) {
                if result.success {
                    Self::apply_tx(state, &tx.transaction, result);
                }
            }
            return results;
        }

        // Phase 3: Re-execute conflicting txs sequentially
        let mut final_results = Vec::with_capacity(txs.len());
        for (i, tx) in txs.iter().enumerate() {
            if conflicts.contains(&i) {
                let result = Self::execute_single(state, tx);
                if result.success {
                    Self::apply_tx(state, &tx.transaction, &result);
                }
                final_results.push(result);
            } else {
                if results[i].success {
                    Self::apply_tx(state, &txs[i].transaction, &results[i]);
                }
                final_results.push(results[i].clone());
            }
        }
        final_results
    }

    /// Execute a single transaction
    fn execute_single(state: &StateDB, signed_tx: &SignedTransaction) -> ExecResult {
        let tx = &signed_tx.transaction;
        let tx_hash = tx.hash();
        let mut reads = HashSet::new();
        let mut writes = HashSet::new();
        reads.insert(tx.from);
        reads.insert(tx.to);

        // Verify signature
        if !verify_signature(signed_tx) {
            return ExecResult {
                tx_hash, success: false, gas_used: 0, reads, writes,
                error: Some("invalid signature".into()),
                output: vec![], contract_address: None, logs: vec![],
            };
        }

        // Check nonce
        let sender_nonce = state.get_nonce(&tx.from);
        if tx.nonce != sender_nonce {
            return ExecResult {
                tx_hash, success: false, gas_used: 0, reads, writes,
                error: Some(format!("invalid nonce: expected {}, got {}", sender_nonce, tx.nonce)),
                output: vec![], contract_address: None, logs: vec![],
            };
        }

        match tx.tx_type {
            TxType::Transfer => {
                let sender_balance = state.get_balance(&tx.from);
                if sender_balance < tx.value {
                    return ExecResult {
                        tx_hash, success: false, gas_used: 21000, reads, writes,
                        error: Some("insufficient balance".into()),
                        output: vec![], contract_address: None, logs: vec![],
                    };
                }
                writes.insert(tx.from);
                writes.insert(tx.to);
                ExecResult {
                    tx_hash, success: true, gas_used: 21000, reads, writes,
                    error: None, output: vec![], contract_address: None, logs: vec![],
                }
            }
            TxType::ContractCall => {
                // Use revm for EVM execution
                let result = evm::execute_evm_tx(state, tx);
                writes.insert(tx.from);
                writes.insert(tx.to);
                result
            }
            TxType::L2Settlement | TxType::L2Create => {
                writes.insert(tx.from);
                ExecResult {
                    tx_hash, success: true, gas_used: 50000, reads, writes,
                    error: None, output: vec![], contract_address: None, logs: vec![],
                }
            }
        }
    }

    /// Apply a transaction's state changes
    fn apply_tx(state: &StateDB, tx: &Transaction, result: &ExecResult) {
        match tx.tx_type {
            TxType::Transfer => {
                let sender_bal = state.get_balance(&tx.from);
                let recv_bal = state.get_balance(&tx.to);
                if let (Some(new_sender), Some(new_recv)) = (
                    sender_bal.checked_sub(&tx.value),
                    recv_bal.checked_add(&tx.value),
                ) {
                    state.set_balance(&tx.from, new_sender);
                    state.set_balance(&tx.to, new_recv);
                }
            }
            TxType::ContractCall => {
                // EVM state changes already applied via evm::execute_evm_tx
                // Store contract address if deployment
                if let Some(addr) = result.contract_address {
                    // Contract deployed at addr — code stored via evm
                    let _ = addr;
                }
            }
            TxType::L2Settlement | TxType::L2Create => {}
        }
        state.increment_nonce(&tx.from);
    }

    /// Detect conflicting transactions
    fn detect_conflicts(results: &[ExecResult]) -> HashSet<usize> {
        let mut conflicts = HashSet::new();
        let mut write_map: HashMap<Address, Vec<usize>> = HashMap::new();
        for (i, result) in results.iter().enumerate() {
            for addr in &result.writes {
                write_map.entry(*addr).or_default().push(i);
            }
        }
        for (_addr, indices) in &write_map {
            if indices.len() > 1 {
                for &idx in indices {
                    conflicts.insert(idx);
                }
            }
        }
        conflicts
    }

    /// Execute a read-only EVM call (eth_call)
    pub fn eth_call(state: &StateDB, from: Address, to: Address, data: Vec<u8>, value: U256) -> Result<Vec<u8>, String> {
        evm::eth_call(state, from, to, data, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monad_crypto::Keypair;

    fn setup() -> (StateDB, Keypair, Keypair) {
        let state = StateDB::new();
        let sender = Keypair::generate();
        let receiver = Keypair::generate();
        state.set_balance(&sender.address(), U256::from_u64(10000));
        (state, sender, receiver)
    }

    #[test]
    fn test_simple_transfer() {
        let (state, sender, receiver) = setup();
        let tx = Transaction::transfer(sender.address(), receiver.address(), U256::from_u64(100), 0);
        let signed = sender.sign_transaction(tx);
        let results = ExecutionEngine::execute_block(&state, &[signed]);
        assert_eq!(results.len(), 1);
        assert!(results[0].success);
        assert_eq!(state.get_balance(&sender.address()).to_u64(), 9900);
        assert_eq!(state.get_balance(&receiver.address()).to_u64(), 100);
    }

    #[test]
    fn test_insufficient_balance() {
        let (state, sender, receiver) = setup();
        let tx = Transaction::transfer(sender.address(), receiver.address(), U256::from_u64(99999), 0);
        let signed = sender.sign_transaction(tx);
        let results = ExecutionEngine::execute_block(&state, &[signed]);
        assert!(!results[0].success);
    }

    #[test]
    fn test_parallel_non_conflicting() {
        let state = StateDB::new();
        let s1 = Keypair::generate();
        let s2 = Keypair::generate();
        let r1 = Keypair::generate();
        let r2 = Keypair::generate();
        state.set_balance(&s1.address(), U256::from_u64(1000));
        state.set_balance(&s2.address(), U256::from_u64(1000));
        let tx1 = s1.sign_transaction(Transaction::transfer(s1.address(), r1.address(), U256::from_u64(100), 0));
        let tx2 = s2.sign_transaction(Transaction::transfer(s2.address(), r2.address(), U256::from_u64(200), 0));
        let results = ExecutionEngine::execute_block(&state, &[tx1, tx2]);
        assert!(results.iter().all(|r| r.success));
    }
}
