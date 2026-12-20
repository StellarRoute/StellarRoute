// frontend/src/hooks/useTradeActivity.test.ts
import { describe, it, expect, vi, afterEach } from 'vitest';
import { renderHook, act, waitFor } from '@testing-library/react';
import { useTradeActivity } from './useTradeActivity';
import { TradeRecord } from '../types/trade';

const getSwapActivityMock = vi.fn();
const mockStellarRouteClient = { getSwapActivity: getSwapActivityMock };
vi.mock('./useStellarRouteClient', () => ({
  useStellarRouteClient: () => mockStellarRouteClient,
}));

const mockData: TradeRecord[] = Array.from({ length: 15 }, (_, i) => ({
  id: `id-${i}`,
  txHash: `hash-${i}1234567890`,
  timestamp: new Date(2026, i, 1),
  action: i % 2 === 0 ? 'BUY' : 'SELL',
  amount: (10 + i).toString(),
  asset: 'XLM',
}));

describe('useTradeActivity hook', () => {
  it('should initialize with default states', () => {
    const { result } = renderHook(() => useTradeActivity({ address: 'G...', initialData: mockData }));
    expect(result.current.page).toBe(1);
    expect(result.current.totalPages).toBe(2);
    expect(result.current.data.length).toBe(10);
  });

  it('should handle pagination switching', () => {
    const { result } = renderHook(() => useTradeActivity({ address: 'G...', initialData: mockData }));
    act(() => {
      result.current.setPage(2);
    });
    expect(result.current.page).toBe(2);
    expect(result.current.data.length).toBe(5);
  });

  it('should handle field switching on sorting sorting', () => {
    const { result } = renderHook(() => useTradeActivity({ address: 'G...', initialData: mockData }));
    expect(result.current.sortField).toBe('timestamp');
    act(() => {
      result.current.handleSort('amount');
    });
    expect(result.current.sortField).toBe('amount');
  });

  it('should filter by pair / asset', () => {
    const mixedData: TradeRecord[] = [
      { id: '1', txHash: 'h1', timestamp: new Date(2026, 0, 1), action: 'SWAP', amount: '10', asset: 'XLM → USDC' },
      { id: '2', txHash: 'h2', timestamp: new Date(2026, 0, 2), action: 'SWAP', amount: '20', asset: 'BTC → ETH' },
    ];
    const { result, rerender } = renderHook(
      ({ filters }) => useTradeActivity({ initialData: mixedData, filters }),
      { initialProps: { filters: { pair: 'USDC' } } }
    );
    expect(result.current.data.length).toBe(1);
    expect(result.current.data[0].id).toBe('1');

    // Change filter
    rerender({ filters: { pair: 'ETH' } });
    expect(result.current.data.length).toBe(1);
    expect(result.current.data[0].id).toBe('2');

    // ALL should return both
    rerender({ filters: { pair: 'ALL' } });
    expect(result.current.data.length).toBe(2);
  });

  it('should filter by status / action', () => {
    const mixedData: TradeRecord[] = [
      { id: '1', txHash: 'h1', timestamp: new Date(2026, 0, 1), action: 'BUY', amount: '10', asset: 'XLM' },
      { id: '2', txHash: 'h2', timestamp: new Date(2026, 0, 2), action: 'SELL', amount: '20', asset: 'XLM' },
    ];
    const { result } = renderHook(() =>
      useTradeActivity({ initialData: mixedData, filters: { status: 'BUY' } })
    );
    expect(result.current.data.length).toBe(1);
    expect(result.current.data[0].action).toBe('BUY');
  });

  it('should filter by dateFrom and dateTo range', () => {
    const datesData: TradeRecord[] = [
      { id: '1', txHash: 'h1', timestamp: new Date('2026-01-05T10:00:00Z'), action: 'SWAP', amount: '10', asset: 'XLM' },
      { id: '2', txHash: 'h2', timestamp: new Date('2026-01-15T10:00:00Z'), action: 'SWAP', amount: '20', asset: 'XLM' },
      { id: '3', txHash: 'h3', timestamp: new Date('2026-01-25T10:00:00Z'), action: 'SWAP', amount: '30', asset: 'XLM' },
    ];
    const { result } = renderHook(() =>
      useTradeActivity({
        initialData: datesData,
        filters: {
          dateFrom: '2026-01-10',
          dateTo: '2026-01-20',
        },
      })
    );
    expect(result.current.data.length).toBe(1);
    expect(result.current.data[0].id).toBe('2');
  });

  describe('unknown confirmation times (#1843)', () => {
    afterEach(() => {
      vi.useRealTimers();
      getSwapActivityMock.mockReset();
    });

    it('keeps missing or malformed ledger_closed_at as null across reloads at two different fake times', async () => {
      const address = 'GTESTUNKNOWNTIME';
      const swapsPayload = {
        swaps: [
          {
            event_id: 'evt-null',
            paging_token: 'tok-null',
            ledger_closed_at: null,
            sender: address,
            amount_in: '42',
            source_asset: 'XLM',
            destination_asset: 'USDC',
          },
          {
            event_id: 'evt-bad',
            paging_token: 'tok-bad',
            ledger_closed_at: 'not-a-real-date',
            sender: address,
            amount_in: '10',
            source_asset: 'XLM',
            destination_asset: 'USDC',
          },
        ],
      };

      getSwapActivityMock.mockResolvedValue(swapsPayload);

      // Load #1 at fake time A
      vi.useFakeTimers({ shouldAdvanceTime: true });
      vi.setSystemTime(new Date('2026-03-01T10:00:00Z'));
      const first = renderHook(() => useTradeActivity({ address }));
      await waitFor(() => expect(first.result.current.isLoading).toBe(false));
      expect(first.result.current.data).toHaveLength(2);
      expect(first.result.current.data[0].timestamp).toBeNull();
      expect(first.result.current.data[1].timestamp).toBeNull();
      first.unmount();

      // Load #2 at fake time B (months later) — timestamps must still be null, not fake time A or B
      vi.setSystemTime(new Date('2026-09-15T18:45:00Z'));
      const second = renderHook(() => useTradeActivity({ address }));
      await waitFor(() => expect(second.result.current.isLoading).toBe(false));
      expect(second.result.current.data).toHaveLength(2);
      expect(second.result.current.data[0].timestamp).toBeNull();
      expect(second.result.current.data[1].timestamp).toBeNull();
      second.unmount();
    });

    it('excludes unknown-timestamp rows from date-range filters and sorts them deterministically last', () => {
      const mixed: TradeRecord[] = [
        { id: 'unknown', txHash: 'h-u', timestamp: null, action: 'SWAP', amount: '5', asset: 'XLM → USDC' },
        { id: 'older', txHash: 'h-1', timestamp: new Date('2026-01-05T10:00:00Z'), action: 'SWAP', amount: '10', asset: 'XLM → USDC' },
        { id: 'newer', txHash: 'h-2', timestamp: new Date('2026-01-20T10:00:00Z'), action: 'SWAP', amount: '20', asset: 'XLM → USDC' },
      ];

      // Unfiltered: all 3 rows kept, unknown sorted to the end in both desc and asc order.
      const { result } = renderHook(() => useTradeActivity({ initialData: mixed }));
      expect(result.current.data.map((r) => r.id)).toEqual(['newer', 'older', 'unknown']);

      act(() => {
        result.current.handleSort('timestamp'); // toggle to asc
      });
      expect(result.current.data.map((r) => r.id)).toEqual(['older', 'newer', 'unknown']);

      // Filtered by date range: unknown timestamp is excluded rather than treated as today.
      const filtered = renderHook(() =>
        useTradeActivity({
          initialData: mixed,
          filters: { dateFrom: '2026-01-01', dateTo: '2026-12-31' },
        }),
      );
      expect(filtered.result.current.data.map((r) => r.id)).toEqual(['newer', 'older']);
    });
  });
});