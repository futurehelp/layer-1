use monad_core::{Account, Address, H256, U256, keccak256};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tracing::info;

/// In-memory state database with optional RocksDB persistence
#[derive(Clone)]
pub struct StateDB {
    inner: Arc<RwLock<StateInner>>,
}

struct StateInner {
    accounts: HashMap<Address, Account>,
    storage: HashMap<Address, HashMap<H256, H256>>,
    snapshots: Vec<(HashMap<Address, Account>, HashMap<Address, HashMap<H256, H256>>)>,
    rocks: Option<rocksdb::DB>,
}

impl StateDB {
    /// Create a new in-memory state (no persistence)
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(StateInner {
                accounts: HashMap::new(),
                storage: HashMap::new(),
                snapshots: Vec::new(),
                rocks: None,
            })),
        }
    }

    /// Create a persistent state backed by RocksDB
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut opts = rocksdb::Options::default();
        opts.create_if_missing(true);
        opts.set_write_buffer_size(64 * 1024 * 1024); // 64MB write buffer
        opts.set_max_write_buffer_number(3);
        opts.set_target_file_size_base(64 * 1024 * 1024);

        let db = rocksdb::DB::open(&opts, path).map_err(|e| e.to_string())?;

        // Load existing accounts from disk
        let mut accounts = HashMap::new();
        let iter = db.iterator(rocksdb::IteratorMode::From(b"acct:", rocksdb::Direction::Forward));
        for item in iter {
            let (key, value) = item.map_err(|e| e.to_string())?;
            if !key.starts_with(b"acct:") {
                break;
            }
            if key.len() == 25 {
                // "acct:" + 20 bytes
                let mut addr_bytes = [0u8; 20];
                addr_bytes.copy_from_slice(&key[5..]);
                let addr = Address(addr_bytes);
                if let Ok(acct) = serde_json::from_slice::<Account>(&value) {
                    accounts.insert(addr, acct);
                }
            }
        }

        let count = accounts.len();
        info!(path = %path.display(), accounts = count, "opened persistent state");

        Ok(Self {
            inner: Arc::new(RwLock::new(StateInner {
                accounts,
                storage: HashMap::new(),
                snapshots: Vec::new(),
                rocks: Some(db),
            })),
        })
    }

    /// Persist an account to RocksDB (if open)
    fn persist_account(inner: &StateInner, address: &Address, account: &Account) {
        if let Some(ref db) = inner.rocks {
            let mut key = Vec::with_capacity(25);
            key.extend_from_slice(b"acct:");
            key.extend_from_slice(&address.0);
            let value = serde_json::to_vec(account).unwrap();
            let _ = db.put(&key, &value);
        }
    }

    /// Get account, returning default if not found
    pub fn get_account(&self, address: &Address) -> Account {
        let inner = self.inner.read();
        inner.accounts.get(address).cloned().unwrap_or_default()
    }

    /// Set account state
    pub fn set_account(&self, address: Address, account: Account) {
        let mut inner = self.inner.write();
        Self::persist_account(&inner, &address, &account);
        inner.accounts.insert(address, account);
    }

    /// Get balance
    pub fn get_balance(&self, address: &Address) -> U256 {
        self.get_account(address).balance
    }

    /// Set balance
    pub fn set_balance(&self, address: &Address, balance: U256) {
        let mut acct = self.get_account(address);
        acct.balance = balance;
        self.set_account(*address, acct);
    }

    /// Get nonce
    pub fn get_nonce(&self, address: &Address) -> u64 {
        self.get_account(address).nonce
    }

    /// Increment nonce
    pub fn increment_nonce(&self, address: &Address) {
        let mut acct = self.get_account(address);
        acct.nonce += 1;
        self.set_account(*address, acct);
    }

    /// Get storage value
    pub fn get_storage(&self, address: &Address, key: &H256) -> H256 {
        let inner = self.inner.read();
        inner
            .storage
            .get(address)
            .and_then(|s| s.get(key))
            .copied()
            .unwrap_or(H256::zero())
    }

    /// Set storage value
    pub fn set_storage(&self, address: &Address, key: H256, value: H256) {
        let mut inner = self.inner.write();
        inner
            .storage
            .entry(*address)
            .or_default()
            .insert(key, value);
    }

    /// Check if account exists
    pub fn account_exists(&self, address: &Address) -> bool {
        let inner = self.inner.read();
        inner.accounts.contains_key(address)
    }

    /// Take a snapshot for rollback
    pub fn snapshot(&self) -> usize {
        let mut inner = self.inner.write();
        let snap = (inner.accounts.clone(), inner.storage.clone());
        inner.snapshots.push(snap);
        inner.snapshots.len() - 1
    }

    /// Rollback to snapshot
    pub fn rollback(&self, snapshot_id: usize) {
        let mut inner = self.inner.write();
        if snapshot_id < inner.snapshots.len() {
            let (accounts, storage) = inner.snapshots[snapshot_id].clone();
            inner.accounts = accounts;
            inner.storage = storage;
            inner.snapshots.truncate(snapshot_id);
        }
    }

    /// Flush all accounts to disk
    pub fn flush(&self) {
        let inner = self.inner.read();
        if let Some(ref db) = inner.rocks {
            for (addr, acct) in &inner.accounts {
                let mut key = Vec::with_capacity(25);
                key.extend_from_slice(b"acct:");
                key.extend_from_slice(&addr.0);
                let value = serde_json::to_vec(acct).unwrap();
                let _ = db.put(&key, &value);
            }
            let _ = db.flush();
        }
    }

    /// Compute state root (simplified Merkle root of all accounts)
    pub fn compute_state_root(&self) -> H256 {
        let inner = self.inner.read();
        let mut sorted_accounts: Vec<_> = inner.accounts.iter().collect();
        sorted_accounts.sort_by_key(|(addr, _)| addr.0);

        let mut data = Vec::new();
        for (addr, acct) in &sorted_accounts {
            data.extend_from_slice(&addr.0);
            data.extend_from_slice(&acct.nonce.to_be_bytes());
            data.extend_from_slice(&acct.balance.0);
            data.extend_from_slice(&acct.code_hash.0);
        }

        if data.is_empty() {
            H256::zero()
        } else {
            keccak256(&data)
        }
    }

    /// Get total number of accounts
    pub fn account_count(&self) -> usize {
        let inner = self.inner.read();
        inner.accounts.len()
    }

    /// Get all accounts (for debugging)
    pub fn all_accounts(&self) -> Vec<(Address, Account)> {
        let inner = self.inner.read();
        inner.accounts.iter().map(|(a, b)| (*a, b.clone())).collect()
    }
}

