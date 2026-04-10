use axum::{extract::State, response::Html, routing::{get, post}, Json, Router};
use monad_consensus::ConsensusEngine;
use monad_core::*;
use monad_crypto::Keypair;
use monad_l2::L2Manager;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tracing::info;

pub struct RpcState {
    pub consensus: Arc<ConsensusEngine>,
    pub l2_manager: Arc<L2Manager>,
    pub dev_private_key: Option<String>,
    pub dev_test_accounts: Vec<(String, String)>, // (address, private_key)
}

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: String,
    method: String,
    params: serde_json::Value,
    id: serde_json::Value,
}

#[derive(Serialize)]
struct JsonRpcResponse {
    jsonrpc: String,
    result: Option<serde_json::Value>,
    error: Option<JsonRpcError>,
    id: serde_json::Value,
}

#[derive(Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

impl JsonRpcResponse {
    fn success(id: serde_json::Value, result: serde_json::Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            result: Some(result),
            error: None,
            id,
        }
    }

    fn error(id: serde_json::Value, code: i64, message: String) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            result: None,
            error: Some(JsonRpcError { code, message }),
            id,
        }
    }
}

async fn handle_rpc(
    State(state): State<Arc<RpcState>>,
    Json(req): Json<JsonRpcRequest>,
) -> Json<JsonRpcResponse> {
    let result = match req.method.as_str() {
        "eth_blockNumber" => {
            let num = state.consensus.block_number();
            Ok(serde_json::json!(format!("0x{:x}", num)))
        }

        "eth_getBalance" => {
            let params: Vec<String> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(addr_hex) = params.first() {
                let addr_hex = addr_hex.strip_prefix("0x").unwrap_or(addr_hex);
                if let Ok(bytes) = hex::decode(addr_hex) {
                    let addr = Address::from_slice(&bytes);
                    let balance = state.consensus.state.get_balance(&addr);
                    Ok(serde_json::json!(format!("0x{:x}", balance.to_u64())))
                } else {
                    Err("invalid address".to_string())
                }
            } else {
                Err("missing address parameter".to_string())
            }
        }

        "eth_getBlockByNumber" => {
            let params: Vec<serde_json::Value> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            let block_num = if let Some(num_val) = params.first() {
                match num_val.as_str() {
                    Some("latest") => Some(state.consensus.block_number()),
                    Some(hex_str) => {
                        let hex_str = hex_str.strip_prefix("0x").unwrap_or(hex_str);
                        u64::from_str_radix(hex_str, 16).ok()
                    }
                    _ => num_val.as_u64(),
                }
            } else {
                None
            };

            if let Some(num) = block_num {
                if let Some(block) = state.consensus.get_block(num) {
                    Ok(serde_json::json!({
                        "number": format!("0x{:x}", block.number()),
                        "hash": format!("{}", block.hash()),
                        "parentHash": format!("{}", block.header.parent_hash),
                        "stateRoot": format!("{}", block.header.state_root),
                        "timestamp": format!("0x{:x}", block.header.timestamp),
                        "proposer": format!("{}", block.header.proposer),
                        "transactions": block.transactions.len(),
                    }))
                } else {
                    Ok(serde_json::Value::Null)
                }
            } else {
                Err("invalid block number".to_string())
            }
        }

        "eth_sendRawTransaction" => {
            let params: Vec<String> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(tx_hex) = params.first() {
                let tx_hex = tx_hex.strip_prefix("0x").unwrap_or(tx_hex);
                if let Ok(tx_bytes) = hex::decode(tx_hex) {
                    if let Ok(signed_tx) = serde_json::from_slice::<SignedTransaction>(&tx_bytes) {
                        let tx_hash = signed_tx.hash();
                        state.consensus.submit_transaction(signed_tx);
                        Ok(serde_json::json!(format!("{}", tx_hash)))
                    } else {
                        Err("invalid transaction encoding".to_string())
                    }
                } else {
                    Err("invalid hex".to_string())
                }
            } else {
                Err("missing transaction data".to_string())
            }
        }

        // Convenience: send a transfer with JSON params
        "eth_sendTransaction" => {
            let params: Vec<serde_json::Value> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(tx_obj) = params.first() {
                let from_hex = tx_obj["from"].as_str().unwrap_or("");
                let to_hex = tx_obj["to"].as_str().unwrap_or("");
                let value = tx_obj["value"].as_u64().unwrap_or(0);
                let private_key = tx_obj["privateKey"].as_str().unwrap_or("");

                if private_key.is_empty() {
                    return Json(JsonRpcResponse::error(req.id, -32602, "privateKey required".into()));
                }

                let pk = private_key.strip_prefix("0x").unwrap_or(private_key);
                match Keypair::from_private_key_hex(pk) {
                    Ok(keypair) => {
                        let from_hex = from_hex.strip_prefix("0x").unwrap_or(from_hex);
                        let to_hex = to_hex.strip_prefix("0x").unwrap_or(to_hex);
                        let from = hex::decode(from_hex)
                            .map(|b| Address::from_slice(&b))
                            .unwrap_or(keypair.address());
                        let to = hex::decode(to_hex)
                            .map(|b| Address::from_slice(&b))
                            .unwrap_or(Address::zero());

                        let nonce = state.consensus.state.get_nonce(&from);
                        let tx = Transaction::transfer(from, to, U256::from_u64(value), nonce);
                        let signed = keypair.sign_transaction(tx);
                        let tx_hash = signed.hash();
                        state.consensus.submit_transaction(signed);
                        Ok(serde_json::json!(format!("{}", tx_hash)))
                    }
                    Err(e) => Err(format!("invalid private key: {}", e)),
                }
            } else {
                Err("missing transaction parameters".to_string())
            }
        }

        "eth_getTransactionReceipt" => {
            let params: Vec<String> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(hash_hex) = params.first() {
                let hash_hex = hash_hex.strip_prefix("0x").unwrap_or(hash_hex);
                if let Ok(bytes) = hex::decode(hash_hex) {
                    let hash = H256::from_slice(&bytes);
                    if let Some(receipt) = state.consensus.get_receipt(&hash) {
                        Ok(serde_json::json!({
                            "transactionHash": format!("{}", receipt.tx_hash),
                            "blockNumber": format!("0x{:x}", receipt.block_number),
                            "blockHash": format!("{}", receipt.block_hash),
                            "status": if receipt.status { "0x1" } else { "0x0" },
                            "gasUsed": format!("0x{:x}", receipt.gas_used),
                        }))
                    } else {
                        Ok(serde_json::Value::Null)
                    }
                } else {
                    Err("invalid hash".to_string())
                }
            } else {
                Err("missing hash parameter".to_string())
            }
        }

        // === L2 Methods ===
        "l2_createChain" => {
            let params: Vec<serde_json::Value> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            let name = params
                .first()
                .and_then(|v| v["name"].as_str())
                .unwrap_or("unnamed");
            let chain_id = state.l2_manager.create_chain(name);
            Ok(serde_json::json!({
                "chainId": chain_id,
                "name": name,
                "status": "active"
            }))
        }

        "l2_listChains" => {
            let chains = state.l2_manager.list_chains();
            Ok(serde_json::json!(chains))
        }

        "l2_sendTransaction" => {
            let params: Vec<serde_json::Value> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(tx_obj) = params.first() {
                let chain_id = tx_obj["chainId"].as_u64().unwrap_or(0);
                let private_key = tx_obj["privateKey"].as_str().unwrap_or("");
                let to_hex = tx_obj["to"].as_str().unwrap_or("");
                let value = tx_obj["value"].as_u64().unwrap_or(0);

                let pk = private_key.strip_prefix("0x").unwrap_or(private_key);
                match Keypair::from_private_key_hex(pk) {
                    Ok(keypair) => {
                        let to_hex = to_hex.strip_prefix("0x").unwrap_or(to_hex);
                        let to = hex::decode(to_hex)
                            .map(|b| Address::from_slice(&b))
                            .unwrap_or(Address::zero());

                        let nonce = state.l2_manager.get_nonce(chain_id, &keypair.address());
                        let tx = Transaction::transfer(
                            keypair.address(),
                            to,
                            U256::from_u64(value),
                            nonce,
                        );
                        let signed = keypair.sign_transaction(tx);
                        let tx_hash = signed.hash();

                        match state.l2_manager.submit_transaction(chain_id, signed) {
                            Ok(_) => Ok(serde_json::json!({
                                "txHash": format!("{}", tx_hash),
                                "chainId": chain_id
                            })),
                            Err(e) => Err(format!("l2 error: {}", e)),
                        }
                    }
                    Err(e) => Err(format!("invalid private key: {}", e)),
                }
            } else {
                Err("missing parameters".to_string())
            }
        }

        "l2_getBalance" => {
            let params: Vec<serde_json::Value> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(obj) = params.first() {
                let chain_id = obj["chainId"].as_u64().unwrap_or(0);
                let addr_hex = obj["address"].as_str().unwrap_or("");
                let addr_hex = addr_hex.strip_prefix("0x").unwrap_or(addr_hex);
                if let Ok(bytes) = hex::decode(addr_hex) {
                    let addr = Address::from_slice(&bytes);
                    let balance = state.l2_manager.get_balance(chain_id, &addr);
                    Ok(serde_json::json!({
                        "balance": format!("0x{:x}", balance.to_u64()),
                        "chainId": chain_id
                    }))
                } else {
                    Err("invalid address".to_string())
                }
            } else {
                Err("missing parameters".to_string())
            }
        }

        "l2_submitBatch" => {
            let params: Vec<serde_json::Value> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(obj) = params.first() {
                let chain_id = obj["chainId"].as_u64().unwrap_or(0);
                let private_key = obj["privateKey"].as_str().unwrap_or("");

                let pk = private_key.strip_prefix("0x").unwrap_or(private_key);
                match Keypair::from_private_key_hex(pk) {
                    Ok(keypair) => {
                        match state.l2_manager.produce_batch(chain_id) {
                            Ok(batch) => {
                                // Submit settlement tx to L1
                                let nonce = state.consensus.state.get_nonce(&keypair.address());
                                let settlement_tx = Transaction::l2_settlement(
                                    keypair.address(),
                                    chain_id,
                                    batch.state_root,
                                    nonce,
                                );
                                let signed = keypair.sign_transaction(settlement_tx);
                                let tx_hash = signed.hash();
                                state.consensus.submit_transaction(signed);

                                Ok(serde_json::json!({
                                    "batchId": batch.batch_number,
                                    "stateRoot": format!("{}", batch.state_root),
                                    "txCount": batch.tx_count,
                                    "l1TxHash": format!("{}", tx_hash),
                                    "chainId": chain_id
                                }))
                            }
                            Err(e) => Err(format!("batch error: {}", e)),
                        }
                    }
                    Err(e) => Err(format!("invalid private key: {}", e)),
                }
            } else {
                Err("missing parameters".to_string())
            }
        }

        "l2_getChainInfo" => {
            let params: Vec<u64> = serde_json::from_value(req.params.clone())
                .unwrap_or_default();
            if let Some(&chain_id) = params.first() {
                match state.l2_manager.get_chain_info(chain_id) {
                    Some(info) => Ok(serde_json::json!(info)),
                    None => Err("chain not found".to_string()),
                }
            } else {
                Err("missing chain_id".to_string())
            }
        }

        "dev_getInfo" => {
            let pk = state.dev_private_key.clone().unwrap_or_default();
            let accounts: Vec<serde_json::Value> = state.dev_test_accounts.iter().map(|(addr, key)| {
                serde_json::json!({"address": addr, "privateKey": key})
            }).collect();
            Ok(serde_json::json!({
                "privateKey": pk,
                "testAccounts": accounts,
                "chainId": 41454
            }))
        }

        "quantum_getSecurityInfo" => {
            let hybrid_info = monad_crypto::HybridKeypair::security_info();
            let key_info = monad_crypto::QuantumKeypair::key_info();
            Ok(serde_json::json!({
                "hybrid": hybrid_info,
                "dilithium": key_info,
                "status": "ACTIVE",
                "protection": "All BFT consensus votes are quantum-hardened with CRYSTALS-Dilithium3 (NIST FIPS 204)"
            }))
        }

        "l2_sequencerStatus" => {
            let status = state.l2_manager.sequencer_status();
            Ok(serde_json::json!(status))
        }

        _ => Err(format!("method not found: {}", req.method)),
    };

    Json(match result {
        Ok(val) => JsonRpcResponse::success(req.id, val),
        Err(msg) => JsonRpcResponse::error(req.id, -32601, msg),
    })
}

