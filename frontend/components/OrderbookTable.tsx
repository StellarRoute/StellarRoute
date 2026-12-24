"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { useApi } from "@/hooks/useApi";
import type { OrderbookLevel, OrderbookResponse } from "@/lib/types";

interface OrderbookTableProps {
  pair: string;
  depth?: number;
  refreshInterval?: number;
}

interface Snapshot {
  pair: string;
  data: OrderbookResponse;
}

function formatPrice(value: string | number): string {
  const num = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(num)) return String(value);
  return num.toLocaleString(undefined, { maximumFractionDigits: 7 });
}

function formatAmount(value: string | number): string {
  const num = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(num)) return String(value);
  return num.toLocaleString(undefined, { maximumFractionDigits: 7 });
}

function LevelRow({
  level,
  side,
  maxTotal,
}: {
  level: OrderbookLevel;
  side: "bid" | "ask";
  maxTotal: number;
}) {
  const total = Number(level.total ?? level.amount ?? 0);
  const width = maxTotal > 0 ? Math.min(100, (total / maxTotal) * 100) : 0;
  const color = side === "bid" ? "bg-emerald-500/15" : "bg-rose-500/15";

  return (
    <div className="relative grid grid-cols-3 gap-2 px-3 py-1 text-xs tabular-nums">
      <div
        className={`absolute inset-y-0 right-0 ${color}`}
        style={{ width: `${width}%` }}
        aria-hidden="true"
      />
      <span
        className={`relative ${side === "bid" ? "text-emerald-400" : "text-rose-400"}`}
      >
        {formatPrice(level.price)}
      </span>
      <span className="relative text-right text-slate-200">
        {formatAmount(level.amount)}
      </span>
      <span className="relative text-right text-slate-400">
        {formatAmount(total)}
      </span>
    </div>
  );
}

export default function OrderbookTable({
  pair,
  depth = 20,
  refreshInterval = 5000,
}: OrderbookTableProps) {
  const { data, error, isLoading, refetch } = useApi<OrderbookResponse>(
    `/api/orderbook/${encodeURIComponent(pair)}?depth=${depth}`,
    { refreshInterval }
  );

  // Keep the last successful snapshot per pair so a transient refresh failure
  // does not blank out the visible book, while a pair switch never shows the
  // previous pair's rows.
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const lastPairRef = useRef<string | null>(null);

  useEffect(() => {
    if (lastPairRef.current !== pair) {
      lastPairRef.current = pair;
      setSnapshot(null);
    }
  }, [pair]);

  useEffect(() => {
    if (data) {
      setSnapshot({ pair, data });
    }
  }, [data, pair]);

  const visible = snapshot && snapshot.pair === pair ? snapshot.data : null;
  const isStale = Boolean(visible && error);
  const isInitialError = Boolean(!visible && error && !isLoading);

  const { bids, asks, maxTotal } = useMemo(() => {
    const rawBids = visible?.bids ?? [];
    const rawAsks = visible?.asks ?? [];
    const bidTotals = rawBids.map((l) => Number(l.total ?? l.amount ?? 0));
    const askTotals = rawAsks.map((l) => Number(l.total ?? l.amount ?? 0));
    const max = Math.max(0, ...bidTotals, ...askTotals);
    return { bids: rawBids, asks: rawAsks, maxTotal: max };
  }, [visible]);

  return (
    <div className="rounded-lg border border-slate-800 bg-slate-900/60">
      <div className="flex items-center justify-between border-b border-slate-800 px-3 py-2">
        <div className="flex items-center gap-2">
          <h3 className="text-sm font-semibold text-slate-100">
            Orderbook · {pair}
          </h3>
          {isStale && (
            <span
              className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wide text-amber-400"
              role="status"
            >
              Stale
            </span>
          )}
        </div>
        <button
          type="button"
          onClick={() => refetch()}
          className="rounded border border-slate-700 px-2 py-0.5 text-xs text-slate-300 hover:bg-slate-800"
        >
          Refresh
        </button>
      </div>

      {isStale && (
        <div
          className="border-b border-amber-500/20 bg-amber-500/10 px-3 py-1.5 text-xs text-amber-300"
          role="alert"
        >
          Refresh failed — showing last successful snapshot.
        </div>
      )}

      {isInitialError && (
        <div
          className="px-3 py-6 text-center text-sm text-rose-400"
          role="alert"
        >
          Failed to load orderbook: {error?.message ?? "Unknown error"}
        </div>
      )}

      {!visible && isLoading && !isInitialError && (
        <div className="px-3 py-6 text-center text-sm text-slate-400">
          Loading orderbook…
        </div>
      )}

      {visible && (
        <div className="grid grid-cols-2 divide-x divide-slate-800">
          <div>
            <div className="grid grid-cols-3 gap-2 border-b border-slate-800 px-3 py-1 text-[10px] uppercase tracking-wide text-slate-500">
              <span>Bid</span>
              <span className="text-right">Amount</span>
              <span className="text-right">Total</span>
            </div>
            {bids.length === 0 ? (
              <div className="px-3 py-4 text-center text-xs text-slate-500">
                No bids
              </div>
            ) : (
              bids.map((level, i) => (
                <LevelRow
                  key={`bid-${level.price}-${i}`}
                  level={level}
                  side="bid"
                  maxTotal={maxTotal}
                />
              ))
            )}
          </div>
          <div>
            <div className="grid grid-cols-3 gap-2 border-b border-slate-800 px-3 py-1 text-[10px] uppercase tracking-wide text-slate-500">
              <span>Ask</span>
              <span className="text-right">Amount</span>
              <span className="text-right">Total</span>
            </div>
            {asks.length === 0 ? (
              <div className="px-3 py-4 text-center text-xs text-slate-500">
                No asks
              </div>
            ) : (
              asks.map((level, i) => (
                <LevelRow
                  key={`ask-${level.price}-${i}`}
                  level={level}
                  side="ask"
                  maxTotal={maxTotal}
                />
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
}
