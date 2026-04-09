use crate::types::{Address, H256, U256, keccak256};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TxType {
    Transfer,
    ContractCall,
    L2Settlement,
    L2Create,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transaction {
    pub tx_type: TxType,
    pub nonce: u64,
    pub from: Address,
    pub to: Address,
    pub value: U256,
    pub data: Vec<u8>,
    pub gas_limit: u64,
    pub gas_price: U256,
    pub chain_id: u64,
}

impl Transaction {
    pub fn hash(&self) -> H256 {
        let encoded = serde_json::to_vec(self).unwrap_or_default();
        keccak256(&encoded)
    }

    pub fn transfer(from: Address, to: Address, value: U256, nonce: u64) -> Self {
        Self {
            tx_type: TxType::Transfer,
            nonce,
            from,
            to,
            value,
            data: vec![],
            gas_limit: 21000,
            gas_price: U256::from_u64(1),
            chain_id: 1,
        }
    }

    pub fn l2_settlement(from: Address, chain_id_l2: u64, state_root: H256, nonce: u64) -> Self {
        let mut data = chain_id_l2.to_be_bytes().to_vec();
        data.extend_from_slice(&state_root.0);
        Self {
            tx_type: TxType::L2Settlement,
            nonce,
            from,
            to: Address::zero(), // settlement contract
            value: U256::zero(),
            data,
            gas_limit: 100_000,
            gas_price: U256::from_u64(1),
            chain_id: 1,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedTransaction {
    pub transaction: Transaction,
    pub signature: Vec<u8>,
    pub public_key: Vec<u8>,
}

impl SignedTransaction {
    pub fn hash(&self) -> H256 {
        self.transaction.hash()
    }

    pub fn sender(&self) -> Address {
        self.transaction.from
    }
}

/// Transaction receipt
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransactionReceipt {
    pub tx_hash: H256,
    pub block_number: u64,
    pub block_hash: H256,
    pub from: Address,
    pub to: Address,
    pub status: bool,
    pub gas_used: u64,
}
