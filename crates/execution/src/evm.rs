//! Real EVM execution via revm
//!
//! Bridges our StateDB to revm's Database trait so we can execute
//! actual EVM bytecode (Solidity contracts, etc.)

use crate::{ExecResult, EvmLog};
use monad_core::*;
use monad_state::StateDB;
use revm::{
    db::{CacheDB, EmptyDB},
    primitives::{
        AccountInfo, Address as RevmAddress, Bytecode, Bytes, ExecutionResult, Output,
        TransactTo, TxEnv, U256 as RevmU256, B256,
    },
    Evm,
};
use std::collections::HashSet;

/// Convert our Address to revm Address
fn to_revm_addr(addr: &Address) -> RevmAddress {
    RevmAddress::from_slice(&addr.0)
}

/// Convert revm Address to our Address
fn from_revm_addr(addr: &RevmAddress) -> Address {
    let bytes: [u8; 20] = addr.0.into();
    Address(bytes)
}

/// Convert our U256 to revm U256
fn to_revm_u256(val: &U256) -> RevmU256 {
    RevmU256::from_be_bytes(val.0)
}

/// Convert our H256 to revm B256
fn to_revm_b256(val: &H256) -> B256 {
    B256::from_slice(&val.0)
}

/// Build a CacheDB from our StateDB with relevant accounts loaded
fn build_cache_db(state: &StateDB, addresses: &[Address]) -> CacheDB<EmptyDB> {
    let mut db = CacheDB::new(EmptyDB::default());

    for addr in addresses {
        let acct = state.get_account(addr);
        let revm_addr = to_revm_addr(addr);
        let info = AccountInfo {
            balance: to_revm_u256(&acct.balance),
            nonce: acct.nonce,
            code_hash: to_revm_b256(&acct.code_hash),
            code: if acct.code_hash != H256::zero() {
                // Load contract code from state storage
                let code_bytes = state.get_storage(addr, &acct.code_hash);
                Some(Bytecode::new_raw(Bytes::from(code_bytes.0.to_vec())))
            } else {
                None
            },
        };
        db.insert_account_info(revm_addr, info);
    }

    db
}

/// Apply CacheDB changes back to our StateDB
fn apply_cache_to_state(state: &StateDB, db: &CacheDB<EmptyDB>) {
    for (addr, acct) in db.accounts.iter() {
        let our_addr = from_revm_addr(addr);
        let info = &acct.info;
        let mut account = state.get_account(&our_addr);
        account.balance = U256(info.balance.to_be_bytes());
        account.nonce = info.nonce;
        if let Some(ref code) = info.code {
            let code_bytes = code.bytes();
            if !code_bytes.is_empty() {
                let code_hash = monad_core::keccak256(&code_bytes);
                account.code_hash = code_hash;
                // Store code in state storage
                state.set_storage(&our_addr, code_hash, H256::from_slice(&code_bytes[..32.min(code_bytes.len())]));
            }
        }
        state.set_account(our_addr, account);
    }
}

