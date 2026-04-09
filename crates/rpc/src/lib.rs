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

    let l2_rows: String = if l2_chains.is_empty() {
        r#"<tr><td colspan="5" style="text-align:center;color:#666">No L2 chains created yet</td></tr>"#.to_string()
    } else {
        l2_chains.iter().map(|c| format!(
            r#"<tr><td><span class="mono">{}</span></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>"#,
            c.chain_id, c.name, c.block_number, c.total_batches, c.pending_txs
        )).collect()
    };

    let html = format!(r##"<!DOCTYPE html>
<html><head>
<meta charset="utf-8"><meta http-equiv="refresh" content="2">
<title>Monad L1 Node</title>
<style>
*{{margin:0;padding:0;box-sizing:border-box}}
body{{background:#0a0a0f;color:#e4e4e7;font-family:system-ui,sans-serif;padding:40px;
background-image:linear-gradient(rgba(255,255,255,.02) 1px,transparent 1px),linear-gradient(90deg,rgba(255,255,255,.02) 1px,transparent 1px);background-size:40px 40px}}
.container{{max-width:900px;margin:0 auto}}
h1{{font-size:28px;margin-bottom:4px}}
h1 span{{background:linear-gradient(135deg,#a855f7,#6366f1,#06b6d4);-webkit-background-clip:text;-webkit-text-fill-color:transparent}}
.sub{{color:#888;font-size:13px;margin-bottom:32px}}
.grid{{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:12px;margin-bottom:32px}}
.card{{background:rgba(255,255,255,.03);border:1px solid rgba(255,255,255,.06);border-radius:16px;padding:20px}}
.card .label{{font-size:11px;color:#888;text-transform:uppercase;letter-spacing:.5px;margin-bottom:6px}}
.card .value{{font-size:24px;font-weight:700}}
.card .value.purple{{background:linear-gradient(135deg,#a855f7,#6366f1);-webkit-background-clip:text;-webkit-text-fill-color:transparent}}
.card .value.green{{color:#22c55e}}
.card .value.cyan{{color:#06b6d4}}
.card .value.orange{{color:#f97316}}
.mono{{font-family:'SF Mono',Consolas,monospace;font-size:12px;color:#aaa}}
table{{width:100%;border-collapse:collapse;margin-top:8px}}
th{{text-align:left;font-size:11px;color:#888;text-transform:uppercase;letter-spacing:.5px;padding:8px 12px;border-bottom:1px solid rgba(255,255,255,.06)}}
td{{padding:8px 12px;font-size:13px;border-bottom:1px solid rgba(255,255,255,.03)}}
.section{{background:rgba(255,255,255,.03);border:1px solid rgba(255,255,255,.06);border-radius:16px;padding:20px;margin-bottom:16px}}
.section h2{{font-size:13px;color:#888;text-transform:uppercase;letter-spacing:.5px;margin-bottom:12px}}
.dot{{display:inline-block;width:8px;height:8px;border-radius:50%;background:#22c55e;margin-right:8px;animation:pulse 2s ease-in-out infinite}}
@keyframes pulse{{0%,100%{{opacity:1}}50%{{opacity:.4}}}}
a{{color:#a855f7;text-decoration:none}}a:hover{{text-decoration:underline}}
</style>
</head><body>
<div class="container">
<h1><span>Monad L1 Node</span></h1>
<p class="sub"><span class="dot"></span>Live &mdash; auto-refreshes every 2s &mdash; Dashboard at <a href="http://localhost:3000">localhost:3000</a></p>

<div class="grid">
<div class="card"><div class="label">Block Height</div><div class="value purple">#{block_num}</div></div>
<div class="card"><div class="label">Chain ID</div><div class="value cyan">{chain_id}</div></div>
<div class="card"><div class="label">Accounts</div><div class="value green">{account_count}</div></div>
<div class="card"><div class="label">L2 Chains</div><div class="value orange">{l2_count}</div></div>
<div class="card"><div class="label">Sequencer</div><div class="value {seq_color}">{seq_label}</div></div>
</div>

<div class="section">
<h2>Latest Block</h2>
<table>
<tr><th>Field</th><th>Value</th></tr>
<tr><td>Number</td><td class="mono">{block_num}</td></tr>
<tr><td>Hash</td><td class="mono">{block_hash}</td></tr>
<tr><td>State Root</td><td class="mono">{state_root}</td></tr>
<tr><td>Transactions</td><td>{tx_count}</td></tr>
<tr><td>Proposer</td><td class="mono">{proposer}</td></tr>
</table>
</div>

<div class="section">
<h2>L2 Chains</h2>
<table>
<tr><th>Chain ID</th><th>Name</th><th>Block</th><th>Batches</th><th>Pending TXs</th></tr>
{l2_rows}
</table>
</div>

<div style="text-align:center;margin-top:32px;color:#444;font-size:12px">
JSON-RPC endpoint &mdash; POST to this URL
</div>
</div>
</body></html>"##,
        block_num = block_num,
        chain_id = latest.header.chain_id,
        account_count = account_count,
        l2_count = l2_chains.len(),
        block_hash = latest.hash(),
        state_root = latest.header.state_root,
        tx_count = latest.transactions.len(),
        proposer = latest.header.proposer,
        l2_rows = l2_rows,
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
