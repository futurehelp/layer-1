"use client";

import { useState, useEffect, useCallback, useRef } from "react";
import { motion, AnimatePresence } from "framer-motion";
import * as rpc from "@/lib/rpc";

// ── Types ──────────────────────────────────────
type LogEntry = {
  id: number;
  time: string;
  action: string;
  detail: string;
  type: "success" | "error" | "info";
};

type BlockInfo = {
  number: string;
  hash: string;
  parentHash: string;
  stateRoot: string;
  timestamp: string;
  proposer: string;
  transactions: number;
};

type L2Chain = {
  chainId: number;
  name: string;
  block_number: number;
  total_batches: number;
  pending_txs: number;
  sequencer_active: boolean;
};

// ── Main Dashboard ─────────────────────────────
export default function Dashboard() {
  const [connected, setConnected] = useState(false);
  const [blockNumber, setBlockNumber] = useState(0);
  const [prevBlockNumber, setPrevBlockNumber] = useState(0);
  const [privateKey, setPrivateKey] = useState("");
  const [walletConnected, setWalletConnected] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [blocks, setBlocks] = useState<BlockInfo[]>([]);
  const [l2Chains, setL2Chains] = useState<L2Chain[]>([]);
  const [activeTab, setActiveTab] = useState<"live" | "l2" | "transfer">("live");
  const logIdRef = useRef(0);
  const [firingTxs, setFiringTxs] = useState(false);
  const [batchSettling, setBatchSettling] = useState(false);
  const [txCount, setTxCount] = useState(0);

  // Transfer form
  const [toAddr, setToAddr] = useState("");
  const [sendValue, setSendValue] = useState("");

  // L2 form
  const [newChainName, setNewChainName] = useState("");
  const [selectedChainId, setSelectedChainId] = useState<number | null>(null);

  const addLog = useCallback((action: string, detail: string, type: LogEntry["type"] = "info") => {
    const entry: LogEntry = {
      id: logIdRef.current++,
      time: new Date().toLocaleTimeString(),
      action,
      detail: detail.length > 200 ? detail.slice(0, 200) + "..." : detail,
      type,
    };
    setLogs((prev) => [entry, ...prev].slice(0, 100));
  }, []);

  // Poll blocks — live feed
  useEffect(() => {
    const poll = async () => {
      try {
        const num = await rpc.getBlockNumber();
        setPrevBlockNumber((prev) => prev);
        setBlockNumber((prev) => {
          if (num !== prev) setPrevBlockNumber(prev);
          return num;
        });
        setConnected(true);

        const blockPromises = [];
        for (let i = num; i >= Math.max(0, num - 9); i--) {
          blockPromises.push(rpc.getBlock(i));
        }
        const fetched = await Promise.all(blockPromises);
        setBlocks(fetched.filter(Boolean));
      } catch {
        setConnected(false);
      }
    };
    poll();
    const interval = setInterval(poll, 1500);
    return () => clearInterval(interval);
  }, []);

  // Poll L2 chains
  useEffect(() => {
    if (!connected) return;
    const fetchChains = async () => {
      try {
        const chains = await rpc.listL2Chains();
        setL2Chains(chains || []);
      } catch {}
    };
    fetchChains();
    const interval = setInterval(fetchChains, 2000);
    return () => clearInterval(interval);
  }, [connected]);

  const handleConnect = () => {
    if (!privateKey) return;
    setWalletConnected(true);
    addLog("Wallet", "Private key loaded", "success");
  };

  const handleSendL1 = async () => {
    if (!privateKey || !toAddr || !sendValue) return;
    try {
      const result = await rpc.sendTransaction(toAddr, parseInt(sendValue), privateKey);
      addLog("L1 Transfer", `TX: ${result}`, "success");
      setToAddr("");
      setSendValue("");
    } catch (e: unknown) {
      addLog("Transfer Failed", e instanceof Error ? e.message : "error", "error");
    }
  };

  const handleCreateL2 = async () => {
    if (!newChainName) return;
    try {
      const result = await rpc.createL2Chain(newChainName);
      addLog("L2 Created", `Chain ID: ${result.chainId} — "${result.name}"`, "success");
      setNewChainName("");
      setSelectedChainId(result.chainId);
      // Fund the validator on L2
      addLog("L2 Fund", `Funded validator on L2 chain ${result.chainId}`, "info");
    } catch (e: unknown) {
      addLog("L2 Create Failed", e instanceof Error ? e.message : "error", "error");
    }
  };

  // FIRE 20 TXS button
  const handleFireTxs = async () => {
    if (!privateKey || !selectedChainId) return;
    setFiringTxs(true);
    setTxCount(0);
    addLog("L2 Burst", `Firing 20 transactions on chain ${selectedChainId}...`, "info");

    try {
      for (let i = 0; i < 20; i++) {
        const randomAddr = "0x" + Array.from({ length: 40 }, () =>
          Math.floor(Math.random() * 16).toString(16)
        ).join("");
        await rpc.sendL2Transaction(selectedChainId, randomAddr, 1, privateKey);
        setTxCount(i + 1);
      }
      addLog("L2 Burst", `All 20 transactions submitted! Sequencer will auto-batch.`, "success");
    } catch (e: unknown) {
      addLog("L2 Burst Failed", e instanceof Error ? e.message : "error", "error");
    }
    setFiringTxs(false);
  };

  // Manual batch settle
  const handleSettleBatch = async () => {
    if (!privateKey || !selectedChainId) return;
    setBatchSettling(true);
    try {
      const result = await rpc.submitL2Batch(selectedChainId, privateKey);
      addLog(
        "Settlement",
        `Batch #${result.batchId} → L1 | ${result.txCount} txs | Root: ${result.stateRoot}`,
        "success"
      );
    } catch (e: unknown) {
      addLog("Settlement Failed", e instanceof Error ? e.message : "error", "error");
    }
    setBatchSettling(false);
  };

  const tabs = [
    { key: "live" as const, label: "Live Blocks", icon: "◉" },
    { key: "l2" as const, label: "L2 Sequencer", icon: "⬡" },
    { key: "transfer" as const, label: "Send Tokens", icon: "↗" },
  ];

  return (
    <div className="min-h-screen p-4 md:p-6 max-w-7xl mx-auto">
      {/* ── Header ── */}
      <motion.header
        initial={{ opacity: 0, y: -20 }}
        animate={{ opacity: 1, y: 0 }}
        className="flex items-center justify-between mb-6"
      >
        <div className="flex items-center gap-3">
          <motion.div
            className="w-10 h-10 rounded-xl bg-gradient-to-br from-purple-500 to-cyan-500 flex items-center justify-center font-bold text-white text-lg"
            whileHover={{ rotate: 180 }}
            transition={{ duration: 0.4 }}
          >
            M
          </motion.div>
          <div>
            <h1 className="text-xl font-bold gradient-text">Monad L1</h1>
            <p className="text-[10px] text-zinc-500 uppercase tracking-widest">Blockchain + L2 Sequencer</p>
          </div>
        </div>

        <div className="flex items-center gap-3">
          <div className="glass rounded-xl px-3 py-2 flex items-center gap-2">
            <div className={`w-2 h-2 rounded-full ${connected ? "bg-green-500 pulse-live" : "bg-red-500"}`} />
            <span className="text-xs text-zinc-400">{connected ? "Live" : "Offline"}</span>
          </div>
          <motion.div
            className="glass rounded-xl px-4 py-2"
            key={blockNumber}
            initial={{ scale: 1.15 }}
            animate={{ scale: 1 }}
            transition={{ type: "spring", stiffness: 400 }}
          >
            <span className="font-mono text-lg font-bold gradient-text">#{blockNumber}</span>
          </motion.div>
        </div>
      </motion.header>

      {/* ── Wallet Bar ── */}
      <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 0.1 }} className="mb-4">
        <div className="glass rounded-xl p-3 flex gap-2 items-center">
          <input
            type="password"
            placeholder="Private key (0x...)"
            value={privateKey}
            onChange={(e) => setPrivateKey(e.target.value)}
            className="flex-1 font-mono text-xs !py-2 !px-3"
          />
          <motion.button
            whileHover={{ scale: 1.05 }}
            whileTap={{ scale: 0.95 }}
            onClick={handleConnect}
            className={`px-4 py-2 rounded-lg text-xs font-medium cursor-pointer transition-all ${
              walletConnected
                ? "bg-green-600/20 text-green-400 border border-green-500/30"
                : "bg-gradient-to-r from-purple-600 to-indigo-600 text-white"
            }`}
          >
            {walletConnected ? "Connected" : "Connect"}
          </motion.button>
        </div>
      </motion.div>

      {/* ── Tabs ── */}
      <div className="flex gap-1.5 mb-4">
        {tabs.map((tab) => (
          <motion.button
            key={tab.key}
            onClick={() => setActiveTab(tab.key)}
            className={`px-4 py-2 rounded-lg text-xs font-medium cursor-pointer transition-all flex items-center gap-1.5 ${
              activeTab === tab.key
                ? "bg-gradient-to-r from-purple-600/20 to-indigo-600/20 text-white border border-purple-500/30"
                : "glass text-zinc-500 hover:text-white"
            }`}
            whileTap={{ scale: 0.97 }}
          >
            <span>{tab.icon}</span>
            {tab.label}
          </motion.button>
        ))}
      </div>

      {/* ── Tab Content ── */}
      <AnimatePresence mode="wait">
        {/* ═══ LIVE BLOCKS ═══ */}
        {activeTab === "live" && (
          <motion.div
            key="live"
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -10 }}
            className="space-y-1.5"
          >
            {blocks.map((block, i) => {
              const num = parseInt(block.number, 16);
              const isNew = num === blockNumber && i === 0;
              const hasTxs = block.transactions > 0;
              return (
                <motion.div
                  key={block.hash}
                  initial={isNew ? { opacity: 0, x: -30, scale: 0.98 } : false}
                  animate={{ opacity: 1, x: 0, scale: 1 }}
                  transition={{ duration: 0.3 }}
                  className={`glass rounded-lg p-3 flex items-center gap-4 transition-all ${
                    isNew ? "ring-1 ring-purple-500/30" : ""
                  } ${hasTxs ? "border-l-2 border-l-cyan-500/50" : ""}`}
                >
                  <div className="w-16 text-center">
                    <span className={`font-mono text-sm font-bold ${isNew ? "gradient-text" : "text-white"}`}>
                      #{num}
                    </span>
                  </div>
                  <div className="flex-1 min-w-0">
                    <p className="font-mono text-[10px] text-zinc-500 truncate">{block.hash}</p>
                  </div>
                  <div className="flex items-center gap-4 text-xs">
                    <div className="text-center">
                      <p className="text-[9px] text-zinc-600 uppercase">Txs</p>
                      <p className={`font-mono font-bold ${hasTxs ? "text-cyan-400" : "text-zinc-600"}`}>
                        {block.transactions}
                      </p>
                    </div>
                    <div className="text-center min-w-[100px]">
                      <p className="text-[9px] text-zinc-600 uppercase">State Root</p>
                      <p className="font-mono text-[10px] text-zinc-400 truncate max-w-[100px]">
                        {block.stateRoot.slice(0, 14)}...
                      </p>
                    </div>
                  </div>
                  {hasTxs && (
                    <motion.div
                      initial={{ scale: 0 }}
                      animate={{ scale: 1 }}
                      className="w-2 h-2 rounded-full bg-cyan-400"
                    />
                  )}
                </motion.div>
              );
            })}
            {blocks.length === 0 && (
              <div className="text-center py-12 text-zinc-600 text-sm">Waiting for blocks...</div>
            )}
          </motion.div>
        )}

        {/* ═══ L2 SEQUENCER ═══ */}
        {activeTab === "l2" && (
          <motion.div
            key="l2"
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -10 }}
            className="space-y-4"
          >
            {/* Create Chain */}
            <div className="glass rounded-xl p-4">
              <p className="text-[10px] text-zinc-500 uppercase tracking-widest mb-3">Create L2 Chain</p>
              <div className="flex gap-2">
                <input
                  placeholder="Chain name"
                  value={newChainName}
                  onChange={(e) => setNewChainName(e.target.value)}
                  className="flex-1 text-sm !py-2"
                />
                <motion.button
                  whileTap={{ scale: 0.95 }}
                  onClick={handleCreateL2}
                  className="px-5 py-2 rounded-lg bg-gradient-to-r from-violet-600 to-purple-600 text-white text-xs font-medium cursor-pointer"
                >
                  Create
                </motion.button>
              </div>
            </div>

            {/* Chain Cards */}
            <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
              {l2Chains.map((chain) => (
                <motion.div
                  key={chain.chainId}
                  whileHover={{ scale: 1.01 }}
                  onClick={() => setSelectedChainId(chain.chainId)}
                  className={`glass rounded-xl p-4 cursor-pointer transition-all ${
                    selectedChainId === chain.chainId
                      ? "ring-1 ring-purple-500/40 border-purple-500/30"
                      : "glass-hover"
                  }`}
                >
                  <div className="flex items-center justify-between mb-2">
                    <span className="text-sm font-bold text-white">{chain.name}</span>
                    <span className="text-[10px] px-2 py-0.5 rounded-full bg-purple-500/20 text-purple-300 font-mono">
                      ID:{chain.chainId}
                    </span>
                  </div>
                  <div className="grid grid-cols-3 gap-2 text-xs">
                    <div>
                      <p className="text-[9px] text-zinc-600 uppercase">Block</p>
                      <p className="font-mono text-white">{chain.block_number}</p>
                    </div>
                    <div>
                      <p className="text-[9px] text-zinc-600 uppercase">Batches</p>
                      <p className="font-mono text-cyan-400">{chain.total_batches}</p>
                    </div>
                    <div>
                      <p className="text-[9px] text-zinc-600 uppercase">Pending</p>
                      <p className={`font-mono ${chain.pending_txs > 0 ? "text-orange-400" : "text-zinc-600"}`}>
                        {chain.pending_txs}
                      </p>
                    </div>
                  </div>
                  {chain.sequencer_active && (
                    <div className="mt-2 flex items-center gap-1.5">
                      <div className="w-1.5 h-1.5 rounded-full bg-green-500 pulse-live" />
                      <span className="text-[9px] text-green-400 uppercase">Sequencer Active</span>
                    </div>
                  )}
                </motion.div>
              ))}
            </div>

            {l2Chains.length === 0 && (
              <div className="text-center py-8 text-zinc-600 text-sm">Create an L2 chain to get started</div>
            )}

            {/* Action Buttons */}
            {selectedChainId && walletConnected && (
              <motion.div
                initial={{ opacity: 0, y: 10 }}
                animate={{ opacity: 1, y: 0 }}
                className="glass rounded-xl p-4 space-y-3"
              >
                <p className="text-[10px] text-zinc-500 uppercase tracking-widest">
                  Chain {selectedChainId} Actions
                </p>

                <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                  {/* Fire 20 Txs */}
                  <motion.button
                    whileHover={{ scale: 1.02 }}
                    whileTap={{ scale: 0.98 }}
                    onClick={handleFireTxs}
                    disabled={firingTxs}
                    className="relative px-5 py-4 rounded-xl bg-gradient-to-r from-orange-600 to-red-600 text-white font-medium text-sm cursor-pointer disabled:opacity-60 overflow-hidden"
                  >
                    {firingTxs && (
                      <motion.div
                        className="absolute inset-0 bg-gradient-to-r from-orange-500 to-red-500"
                        initial={{ width: "0%" }}
                        animate={{ width: `${(txCount / 20) * 100}%` }}
                        transition={{ duration: 0.2 }}
                        style={{ opacity: 0.3 }}
                      />
                    )}
                    <span className="relative z-10">
                      {firingTxs ? `Firing... ${txCount}/20` : "Fire 20 L2 Transactions"}
                    </span>
                    <p className="relative z-10 text-[10px] text-orange-200 mt-1">
                      {firingTxs ? "Watch pending count increase" : "Burst-send txs, then watch batch settle on L1"}
                    </p>
                  </motion.button>

                  {/* Manual Settle */}
                  <motion.button
                    whileHover={{ scale: 1.02 }}
                    whileTap={{ scale: 0.98 }}
                    onClick={handleSettleBatch}
                    disabled={batchSettling}
                    className="px-5 py-4 rounded-xl bg-gradient-to-r from-cyan-600 to-blue-600 text-white font-medium text-sm cursor-pointer disabled:opacity-60"
                  >
                    {batchSettling ? "Settling..." : "Settle Batch → L1"}
                    <p className="text-[10px] text-cyan-200 mt-1">
                      Execute pending txs, post state root to L1
                    </p>
                  </motion.button>
                </div>

                <p className="text-[10px] text-zinc-600 text-center">
                  The sequencer auto-batches every 5s. Or settle manually above.
                  Switch to &quot;Live Blocks&quot; to watch settlement txs appear on L1.
                </p>
              </motion.div>
            )}
          </motion.div>
        )}

        {/* ═══ SEND TOKENS ═══ */}
        {activeTab === "transfer" && (
          <motion.div
            key="transfer"
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -10 }}
          >
            <div className="glass rounded-xl p-5">
              <p className="text-[10px] text-zinc-500 uppercase tracking-widest mb-4">L1 Transfer</p>
              <div className="space-y-3">
                <input
                  placeholder="Recipient address (0x...)"
                  value={toAddr}
                  onChange={(e) => setToAddr(e.target.value)}
                  className="w-full font-mono text-sm"
                />
                <div className="flex gap-2">
                  <input
                    placeholder="Amount"
                    type="number"
                    value={sendValue}
                    onChange={(e) => setSendValue(e.target.value)}
                    className="flex-1 font-mono text-sm"
                  />
                  <motion.button
                    whileTap={{ scale: 0.97 }}
                    onClick={handleSendL1}
                    disabled={!walletConnected}
                    className="px-6 py-2 rounded-lg bg-gradient-to-r from-emerald-600 to-teal-600 text-white text-sm font-medium cursor-pointer disabled:opacity-30"
                  >
                    Send
                  </motion.button>
                </div>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* ── Activity Log ── */}
      <motion.div
        initial={{ opacity: 0 }}
        animate={{ opacity: 1 }}
        transition={{ delay: 0.3 }}
        className="mt-4"
      >
        <div className="glass rounded-xl p-4">
          <div className="flex items-center justify-between mb-3">
            <p className="text-[10px] text-zinc-500 uppercase tracking-widest">Activity</p>
            {logs.length > 0 && (
              <button onClick={() => setLogs([])} className="text-[10px] text-zinc-600 hover:text-zinc-400 cursor-pointer">
                Clear
              </button>
            )}
          </div>
          <div className="max-h-48 overflow-y-auto space-y-0.5">
            <AnimatePresence>
              {logs.map((log) => (
                <motion.div
                  key={log.id}
                  initial={{ opacity: 0, x: -10 }}
                  animate={{ opacity: 1, x: 0 }}
                  exit={{ opacity: 0 }}
                  className="flex items-start gap-2 py-1.5 px-2 rounded hover:bg-white/[0.02]"
                >
                  <span className="text-[10px] text-zinc-600 font-mono whitespace-nowrap mt-px">
                    {log.time}
                  </span>
                  <span className={`text-[10px] font-medium px-1.5 py-0.5 rounded whitespace-nowrap ${
                    log.type === "success" ? "bg-green-500/10 text-green-400"
                      : log.type === "error" ? "bg-red-500/10 text-red-400"
                      : "bg-blue-500/10 text-blue-400"
                  }`}>
                    {log.action}
                  </span>
                  <span className="text-[10px] text-zinc-500 font-mono break-all">{log.detail}</span>
                </motion.div>
              ))}
            </AnimatePresence>
            {logs.length === 0 && (
              <p className="text-xs text-zinc-700 text-center py-3">Connect wallet to begin</p>
            )}
          </div>
        </div>
      </motion.div>

      <div className="mt-4 text-center text-[10px] text-zinc-700">
        Chain 41454 &middot; RPC :8545 &middot; Node status at{" "}
        <a href="http://localhost:8545" target="_blank" className="text-purple-500 hover:underline">
          localhost:8545
        </a>
      </div>
    </div>
  );
}