/// Execute an EVM transaction (contract call or deployment)
pub fn execute_evm_tx(state: &StateDB, tx: &Transaction) -> ExecResult {
    let tx_hash = tx.hash();
    let from = to_revm_addr(&tx.from);
    let to = to_revm_addr(&tx.to);

    // Build cache DB with sender and receiver
    let mut db = build_cache_db(state, &[tx.from, tx.to]);

    // Ensure sender has balance
    let sender_info = db.accounts.get(&from).map(|a| a.info.clone()).unwrap_or_default();
    if sender_info.balance < to_revm_u256(&tx.value) {
        return ExecResult {
            tx_hash, success: false, gas_used: 0,
            reads: HashSet::new(), writes: HashSet::new(),
            error: Some("insufficient balance for EVM tx".into()),
            output: vec![], contract_address: None, logs: vec![],
        };
    }

    let is_create = tx.to == Address::zero() && !tx.data.is_empty();

    let evm_result = {
        let mut evm = Evm::builder()
            .with_db(&mut db)
            .modify_tx_env(|tx_env: &mut TxEnv| {
                tx_env.caller = from;
                tx_env.value = to_revm_u256(&tx.value);
                tx_env.data = Bytes::from(tx.data.clone());
                tx_env.gas_limit = tx.gas_limit;
                tx_env.gas_price = to_revm_u256(&tx.gas_price);
                tx_env.nonce = Some(tx.nonce);
                if is_create {
                    tx_env.transact_to = TransactTo::Create;
                } else {
                    tx_env.transact_to = TransactTo::Call(to);
                }
            })
            .build();
        evm.transact_commit()
    }; // evm dropped here, db no longer borrowed

    match evm_result {
        Ok(result) => {
            let (success, gas_used, output, contract_address, logs) = match result {
                ExecutionResult::Success { gas_used, output, logs, .. } => {
                    let (out_bytes, contract_addr) = match output {
                        Output::Call(bytes) => (bytes.to_vec(), None),
                        Output::Create(bytes, addr) => (
                            bytes.to_vec(),
                            addr.map(|a| from_revm_addr(&a)),
                        ),
                    };
                    let evm_logs: Vec<EvmLog> = logs.iter().map(|l| EvmLog {
                        address: from_revm_addr(&l.address),
                        topics: l.topics().iter().map(|t| H256(t.0)).collect(),
                        data: l.data.data.to_vec(),
                    }).collect();
                    (true, gas_used, out_bytes, contract_addr, evm_logs)
                }
                ExecutionResult::Revert { gas_used, output, .. } => {
                    (false, gas_used, output.to_vec(), None, vec![])
                }
                ExecutionResult::Halt { gas_used, reason, .. } => {
                    (false, gas_used, format!("{:?}", reason).into_bytes(), None, vec![])
                }
            };

            // Apply state changes back
            apply_cache_to_state(state, &db);

            ExecResult {
                tx_hash, success, gas_used,
                reads: HashSet::new(), writes: HashSet::new(),
                error: if success { None } else { Some(String::from_utf8_lossy(&output).to_string()) },
                output, contract_address, logs,
            }
        }
        Err(e) => ExecResult {
            tx_hash, success: false, gas_used: 0,
            reads: HashSet::new(), writes: HashSet::new(),
            error: Some(format!("EVM error: {:?}", e)),
            output: vec![], contract_address: None, logs: vec![],
        },
    }
}

/// Execute a read-only EVM call (eth_call)
pub fn eth_call(state: &StateDB, from: Address, to: Address, data: Vec<u8>, value: U256) -> Result<Vec<u8>, String> {
    let mut db = build_cache_db(state, &[from, to]);

    let mut evm = Evm::builder()
        .with_db(&mut db)
        .modify_tx_env(|tx_env: &mut TxEnv| {
            tx_env.caller = to_revm_addr(&from);
            tx_env.transact_to = TransactTo::Call(to_revm_addr(&to));
            tx_env.value = to_revm_u256(&value);
            tx_env.data = Bytes::from(data);
            tx_env.gas_limit = 30_000_000;
            tx_env.nonce = None; // Don't check nonce for eth_call
        })
        .build();

    match evm.transact() {
        Ok(result) => {
            match result.result {
                ExecutionResult::Success { output, .. } => {
                    match output {
                        Output::Call(bytes) => Ok(bytes.to_vec()),
                        Output::Create(bytes, _) => Ok(bytes.to_vec()),
                    }
                }
                ExecutionResult::Revert { output, .. } => {
                    Err(format!("revert: 0x{}", hex::encode(&output)))
                }
                ExecutionResult::Halt { reason, .. } => {
                    Err(format!("halt: {:?}", reason))
                }
            }
        }
        Err(e) => Err(format!("evm error: {:?}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_evm_simple_transfer() {
        let state = StateDB::new();
        let from = Address([0xAA; 20]);
        let to = Address([0xBB; 20]);
        state.set_balance(&from, U256::from_u64(1_000_000));

        let tx = Transaction {
            tx_type: TxType::ContractCall,
            nonce: 0,
            from,
            to,
            value: U256::from_u64(1000),
            data: vec![],
            gas_limit: 21000,
            gas_price: U256::from_u64(0),
            chain_id: 1,
        };

        let result = execute_evm_tx(&state, &tx);
        assert!(result.success, "EVM transfer failed: {:?}", result.error);
    }

    #[test]
    fn test_eth_call() {
        let state = StateDB::new();
        let from = Address([0xAA; 20]);
        let to = Address([0xBB; 20]);
        state.set_balance(&from, U256::from_u64(1_000_000));

        // Simple call to EOA returns empty
        let result = eth_call(&state, from, to, vec![], U256::zero());
        assert!(result.is_ok());
    }
}
