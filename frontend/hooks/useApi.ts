'use client';

/**
 * Custom React hooks for StellarRoute data fetching.
 *
 * Each hook returns { data, loading, error } and handles:
 *  - Request cancellation on unmount (AbortController)
 *  - Auto-refresh intervals where appropriate
 *  - Debounced parameters for useQuote
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { toast } from 'sonner';

import { useWallet } from '@/components/providers/wallet-provider';
import {
  StellarRouteApiError,
  STATUS_PAGE_REFRESH_MS,
} from '@/lib/api/client';
import type { DepsHealthStatus } from '@/lib/api/client';
import { useStellarRouteClient } from '@/hooks/useStellarRouteClient';
import { getApiBaseUrl } from '@/lib/network-endpoints';
import { QUOTE_AMOUNT_DEBOUNCE_MS } from '@/lib/quote-stale';
import type {
  HealthStatus,
  Orderbook,
  PriceHistoryResponse,
  PairsResponse,
  PriceQuote,
  QuoteType,
  RoutesResponse,
  TradingPair,
  CacheMetricsResponse,
  PoolStatsResponse,
} from '@/types';

// ---------------------------------------------------------------------------
// Shared state shape
// ---------------------------------------------------------------------------

export interface UseApiState<T> {
  data: T | undefined;
  loading: boolean;
  error: StellarRouteApiError | Error | null;
}

// ---------------------------------------------------------------------------
// Internal: generic fetch hook
// ---------------------------------------------------------------------------

interface UseFetchOptions {
  refreshIntervalMs?: number;
  skip?: boolean;
  showToastOnError?: boolean;
  /**
   * When true, a failed refresh keeps the last successful snapshot visible
   * instead of clearing `data`. The snapshot is still cleared when the
   * request dependencies change (e.g. a different pair is selected).
   */
  keepPreviousDataOnError?: boolean;
}

function useFetch<T>(
  fetcher: (signal: AbortSignal) => Promise<T>,
  deps: unknown[],
  {
    refreshIntervalMs,
    skip = false,
    showToastOnError = false,
    keepPreviousDataOnError = false,
  }: UseFetchOptions = {}
): UseApiState<T> & { refresh: () => void } {
  const [state, setState] = useState<UseApiState<T>>({
    data: undefined,
    loading: true,
    error: null,
  });

  const fetcherRef = useRef(fetcher);

  useEffect(() => {
    fetcherRef.current = fetcher;
  }, [fetcher]);

  const [tick, setTick] = useState(0);
  const refresh = useCallback(() => setTick((n) => n + 1), []);

  // Track the dependency signature so we can tell a refresh (same deps) from
  // a parameter change (different deps, e.g. a newly selected pair).
  const depsKey = JSON.stringify(deps);
  const prevDepsKeyRef = useRef<string | undefined>(undefined);

  useEffect(() => {
    if (skip) {
      setState({ data: undefined, loading: false, error: null });
      return;
    }

    const controller = new AbortController();
    const depsChanged = prevDepsKeyRef.current !== depsKey;
    prevDepsKeyRef.current = depsKey;

    setState((prev) => ({
      // On a parameter change, drop the previous snapshot so a different
      // pair never shows rows from the old one. On a refresh, keep it.
      data: depsChanged ? undefined : prev.data,
      loading: true,
      error: null,
    }));

    fetcherRef
      .current(controller.signal)
      .then((data) => {
        if (!controller.signal.aborted) {
          setState({ data, loading: false, error: null });
        }
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) {
          const finalError =
            err instanceof Error ? err : new Error(String(err));
          setState((prev) => ({
            data: keepPreviousDataOnError ? prev.data : undefined,
            loading: false,
            error: finalError,
          }));

          if (showToastOnError) {
            toast.error(
              finalError instanceof StellarRouteApiError
                ? 'API Error'
                : 'Fetch Error',
              {
                description: finalError.message,
              }
            );
          }
        }
      });

    return () => controller.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tick, skip, showToastOnError, keepPreviousDataOnError, ...deps]);

  useEffect(() => {
    if (!refreshIntervalMs || skip) return;
    const id = setInterval(() => setTick((n) => n + 1), refreshIntervalMs);
    return () => clearInterval(id);
  }, [refreshIntervalMs, skip]);

  return { ...state, refresh };
}

function useDebounced<T>(value: T, delayMs: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const id = setTimeout(() => setDebounced(value), delayMs);
    return () => clearTimeout(id);
  }, [value, delayMs]);
  return debounced;
}

