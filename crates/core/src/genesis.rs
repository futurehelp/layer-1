use crate::types::{Address, U256};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GenesisConfig {
    pub chain_id: u64,
    pub timestamp: u64,
    pub validators: Vec<ValidatorConfig>,
    pub alloc: HashMap<String, AllocEntry>,
    pub block_time_ms: u64,
    pub max_block_txs: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ValidatorConfig {
    pub address: String,
    pub public_key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllocEntry {
    pub balance: String,
}

impl GenesisConfig {
    pub fn parse_alloc(&self) -> Vec<(Address, U256)> {
        self.alloc
            .iter()
            .filter_map(|(addr_hex, entry)| {
                let addr_hex = addr_hex.strip_prefix("0x").unwrap_or(addr_hex);
                let addr_bytes = hex::decode(addr_hex).ok()?;
                let address = Address::from_slice(&addr_bytes);
                let balance = entry.balance.parse::<u64>().ok()?;
                Some((address, U256::from_u64(balance)))
            })
            .collect()
    }

    pub fn default_testnet() -> Self {
        Self {
            chain_id: 41454,
            timestamp: 0,
            validators: vec![],
            alloc: HashMap::new(),
            block_time_ms: 1000,
            max_block_txs: 1000,
        }
    }
}