impl Default for StateDB {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_state_balance() {
        let state = StateDB::new();
        let addr = Address([1u8; 20]);
        state.set_balance(&addr, U256::from_u64(1000));
        assert_eq!(state.get_balance(&addr).to_u64(), 1000);
    }

    #[test]
    fn test_state_snapshot_rollback() {
        let state = StateDB::new();
        let addr = Address([1u8; 20]);
        state.set_balance(&addr, U256::from_u64(100));

        let snap = state.snapshot();
        state.set_balance(&addr, U256::from_u64(200));
        assert_eq!(state.get_balance(&addr).to_u64(), 200);

        state.rollback(snap);
        assert_eq!(state.get_balance(&addr).to_u64(), 100);
    }

    #[test]
    fn test_state_root_deterministic() {
        let state = StateDB::new();
        let a1 = Address([1u8; 20]);
        let a2 = Address([2u8; 20]);
        state.set_balance(&a1, U256::from_u64(100));
        state.set_balance(&a2, U256::from_u64(200));
        let root1 = state.compute_state_root();
        let root2 = state.compute_state_root();
        assert_eq!(root1, root2);
        assert_ne!(root1, H256::zero());
    }

    #[test]
    fn test_persistent_state() {
        let dir = std::env::temp_dir().join("monad_test_state");
        let _ = std::fs::remove_dir_all(&dir);

        // Write state
        {
            let state = StateDB::open(&dir).unwrap();
            let addr = Address([0xAA; 20]);
            state.set_balance(&addr, U256::from_u64(5000));
            state.flush();
        }

        // Reopen and verify
        {
            let state = StateDB::open(&dir).unwrap();
            let addr = Address([0xAA; 20]);
            assert_eq!(state.get_balance(&addr).to_u64(), 5000);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
