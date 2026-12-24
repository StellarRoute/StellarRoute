import { useCallback, useMemo } from 'react';
import { useApi } from './useApi';

export interface OrderbookLevel {
  price: string;
  amount: string;
  total?: string;
}

export interface OrderbookData {
  bids: OrderbookLevel[];
  asks: OrderbookLevel[];
  timestamp?: number;
}

export interface UseOrderbookOptions {
  baseAsset?: string | null;
  quoteAsset?: string | null;
  pollingInterval?: number;
  enabled?: boolean;
}

export interface UseOrderbookResult {
  orderbook: OrderbookData | null;
  loading: boolean;
  error: Error | null;
  refresh: () => Promise<void>;
  isReady: boolean;
}

/**
 * Fetches and polls the orderbook for a canonical asset pair.
 *
 * Requests are skipped until both canonical asset IDs are present so the
 * orderbook page does not issue incomplete requests before pair discovery
 * resolves. Clearing either asset stops polling.
 */
export function useOrderbook({
  baseAsset,
  quoteAsset,
  pollingInterval,
  enabled = true,
}: UseOrderbookOptions): UseOrderbookResult {
  const canonicalBase = baseAsset?.trim() || null;
  const canonicalQuote = quoteAsset?.trim() || null;
  const isReady = Boolean(canonicalBase && canonicalQuote);

  const path = useMemo(() => {
    if (!isReady) {
      return null;
    }
    return `/orderbook/${encodeURIComponent(canonicalBase!)}/${encodeURIComponent(
      canonicalQuote!,
    )}`;
  }, [isReady, canonicalBase, canonicalQuote]);

  const { data, loading, error, refetch } = useApi<OrderbookData>(path, {
    pollingInterval: isReady && enabled ? pollingInterval : undefined,
    enabled: isReady && enabled,
  });

  const refresh = useCallback(async () => {
    if (!isReady || !enabled) {
      return;
    }
    await refetch();
  }, [isReady, enabled, refetch]);

  return {
    orderbook: isReady ? data : null,
    loading: isReady && enabled ? loading : false,
    error: isReady && enabled ? error : null,
    refresh,
    isReady,
  };
}

export default useOrderbook;
