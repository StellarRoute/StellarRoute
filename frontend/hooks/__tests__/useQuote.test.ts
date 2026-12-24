import { renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { PriceQuote } from '@/types';

const mockUseQuoteRefresh = vi.fn();
const mockUseQuoteStream = vi.fn();

vi.mock('../useQuoteRefresh', () => ({
  useQuoteRefresh: (...args: unknown[]) => mockUseQuoteRefresh(...args),
}));

vi.mock('../useApi', () => ({
  useQuoteStream: (...args: unknown[]) => mockUseQuoteStream(...args),
}));

import { useQuote } from '../useQuote';

function makeQuote(overrides: Partial<PriceQuote> = {}): PriceQuote {
  return {
    base_asset: { asset_type: 'native' },
    quote_asset: { asset_type: 'credit_alphanum4', asset_code: 'USDC', asset_issuer: 'GISSUER' },
    amount: '100',
    price: '2.5',
    total: '250',
    quote_type: 'sell',
    path: [
      { from_asset: { asset_type: 'native' }, to_asset: { asset_type: 'credit_alphanum4', asset_code: 'USDC', asset_issuer: 'GISSUER' } },
    ],
    timestamp: Date.now(),
    ...overrides,
  };
}

function refreshState(overrides: Record<string, unknown> = {}) {
  return {
    data: undefined,
    loading: false,
    error: null,
    isStale: false,
    isRecovering: false,
    retryAttempt: 0,
    hasPendingRetry: false,
    pendingRetryRemainingMs: 0,
    cancelRetry: vi.fn(),
    refresh: vi.fn(),
    lastQuotedAtMs: null,
    requestId: null,
    manualRefreshCoolingDown: false,
    autoRefreshEnabled: true,
    setAutoRefreshEnabled: vi.fn(),
    rateLimitRemainingMs: 0,
    ...overrides,
  };
}

function streamState(overrides: Record<string, unknown> = {}) {
  return {
    data: null,
    isConnected: false,
    error: null,
    ...overrides,
  };
}

describe('useQuote', () => {
  beforeEach(() => {
    mockUseQuoteRefresh.mockReset();
    mockUseQuoteStream.mockReset();
    mockUseQuoteRefresh.mockReturnValue(refreshState());
    mockUseQuoteStream.mockReturnValue(streamState());
  });

  it('configures debounced quote refresh and forwards current inputs', () => {
    const { rerender } = renderHook(
      ({ fromToken, toToken, amount }) =>
        useQuote({ fromToken, toToken, amount, type: 'sell' }),
      { initialProps: { fromToken: 'native', toToken: 'USDC:GISSUER', amount: 100 } },
    );

    expect(mockUseQuoteRefresh).toHaveBeenLastCalledWith(
      'native',
      'USDC:GISSUER',
      100,
      'sell',
      { debounceMs: 300, autoRefreshIntervalMs: 15_000 },
    );

    rerender({ fromToken: 'native', toToken: 'USDC:GISSUER', amount: 250 });

    expect(mockUseQuoteRefresh).toHaveBeenLastCalledWith(
      'native',
      'USDC:GISSUER',
      250,
      'sell',
      { debounceMs: 300, autoRefreshIntervalMs: 15_000 },
    );
  });

  it('ignores stale polling data after input change by following the latest refresh state', () => {
    const staleQuote = makeQuote({ amount: '100', total: '111', price: '1.11' });
    const freshQuote = makeQuote({ amount: '250', total: '500', price: '2.0' });

    mockUseQuoteRefresh
      .mockReturnValueOnce(refreshState({ data: staleQuote, lastQuotedAtMs: 1, requestId: 'req-old' }))
      .mockReturnValueOnce(refreshState({ data: freshQuote, lastQuotedAtMs: 2, requestId: 'req-new' }));

    const { result, rerender } = renderHook(
      ({ amount }) => useQuote({ fromToken: 'native', toToken: 'USDC:GISSUER', amount, type: 'sell' }),
      { initialProps: { amount: 100 } },
    );

    expect(result.current.outputAmount).toBe(111);
    expect(result.current.requestId).toBe('req-old');

    rerender({ amount: 250 });

    // After input change the hook must expose the latest response, not the stale one.
    expect(result.current.outputAmount).toBe(500);
    expect(result.current.requestId).toBe('req-new');
    expect(result.current.isStale).toBe(false);
  });

  it('surfaces error state when no quote data is available', () => {
    mockUseQuoteRefresh.mockReturnValue(
      refreshState({ error: new Error('Quote fetch failed'), loading: false, data: undefined }),
    );

    const { result } = renderHook(() =>
      useQuote({ fromToken: 'native', toToken: 'USDC:GISSUER', amount: 100, type: 'sell' }),
    );

    expect(result.current.error).toBeInstanceOf(Error);
    expect(result.current.error?.message).toBe('Quote fetch failed');
    expect(result.current.outputAmount).toBe(0);
    expect(result.current.loading).toBe(false);
  });

  it('does not throw on unmount during an in-flight request', () => {
    const cancelRetry = vi.fn();
    mockUseQuoteRefresh.mockReturnValue(
      refreshState({
        loading: true,
        data: undefined,
        error: null,
        hasPendingRetry: true,
        cancelRetry,
      }),
    );

    const { unmount, result } = renderHook(() =>
      useQuote({ fromToken: 'native', toToken: 'USDC:GISSUER', amount: 100, type: 'sell' }),
    );

    expect(result.current.loading).toBe(true);
    expect(() => unmount()).not.toThrow();
    // The hook exposes cancellation control; unmount must be safe without leaking updates.
    expect(result.current.cancelRetry).toBe(cancelRetry);
  });
});