async fn handle_status(State(state): State<Arc<RpcState>>) -> Html<String> {
    let block_num = state.consensus.block_number();
    let latest = state.consensus.latest_block();
    let l2_chains = state.l2_manager.list_chains();
    let account_count = state.consensus.state.account_count();
    let seq_status = state.l2_manager.sequencer_status();

    // Recent blocks
    let mut block_rows = String::new();
    for i in (block_num.saturating_sub(14)..=block_num).rev() {
        if let Some(block) = state.consensus.get_block(i) {
            let txs = block.transactions.len();
            let hash = format!("{}", block.hash());
            let sr = format!("{}", block.header.state_root);
            let tx_class = if txs > 0 { "has-tx" } else { "" };
            let tx_badge = if txs > 0 {
                format!(r#"<span class="tx-badge">{} tx</span>"#, txs)
            } else {
                String::new()
            };
            let is_latest = i == block_num;
            let row_class = if is_latest { "latest" } else { "" };
            block_rows.push_str(&format!(
                r#"<div class="block-row {} {}"><span class="block-num">#{}</span><span class="block-hash">{}</span><span class="block-sr">{}</span>{}</div>"#,
                row_class, tx_class, i, &hash[..18], &sr[..18], tx_badge
            ));
        }
    }

    // L2 chain cards
    let l2_cards: String = if l2_chains.is_empty() {
        r#"<div class="empty">No L2 chains — click "Run Full Demo" on <a href="http://localhost:3000">localhost:3000</a></div>"#.to_string()
    } else {
        l2_chains.iter().map(|c| {
            let pending_class = if c.pending_txs > 0 { "pending-active" } else { "" };
            format!(
                r#"<div class="l2-card"><div class="l2-header"><span class="l2-name">{name}</span><span class="l2-id">ID:{id}</span></div><div class="l2-stats"><div class="l2-stat"><span class="l2-stat-label">Block</span><span class="l2-stat-val">{block}</span></div><div class="l2-stat"><span class="l2-stat-label">Batches</span><span class="l2-stat-val cyan">{batches}</span></div><div class="l2-stat {pending_class}"><span class="l2-stat-label">Pending</span><span class="l2-stat-val">{pending}</span></div></div><div class="l2-seq"><span class="dot-sm"></span>SEQUENCER</div></div>"#,
                name = c.name, id = c.chain_id, block = c.block_number,
                batches = c.total_batches, pending = c.pending_txs, pending_class = pending_class
            )
        }).collect()
    };

    let total_l2_batches: usize = l2_chains.iter().map(|c| c.total_batches).sum();
    let total_l2_pending: usize = l2_chains.iter().map(|c| c.pending_txs).sum();

    let html = format!(r##"<!DOCTYPE html>
<html><head>
<meta charset="utf-8"><meta http-equiv="refresh" content="2">
<title>Monad L1 Node</title>
<style>
*{{margin:0;padding:0;box-sizing:border-box}}
body{{background:#0a0a0f;color:#e4e4e7;font-family:system-ui,-apple-system,sans-serif;padding:24px;
background-image:linear-gradient(rgba(255,255,255,.015) 1px,transparent 1px),linear-gradient(90deg,rgba(255,255,255,.015) 1px,transparent 1px);background-size:40px 40px}}
.container{{max-width:1100px;margin:0 auto}}
.header{{display:flex;align-items:center;justify-content:space-between;margin-bottom:24px}}
h1{{font-size:24px}}
h1 span{{background:linear-gradient(135deg,#a855f7,#6366f1,#06b6d4);-webkit-background-clip:text;-webkit-text-fill-color:transparent}}
.header-right{{display:flex;align-items:center;gap:12px}}
.badge{{background:rgba(255,255,255,.03);border:1px solid rgba(255,255,255,.06);border-radius:12px;padding:8px 16px;font-size:13px}}
.badge-block{{font-family:'SF Mono',Consolas,monospace;font-size:18px;font-weight:700;background:linear-gradient(135deg,#a855f7,#6366f1);-webkit-background-clip:text;-webkit-text-fill-color:transparent}}
.sub{{color:#666;font-size:12px;margin-bottom:24px}}
.dot{{display:inline-block;width:7px;height:7px;border-radius:50%;background:#22c55e;margin-right:6px;animation:pulse 2s ease-in-out infinite}}
.dot-sm{{display:inline-block;width:5px;height:5px;border-radius:50%;background:#22c55e;margin-right:4px;animation:pulse 2s ease-in-out infinite}}
@keyframes pulse{{0%,100%{{opacity:1}}50%{{opacity:.3}}}}

.stats{{display:grid;grid-template-columns:repeat(6,1fr);gap:8px;margin-bottom:20px}}
.stat{{background:rgba(255,255,255,.03);border:1px solid rgba(255,255,255,.06);border-radius:12px;padding:14px}}
.stat .label{{font-size:9px;color:#666;text-transform:uppercase;letter-spacing:1px;margin-bottom:4px}}
.stat .val{{font-size:20px;font-weight:700}}
.purple{{background:linear-gradient(135deg,#a855f7,#6366f1);-webkit-background-clip:text;-webkit-text-fill-color:transparent}}
.green{{color:#22c55e}}.cyan{{color:#06b6d4}}.orange{{color:#f97316}}.red{{color:#ef4444}}

.cols{{display:grid;grid-template-columns:1fr 1fr;gap:12px;margin-bottom:12px}}
.section{{background:rgba(255,255,255,.03);border:1px solid rgba(255,255,255,.06);border-radius:12px;padding:16px}}
.section h2{{font-size:10px;color:#555;text-transform:uppercase;letter-spacing:1px;margin-bottom:10px}}

.block-row{{display:flex;align-items:center;gap:10px;padding:6px 10px;border-radius:8px;margin-bottom:2px;font-size:12px;transition:background .2s}}
.block-row:hover{{background:rgba(255,255,255,.03)}}
.block-row.latest{{background:rgba(168,85,247,.06);border:1px solid rgba(168,85,247,.15)}}
.block-row.has-tx{{border-left:2px solid #06b6d4}}
.block-num{{font-family:'SF Mono',Consolas,monospace;font-weight:700;width:50px;color:#888}}
.block-row.latest .block-num{{background:linear-gradient(135deg,#a855f7,#06b6d4);-webkit-background-clip:text;-webkit-text-fill-color:transparent}}
.block-hash{{font-family:'SF Mono',Consolas,monospace;font-size:10px;color:#444;flex:1}}
.block-sr{{font-family:'SF Mono',Consolas,monospace;font-size:10px;color:#333;width:100px}}
.tx-badge{{background:#06b6d4;color:#000;font-size:9px;font-weight:700;padding:2px 8px;border-radius:6px}}

.l2-card{{background:rgba(255,255,255,.02);border:1px solid rgba(255,255,255,.06);border-radius:10px;padding:12px;margin-bottom:8px}}
.l2-header{{display:flex;justify-content:space-between;align-items:center;margin-bottom:8px}}
.l2-name{{font-weight:600;font-size:13px}}
.l2-id{{font-family:'SF Mono',Consolas,monospace;font-size:10px;color:#a855f7;background:rgba(168,85,247,.1);padding:2px 8px;border-radius:6px}}
.l2-stats{{display:grid;grid-template-columns:repeat(3,1fr);gap:8px;margin-bottom:6px}}
.l2-stat{{text-align:center}}
.l2-stat-label{{font-size:8px;color:#555;text-transform:uppercase;letter-spacing:.5px;display:block}}
.l2-stat-val{{font-family:'SF Mono',Consolas,monospace;font-size:14px;font-weight:700;color:#ccc}}
.l2-stat-val.cyan{{color:#06b6d4}}
.l2-stat.pending-active .l2-stat-val{{color:#f97316;animation:pulse 1s ease-in-out infinite}}
.l2-seq{{font-size:8px;color:#22c55e;text-transform:uppercase;letter-spacing:1px}}
.empty{{text-align:center;color:#444;padding:24px;font-size:13px}}
.empty a{{color:#a855f7}}
a{{color:#a855f7;text-decoration:none}}a:hover{{text-decoration:underline}}
.footer{{text-align:center;color:#333;font-size:11px;margin-top:20px}}
</style>
</head><body>
<div class="container">
<div class="header">
<div>
<h1><span>Monad L1 Node</span></h1>
<p class="sub"><span class="dot"></span>Live &mdash; auto-refreshes 2s</p>
</div>
<div class="header-right">
<div class="badge"><span class="dot"></span> Connected</div>
<div class="badge"><span class="badge-block">#{block_num}</span></div>
</div>
</div>

<div class="stats">
<div class="stat"><div class="label">Block Height</div><div class="val purple">#{block_num}</div></div>
<div class="stat"><div class="label">Chain ID</div><div class="val cyan">{chain_id}</div></div>
<div class="stat"><div class="label">Accounts</div><div class="val green">{account_count}</div></div>
<div class="stat"><div class="label">L2 Chains</div><div class="val orange">{l2_count}</div></div>
<div class="stat"><div class="label">L2 Batches</div><div class="val cyan">{total_batches}</div></div>
<div class="stat"><div class="label">Sequencer</div><div class="val {seq_color}">{seq_label}</div></div>
<div class="stat"><div class="label">Quantum Shield</div><div class="val green">ACTIVE</div></div>
</div>

<div class="cols">
<div class="section">
<h2>L1 Blocks (latest 15)</h2>
{block_rows}
</div>

<div class="section">
<h2>L2 Private Chains</h2>
{l2_cards}
</div>
</div>

<div class="section">
<h2>Latest Block Detail</h2>
<div style="display:grid;grid-template-columns:1fr 1fr;gap:4px;font-size:12px">
<div style="color:#666">Number</div><div class="mono" style="font-family:monospace;color:#aaa">{block_num}</div>
<div style="color:#666">Hash</div><div class="mono" style="font-family:monospace;font-size:10px;color:#aaa;word-break:break-all">{block_hash}</div>
<div style="color:#666">State Root</div><div class="mono" style="font-family:monospace;font-size:10px;color:#aaa;word-break:break-all">{state_root}</div>
<div style="color:#666">Transactions</div><div>{tx_count}</div>
<div style="color:#666">Proposer</div><div class="mono" style="font-family:monospace;font-size:10px;color:#aaa;word-break:break-all">{proposer}</div>
</div>
</div>

<div class="section">
<h2>Quantum Security (NIST FIPS 204)</h2>
<div style="display:grid;grid-template-columns:1fr 1fr;gap:4px;font-size:12px">
<div style="color:#666">Algorithm</div><div style="color:#22c55e;font-weight:700">CRYSTALS-Dilithium3 + Ed25519</div>
<div style="color:#666">Mode</div><div style="color:#aaa">Hybrid (both must validate)</div>
<div style="color:#666">NIST Security Level</div><div style="color:#06b6d4;font-weight:700">Level 3 (128-bit post-quantum)</div>
<div style="color:#666">Hardness Assumption</div><div style="color:#aaa">Module-LWE (Lattice-based)</div>
<div style="color:#666">Signature Size</div><div style="color:#aaa">3,357 bytes (64 Ed25519 + 3,293 Dilithium3)</div>
<div style="color:#666">Quantum Status</div><div style="color:#22c55e;font-weight:700">PROTECTED</div>
</div>
</div>

<div class="footer">
JSON-RPC endpoint &mdash; Dashboard at <a href="http://localhost:3000">localhost:3000</a>
</div>
</div>
</body></html>"##,
        block_num = block_num,
        chain_id = latest.header.chain_id,
        account_count = account_count,
        l2_count = l2_chains.len(),
        total_batches = total_l2_batches,
        block_hash = latest.hash(),
        state_root = latest.header.state_root,
        tx_count = latest.transactions.len(),
        proposer = latest.header.proposer,
        block_rows = block_rows,
        l2_cards = l2_cards,
        seq_color = if seq_status.active { "green" } else { "orange" },
        seq_label = if seq_status.active { "ACTIVE" } else { "IDLE" },
    );
    Html(html)
}

pub async fn start_rpc_server(state: Arc<RpcState>, port: u16) -> anyhow::Result<()> {
    let app = Router::new()
        .route("/", get(handle_status).post(handle_rpc))
        .layer(CorsLayer::permissive())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{}", port)).await?;
    info!(port, "JSON-RPC server started");
    axum::serve(listener, app).await?;
    Ok(())
}
