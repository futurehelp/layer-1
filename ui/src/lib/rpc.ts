const RPC_URL = process.env.NEXT_PUBLIC_RPC_URL || "http://localhost:8545";

let idCounter = 1;

export async function rpc(method: string, params: unknown[] = []) {
  const res = await fetch(RPC_URL, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      jsonrpc: "2.0",
      method,
      params,
      id: idCounter++,
    }),
  });
  const json = await res.json();
  if (json.error) {
    throw new Error(json.error.message);
  }
  return json.result;
}

export async function getBlockNumber(): Promise<number> {
  const hex = await rpc("eth_blockNumber");
  return parseInt(hex, 16);
}

export async function getBalance(address: string): Promise<string> {
  const hex = await rpc("eth_getBalance", [address]);
  return parseInt(hex, 16).toString();
}

export async function getBlock(numberOrTag: string | number) {
  const param = typeof numberOrTag === "number" ? `0x${numberOrTag.toString(16)}` : numberOrTag;
  return rpc("eth_getBlockByNumber", [param]);
}

export async function sendTransaction(to: string, value: number, privateKey: string) {
  return rpc("eth_sendTransaction", [{ to, value, privateKey }]);
}

export async function getReceipt(txHash: string) {
  return rpc("eth_getTransactionReceipt", [txHash]);
}

export async function createL2Chain(name: string) {
  return rpc("l2_createChain", [{ name }]);
}

export async function listL2Chains() {
  return rpc("l2_listChains");
}

export async function sendL2Transaction(chainId: number, to: string, value: number, privateKey: string) {
  return rpc("l2_sendTransaction", [{ chainId, to, value, privateKey }]);
}

export async function submitL2Batch(chainId: number, privateKey: string) {
  return rpc("l2_submitBatch", [{ chainId, privateKey }]);
}

export async function getL2Balance(chainId: number, address: string) {
  return rpc("l2_getBalance", [{ chainId, address }]);
}

export async function getL2ChainInfo(chainId: number) {
  return rpc("l2_getChainInfo", [chainId]);
}

export async function getQuantumSecurityInfo() {
  return rpc("quantum_getSecurityInfo");
}

export async function getDevInfo() {
  return rpc("dev_getInfo");
}

export async function getSequencerStatus() {
  return rpc("l2_sequencerStatus");
}

export async function fundL2AndFireTxs(
  chainId: number,
  privateKey: string,
  count: number = 20
): Promise<string[]> {
  const hashes: string[] = [];
  for (let i = 0; i < count; i++) {
    // Generate random recipient addresses
    const randomAddr = "0x" + Array.from({ length: 40 }, () =>
      Math.floor(Math.random() * 16).toString(16)
    ).join("");
    const result = await sendL2Transaction(chainId, randomAddr, 1, privateKey);
    hashes.push(result.txHash);
  }
  return hashes;
}
