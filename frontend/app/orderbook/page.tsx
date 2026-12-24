"use client";

import { useEffect, useMemo, useState } from "react";
import { useOrderbook } from "@/hooks/useApi";
import { usePairList } from "@/hooks/usePairList";
import { OrderbookView } from "@/components/OrderbookView";
import { PairSelector } from "@/components/PairSelector";
import { Spinner } from "@/components/ui/Spinner";
import { ErrorState } from "@/components/ui/ErrorState";
import type { Asset } from "@/types";

export default function OrderbookPage() {
  const { pairs, isLoading: pairsLoading, error: pairsError } = usePairList();
  const [selectedPairKey, setSelectedPairKey] = useState<string | null>(null);

  const selectedPair = useMemo(
    () => pairs.find((pair) => pair.key === selectedPairKey) ?? null,
    [pairs, selectedPairKey],
  );

  const baseAsset: Asset | null = selectedPair?.base ?? null;
  const quoteAsset: Asset | null = selectedPair?.quote ?? null;

  const baseAssetId = baseAsset?.canonicalId ?? null;
  const quoteAssetId = quoteAsset?.canonicalId ?? null;
  const hasBothAssets = Boolean(baseAssetId && quoteAssetId);

  useEffect(() => {
    if (selectedPairKey && !selectedPair) {
      setSelectedPairKey(null);
    }
  }, [selectedPairKey, selectedPair]);

  const {
    data: orderbook,
    isLoading: orderbookLoading,
    error: orderbookError,
    refresh,
  } = useOrderbook(baseAssetId, quoteAssetId, {
    enabled: hasBothAssets,
  });

  if (pairsLoading) {
    return (
      <div className="flex h-full items-center justify-center">
        <Spinner />
      </div>
    );
  }

  if (pairsError) {
    return <ErrorState message={pairsError.message} />;
  }

  return (
    <div className="flex h-full flex-col gap-4 p-4">
      <div className="flex items-center justify-between">
        <h1 className="text-xl font-semibold">Orderbook</h1>
        <PairSelector
          pairs={pairs}
          selectedKey={selectedPairKey}
          onSelect={setSelectedPairKey}
        />
      </div>

      {!hasBothAssets ? (
        <div className="flex flex-1 items-center justify-center text-sm text-muted-foreground">
          Select a trading pair to view the orderbook.
        </div>
      ) : orderbookError ? (
        <ErrorState message={orderbookError.message} onRetry={refresh} />
      ) : (
        <OrderbookView
          baseAsset={baseAsset}
          quoteAsset={quoteAsset}
          orderbook={orderbook}
          isLoading={orderbookLoading}
          onRefresh={refresh}
        />
      )}
    </div>
  );
}