export function usePairs(): UseApiState<TradingPair[]> & {
  refresh: () => void;
} {
  const client = useStellarRouteClient();
  return useFetch(
    (signal) =>
      client
        .getPairs({ signal })
        .then((res: PairsResponse) => res.pairs),
    [client],
    { showToastOnError: true }
  );
}

export function useOrderbook(
  base: string,
  quote: string,
  refreshIntervalMs = 10_000
): UseApiState<Orderbook> & {
  refresh: () => void;
  midpoint?: string;
  spreadBps?: number;
} {
  const client = useStellarRouteClient();
  const result = useFetch(
    (signal) => client.getOrderbook(base, quote, { signal }),
    [client, base, quote],
    { refreshIntervalMs, keepPreviousDataOnError: true }
  );

  let midpoint: string | undefined = undefined;
  let spreadBps: number | undefined = undefined;

  if (result.data) {
    const bids = [...result.data.bids].sort(
      (a, b) => Number(b.price) - Number(a.price)
    );
    const asks = [...result.data.asks].sort(
      (a, b) => Number(a.price) - Number(b.price)
    );
    const bestBid = bids[0] ? Number(bids[0].price) : null;
    const bestAsk = asks[0] ? Number(asks[0].price) : null;

    if (
      bestBid !== null &&
      bestAsk !== null &&
      bestBid > 0 &&
      bestAsk > 0 &&
      bestAsk >= bestBid
    ) {
      const mid = (bestBid + bestAsk) / 2;
      midpoint = mid.toString();
      spreadBps = Math.round(((bestAsk - bestBid) / mid) * 10000);
    }
  }

  return {
    ...result,
    midpoint,
    spreadBps,
  };
}

export function usePriceHistory(
  base: string,
  quote: string,
  refreshIntervalMs = 60_000,
  skip = false
): UseApiState<PriceHistoryResponse> & { refresh: () => void } {
  const client = useStellarRouteClient();
  return useFetch(
    (signal) => client.getPriceHistory(base, quote, { signal }),
    [client, base, quote],
    { refreshIntervalMs, skip: skip || !base || !quote }
  );
}

export function useRoutes(
  base: string,
  quote: string,
  amount?: number,
  limit = 5,
  maxHops = 3
): UseApiState<RoutesResponse> & { refresh: () => void } {
  const client = useStellarRouteClient();
  const debouncedAmount = useDebounced(amount, QUOTE_AMOUNT_DEBOUNCE_MS);
  const skip =
    !base ||
    !quote ||
    debouncedAmount === undefined ||
    Number.isNaN(debouncedAmount) ||
    debouncedAmount <= 0;
  return useFetch(
    (signal) =>
      client.getRoutes(base, quote, debouncedAmount, limit, maxHops, {
        signal,
      }),
    [client, base, quote, debouncedAmount, limit, maxHops],
    { skip }
  );
}

export function useQuote(
  base: string,
  quote: string,
  amount: number | undefined,
  type: QuoteType = 'sell',
  refreshIntervalMs?: number
): UseApiState<PriceQuote> & { refresh: () => void } {
  const client = useStellarRouteClient();
  const debouncedAmount = useDebounced(amount, QUOTE_AMOUNT_DEBOUNCE_MS);

  const skip =
    !base ||
    !quote ||
    debouncedAmount === undefined ||
    !Number.isFinite(debouncedAmount) ||
    debouncedAmount <= 0;

  return useFetch(
    (signal) =>
      client
        .getQuote(base, quote, debouncedAmount, type, {
          signal,
        })
        .then((result) => result.quote),
    [client, base, quote, debouncedAmount, type],
    { refreshIntervalMs, skip }
  );
}

import type { QuoteRequestItem, BatchQuoteResponse } from '@/lib/api/client';

export function useBatchQuote(
  requests: QuoteRequestItem[],
  skip = false,
  refreshIntervalMs?: number
): UseApiState<BatchQuoteResponse> & { refresh: () => void } {
  const client = useStellarRouteClient();
  const hasValidRequests =
    requests.length > 0 &&
    requests.every(
      ({ base, quote, amount, quote_type }) =>
        base.trim().length > 0 &&
        quote.trim().length > 0 &&
        base !== quote &&
        amount !== undefined &&
        Number.isFinite(amount) &&
        amount > 0 &&
        (quote_type === undefined ||
          quote_type === 'sell' ||
          quote_type === 'buy')
    );

  return useFetch(
    (signal) => client.getQuotesBatch(requests, { signal }),
    [client, JSON.stringify(requests)],
    { refreshIntervalMs, skip: skip || !hasValid

/* … truncated 4971 chars — edit only what you need near the top … */
