use crate::types::{Address, H256, keccak256};
use crate::transaction::SignedTransaction;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlockHeader {
    pub number: u64,
    pub parent_hash: H256,
    pub state_root: H256,
    pub transactions_root: H256,
    pub timestamp: u64,
    pub proposer: Address,
    pub chain_id: u64,
}

impl BlockHeader {
    pub fn hash(&self) -> H256 {
        let encoded = serde_json::to_vec(self).unwrap_or_default();
        keccak256(&encoded)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    pub header: BlockHeader,
    pub transactions: Vec<SignedTransaction>,
}

impl Block {
    pub fn hash(&self) -> H256 {
        self.header.hash()
    }

    pub fn number(&self) -> u64 {
        self.header.number
    }

    pub fn genesis(chain_id: u64, state_root: H256) -> Self {
        Self {
            header: BlockHeader {
                number: 0,
                parent_hash: H256::zero(),
                state_root,
                transactions_root: H256::zero(),
                timestamp: 0,
                proposer: Address::zero(),
                chain_id,
            },
            transactions: vec![],
        }
    }

    pub fn compute_transactions_root(txs: &[SignedTransaction]) -> H256 {
        if txs.is_empty() {
            return H256::zero();
        }
        let mut data = Vec::new();
        for tx in txs {
            data.extend_from_slice(tx.hash().as_bytes());
        }
        keccak256(&data)
    }
}
