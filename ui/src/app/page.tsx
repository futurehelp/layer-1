"use client";

import { useState, useEffect, useCallback, useRef } from "react";
import { motion, AnimatePresence } from "framer-motion";
import * as rpc from "@/lib/rpc";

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
  stateRoot: string;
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

export default function Dashboard() {
  const [connected, setConnected] = useState(false);
  const [blockNumber, setBlockNumber] = useState(0);
  const [privateKey, setPrivateKey] = useState("");
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [blocks, setBlocks] = useState<BlockInfo[]>([]);
  const [l2Chains, setL2Chains] = useState<L2Chain[]>([]);
  const logIdRef = useRef(0);

  // Demo state
  const [demoRunning, setDemoRunning] = useState(false);
  const [demoStep, setDemoStep] = useState("");
  const [demoProgress, setDemoProgress] = useState(0);
  const [selectedChainId, setSelectedChainId] = useState<number | null>(null);
  const [firingTxs, setFiringTxs] = useState(false);
  const [txCount, setTxCount] = useState(0);
  const [batchSettling, setBatchSettling] = useState(false);

  const addLog = useCallback((action: string, detail: string, type: LogEntry["type"] = "info") => {
    setLogs((prev) => [{
      id: logIdRef.current++,
      time: new Date().toLocaleTimeString(),
      action,
      detail: detail.length > 200 ? detail.slice(0, 200) + "..." : detail,
      type,
    }, ...prev].slice(0, 100));
  }, []);

  // Auto-connect on load
  useEffect(() => {
    const autoConnect = async () => {
      try {
        const info = await rpc.getDevInfo();
        if (info.privateKey) {
          setPrivateKey(info.privateKey);
          setConnected(true);
          addLog("Auto-Connect", "Wallet loaded from dev node", "success");
        }
      } catch {
        // Node not ready yet, will retry via block polling
      }
    };
    autoConnect();
  }, [addLog]);

  // Poll blocks
  useEffect(() => {
    const poll = async () => {
      try {
        const num = await rpc.getBlockNumber();
        setBlockNumber(num);
        setConnected(true);
        const promises = [];
        for (let i = num; i >= Math.max(0, num - 9); i--) {
          promises.push(rpc.getBlock(i));
        }
        setBlocks((await Promise.all(promises)).filter(Boolean));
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
    const fetch = async () => {
      try { setL2Chains(await rpc.listL2Chains() || []); } catch {}
    };
    fetch();
    const interval = setInterval(fetch, 2000);
    return () => clearInterval(interval);
  }, [connected]);

  // ═══ RUN FULL DEMO ═══
  const runDemo = async () => {
    if (!privateKey) {
      addLog("Error", "No private key — is the node running?", "error");
      return;
    }
    setDemoRunning(true);
    setDemoProgress(0);

    try {
      // Step 1: Create L2 chain
      setDemoStep("Creating L2 chain...");
      setDemoProgress(10);
      const chain = await rpc.createL2Chain("demo-chain");
      const chainId = chain.chainId;
      setSelectedChainId(chainId);
      addLog("Step 1", `Created L2 chain "${chain.name}" (ID: ${chainId})`, "success");

      await sleep(500);

      // Step 2: Fire 20 L2 transactions
      setDemoStep("Firing 20 L2 transactions...");
      setFiringTxs(true);
      setTxCount(0);
      for (let i = 0; i < 20; i++) {
        const addr = "0x" + Array.from({ length: 40 }, () =>
          Math.floor(Math.random() * 16).toString(16)).join("");
        await rpc.sendL2Transaction(chainId, addr, 1, privateKey);
        setTxCount(i + 1);
        setDemoProgress(10 + Math.floor(((i + 1) / 20) * 50));
      }
      setFiringTxs(false);
      addLog("Step 2", "20 L2 transactions submitted", "success");

      await sleep(500);

      // Step 3: Settle batch to L1
      setDemoStep("Settling batch to L1...");
      setDemoProgress(70);
      setBatchSettling(true);
      const batch = await rpc.submitL2Batch(chainId, privateKey);
      setBatchSettling(false);
      addLog("Step 3", `Batch #${batch.batchId} settled → L1 TX: ${batch.l1TxHash}`, "success");

      setDemoProgress(85);
      setDemoStep("Waiting for L1 block...");
      await sleep(3000);

      setDemoProgress(100);
      setDemoStep("Done! Check Live Blocks for the settlement.");
      addLog("Complete", `L2 state root ${batch.stateRoot} settled on L1`, "success");

      await sleep(2000);
    } catch (e: unknown) {
      addLog("Demo Failed", e instanceof Error ? e.message : "error", "error");
    }

    setDemoRunning(false);
    setDemoStep("");
    setDemoProgress(0);
  };

  // Fire 20 txs (standalone)
  const handleFireTxs = async () => {
    if (!privateKey || !selectedChainId) return;
    setFiringTxs(true);
    setTxCount(0);
    addLog("L2 Burst", `Firing 20 txs on chain ${selectedChainId}...`, "info");
    try {
      for (let i = 0; i < 20; i++) {
        const addr = "0x" + Array.from({ length: 40 }, () =>
          Math.floor(Math.random() * 16).toString(16)).join("");
        await rpc.sendL2Transaction(selectedChainId, addr, 1, privateKey);
        setTxCount(i + 1);
      }
      addLog("L2 Burst", "20 transactions submitted", "success");
    } catch (e: unknown) {
      addLog("Burst Failed", e instanceof Error ? e.message : "error", "error");
    }
    setFiringTxs(false);
  };

  const handleSettleBatch = async () => {
    if (!privateKey || !selectedChainId) return;
    setBatchSettling(true);
    try {
      const result = await rpc.submitL2Batch(selectedChainId, privateKey);
      addLog("Settlement", `Batch #${result.batchId} → L1 | Root: ${result.stateRoot}`, "success");
    } catch (e: unknown) {
      addLog("Settle Failed", e instanceof Error ? e.message : "error", "error");
    }
    setBatchSettling(false);
  };

  return (
    <div className="min-h-screen p-4 md:p-6 max-w-7xl mx-auto">
      {/* Header */}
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
            <p className="text-[10px] text-zinc-500 uppercase tracking-widest">L1 + L2 Sequencer</p>
          </div>
        </div>
        <div className="flex items-center gap-3">
          <div className="glass rounded-xl px-3 py-2 flex items-center gap-2">
            <div className={`w-2 h-2 rounded-full ${connected ? "bg-green-500 pulse-live" : "bg-red-500"}`} />
            <span className="text-xs text-zinc-400">{connected ? "Live" : "Offline"}</span>
          </div>
          <div className="glass rounded-xl px-3 py-2 flex items-center gap-1.5">
            <span className="text-[10px]">🛡</span>
            <span className="text-[10px] text-green-400 font-medium">Quantum Safe</span>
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

      {/* ═══ BIG DEMO BUTTON ═══ */}
      <motion.div
        initial={{ opacity: 0, y: 20 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ delay: 0.1 }}
        className="mb-6"
      >
        {!demoRunning ? (
          <motion.button
            whileHover={{ scale: 1.01 }}
            whileTap={{ scale: 0.99 }}
            onClick={runDemo}
            disabled={!connected}
            className="w-full py-6 rounded-2xl bg-gradient-to-r from-purple-600 via-indigo-600 to-cyan-600 text-white font-bold text-lg cursor-pointer disabled:opacity-30 disabled:cursor-not-allowed relative overflow-hidden group"
          >
            <span className="relative z-10">Run Full Demo</span>
            <p className="relative z-10 text-sm text-white/60 mt-1">
              Creates L2 chain → Fires 20 txs → Settles batch on L1
            </p>
            <div className="absolute inset-0 bg-gradient-to-r from-purple-500 via-indigo-500 to-cyan-500 opacity-0 group-hover:opacity-100 transition-opacity" />
          </motion.button>
        ) : (
          <div className="glass rounded-2xl p-6">
            <div className="flex items-center justify-between mb-3">
              <span className="text-sm font-medium text-white">{demoStep}</span>
              <span className="text-xs font-mono text-purple-400">{demoProgress}%</span>
            </div>
            <div className="w-full h-2 bg-zinc-800 rounded-full overflow-hidden">
              <motion.div
                className="h-full bg-gradient-to-r from-purple-500 to-cyan-500 rounded-full"
                animate={{ width: `${demoProgress}%` }}
                transition={{ duration: 0.3 }}
              />
            </div>
            {firingTxs && (
              <p className="text-xs text-orange-400 mt-2 font-mono">
                Transactions: {txCount}/20
              </p>
            )}
          </div>
        )}
      </motion.div>

      {/* ═══ Manual Controls (after demo or for power users) ═══ */}
      {selectedChainId && !demoRunning && (
        <motion.div
          initial={{ opacity: 0, y: 10 }}
          animate={{ opacity: 1, y: 0 }}
          className="mb-4 grid grid-cols-1 md:grid-cols-2 gap-2"
        >
          <motion.button
            whileTap={{ scale: 0.98 }}
            onClick={handleFireTxs}
            disabled={firingTxs}
            className="glass glass-hover rounded-xl p-4 text-left cursor-pointer disabled:opacity-50"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-medium text-orange-400">
                {firingTxs ? `Firing ${txCount}/20...` : "Fire 20 L2 Txs"}
              </span>
              <span className="text-[10px] text-zinc-600">Chain {selectedChainId}</span>
            </div>
          </motion.button>
          <motion.button
            whileTap={{ scale: 0.98 }}
            onClick={handleSettleBatch}
            disabled={batchSettling}
            className="glass glass-hover rounded-xl p-4 text-left cursor-pointer disabled:opacity-50"
          >
            <span className="text-sm font-medium text-cyan-400">
              {batchSettling ? "Settling..." : "Settle Batch → L1"}
            </span>
          </motion.button>
        </motion.div>
      )}

      {/* ═══ L2 Chains ═══ */}
      {l2Chains.length > 0 && (
        <div className="mb-4 grid grid-cols-1 md:grid-cols-3 gap-2">
          {l2Chains.map((c) => (
            <motion.div
              key={c.chainId}
              whileHover={{ scale: 1.01 }}
              onClick={() => setSelectedChainId(c.chainId)}
              className={`glass rounded-xl p-3 cursor-pointer ${
                selectedChainId === c.chainId ? "ring-1 ring-purple-500/40" : "glass-hover"
              }`}
            >
              <div className="flex items-center justify-between mb-1">
                <span className="text-xs font-bold text-white">{c.name}</span>
                <span className="text-[9px] px-1.5 py-0.5 rounded-full bg-purple-500/20 text-purple-300 font-mono">
                  {c.chainId}
                </span>
              </div>
              <div className="flex gap-3 text-[10px] text-zinc-500">
                <span>Block: {c.block_number}</span>
                <span>Batches: <span className="text-cyan-400">{c.total_batches}</span></span>
                <span>Pending: <span className={c.pending_txs > 0 ? "text-orange-400" : ""}>{c.pending_txs}</span></span>
              </div>
              {c.sequencer_active && (
                <div className="mt-1 flex items-center gap-1">
                  <div className="w-1.5 h-1.5 rounded-full bg-green-500 pulse-live" />
                  <span className="text-[8px] text-green-400 uppercase">Sequencer</span>
                </div>
              )}
            </motion.div>
          ))}
        </div>
      )}

      {/* ═══ Live Blocks ═══ */}
      <div className="space-y-1 mb-4">
        {blocks.map((block, i) => {
          const num = parseInt(block.number, 16);
          const isLatest = i === 0;
          const hasTxs = block.transactions > 0;
          return (
            <motion.div
              key={block.hash}
              initial={isLatest ? { opacity: 0, x: -20 } : false}
              animate={{ opacity: 1, x: 0 }}
              className={`glass rounded-lg p-2.5 flex items-center gap-3 ${
                isLatest ? "ring-1 ring-purple-500/20" : ""
              } ${hasTxs ? "border-l-2 border-l-cyan-500/50" : ""}`}
            >
              <span className={`font-mono text-xs font-bold w-14 text-center ${isLatest ? "gradient-text" : "text-zinc-400"}`}>
                #{num}
              </span>
              <span className="font-mono text-[9px] text-zinc-600 flex-1 truncate">{block.hash}</span>
              <span className={`font-mono text-xs font-bold w-8 text-center ${hasTxs ? "text-cyan-400" : "text-zinc-700"}`}>
                {block.transactions}
              </span>
              {hasTxs && <div className="w-1.5 h-1.5 rounded-full bg-cyan-400" />}
            </motion.div>
          );
        })}
      </div>

      {/* ═══ Activity Log ═══ */}
      <div className="glass rounded-xl p-4">
        <div className="flex items-center justify-between mb-2">
          <p className="text-[10px] text-zinc-500 uppercase tracking-widest">Activity</p>
          {logs.length > 0 && (
            <button onClick={() => setLogs([])} className="text-[10px] text-zinc-600 hover:text-zinc-400 cursor-pointer">
              Clear
            </button>
          )}
        </div>
        <div className="max-h-40 overflow-y-auto space-y-0.5">
          <AnimatePresence>
            {logs.map((log) => (
              <motion.div
                key={log.id}
                initial={{ opacity: 0, x: -10 }}
                animate={{ opacity: 1, x: 0 }}
                className="flex items-start gap-2 py-1 px-2 rounded hover:bg-white/[0.02]"
              >
                <span className="text-[9px] text-zinc-600 font-mono whitespace-nowrap">{log.time}</span>
                <span className={`text-[9px] font-medium px-1.5 py-0.5 rounded whitespace-nowrap ${
                  log.type === "success" ? "bg-green-500/10 text-green-400"
                    : log.type === "error" ? "bg-red-500/10 text-red-400"
                    : "bg-blue-500/10 text-blue-400"
                }`}>{log.action}</span>
                <span className="text-[9px] text-zinc-500 font-mono break-all">{log.detail}</span>
              </motion.div>
            ))}
          </AnimatePresence>
          {logs.length === 0 && (
            <p className="text-xs text-zinc-700 text-center py-2">Click &quot;Run Full Demo&quot; to begin</p>
          )}
        </div>
      </div>

      <div className="mt-4 text-center text-[10px] text-zinc-700">
        Chain 41454 &middot; Node at{" "}
        <a href="http://localhost:8545" target="_blank" className="text-purple-500 hover:underline">localhost:8545</a>
      </div>
    </div>
  );
}

function sleep(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
