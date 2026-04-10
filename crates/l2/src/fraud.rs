//! Fraud proof system for L2 chains
//!
//! Anyone can challenge an L2 state root by replaying the batch
//! transactions and proving the claimed root doesn't match.

use monad_core::*;
use monad_execution::ExecutionEngine;
use monad_state::StateDB;
use serde::{Deserialize, Serialize};
use tracing::info;

/// A fraud proof challenge
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FraudProof {
    pub chain_id: u64,
    pub batch_number: u64,
    pub claimed_state_root: H256,
    pub computed_state_root: H256,
    pub is_fraud: bool,
    pub challenger: Address,
    pub status: ChallengeStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum ChallengeStatus {
    Pending,
    Verified,   // Fraud confirmed — claimed root is wrong
    Rejected,   // No fraud — claimed root matches
}

/// Fraud proof verifier
pub struct FraudVerifier;

impl FraudVerifier {
    /// Verify an L2 batch by replaying transactions against a snapshot
    ///
    /// Takes the pre-state (before batch), the batch transactions,
    /// and the claimed post-state root. Replays txs and checks if
    /// the resulting state root matches.
    pub fn verify_batch(
        pre_state: &StateDB,
        transactions: &[SignedTransaction],
        claimed_state_root: H256,
        chain_id: u64,
        batch_number: u64,
        challenger: Address,
    ) -> FraudProof {
        // Replay transactions on a copy of the state
        let replay_state = pre_state.clone();
        let _results = ExecutionEngine::execute_block(&replay_state, transactions);
        let computed_root = replay_state.compute_state_root();

        let is_fraud = computed_root != claimed_state_root;

        let status = if is_fraud {
            ChallengeStatus::Verified
        } else {
            ChallengeStatus::Rejected
        };

        info!(
            chain_id,
            batch_number,
            is_fraud,
            claimed = %claimed_state_root,
            computed = %computed_root,
            "fraud proof verification complete"
        );

        FraudProof {
            chain_id,
            batch_number,
            claimed_state_root,
            computed_state_root: computed_root,
            is_fraud,
            challenger,
            status,
        }
    }

    /// Quick check: does the state root match after replaying?
    pub fn quick_verify(
        pre_state: &StateDB,
        transactions: &[SignedTransaction],
        claimed_root: H256,
    ) -> bool {
        let replay_state = pre_state.clone();
        let _results = ExecutionEngine::execute_block(&replay_state, transactions);
        replay_state.compute_state_root() == claimed_root
    }
}

/// Fraud proof store — tracks all challenges
pub struct FraudProofStore {
    proofs: Vec<FraudProof>,
}

impl FraudProofStore {
    pub fn new() -> Self {
        Self { proofs: Vec::new() }
    }

    pub fn add_proof(&mut self, proof: FraudProof) {
        self.proofs.push(proof);
    }

    pub fn get_proofs(&self, chain_id: u64) -> Vec<&FraudProof> {
        self.proofs.iter().filter(|p| p.chain_id == chain_id).collect()
    }

    pub fn get_all(&self) -> &[FraudProof] {
        &self.proofs
    }

    pub fn fraud_count(&self) -> usize {
        self.proofs.iter().filter(|p| p.status == ChallengeStatus::Verified).count()
    }

    pub fn total_challenges(&self) -> usize {
        self.proofs.len()
    }
}

impl Default for FraudProofStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monad_crypto::Keypair;

    #[test]
    fn test_valid_batch_no_fraud() {
        let state = StateDB::new();
        let sender = Keypair::generate();
        let receiver = Keypair::generate();
        state.set_balance(&sender.address(), U256::from_u64(10000));

        // Execute batch
        let tx = sender.sign_transaction(Transaction::transfer(
            sender.address(), receiver.address(), U256::from_u64(100), 0,
        ));
        let txs = vec![tx];
        let _results = ExecutionEngine::execute_block(&state, &txs);
        let real_root = state.compute_state_root();

        // Reset state and verify
        let pre_state = StateDB::new();
        pre_state.set_balance(&sender.address(), U256::from_u64(10000));

        let proof = FraudVerifier::verify_batch(
            &pre_state, &txs, real_root, 100, 1, Address::zero(),
        );
        assert!(!proof.is_fraud);
        assert_eq!(proof.status, ChallengeStatus::Rejected);
    }

    #[test]
    fn test_invalid_batch_is_fraud() {
        let state = StateDB::new();
        let sender = Keypair::generate();
        state.set_balance(&sender.address(), U256::from_u64(10000));

        let tx = sender.sign_transaction(Transaction::transfer(
            sender.address(), Address::zero(), U256::from_u64(100), 0,
        ));

        // Claim a fake state root
        let fake_root = H256([0xFF; 32]);

        let proof = FraudVerifier::verify_batch(
            &state, &[tx], fake_root, 100, 1, Address::zero(),
        );
        assert!(proof.is_fraud);
        assert_eq!(proof.status, ChallengeStatus::Verified);
    }
}
