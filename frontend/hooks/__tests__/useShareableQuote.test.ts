import { act, renderHook } from '@testing-library/react';
import { useShareableQuote } from '../useShareableQuote';

let mockSearchParams = new URLSearchParams();

jest.mock('next/navigation', () => ({
  useSearchParams: () => mockSearchParams,
}));

const STALE_TIMESTAMP = Date.now() - 60 * 60 * 1000;
const FRESH_TIMESTAMP = Date.now();

function setUrl(params: Record<string, string>) {
  mockSearchParams = new URLSearchParams(params);
}

describe('useShareableQuote staleness', () => {
  beforeEach(() => {
    setUrl({});
  });

  it('marks a stale link as stale', () => {
    setUrl({
      amount: '100',
      from: 'XLM',
      to: 'USDC',
      timestamp: String(STALE_TIMESTAMP),
    });

    const { result } = renderHook(() => useShareableQuote());

    expect(result.current.quote).not.toBeNull();
    expect(result.current.isStale).toBe(true);
  });

  it('does not mark a fresh link as stale', () => {
    setUrl({
      amount: '100',
      from: 'XLM',
      to: 'USDC',
      timestamp: String(FRESH_TIMESTAMP),
    });

    const { result } = renderHook(() => useShareableQuote());

    expect(result.current.isStale).toBe(false);
  });

  it('recomputes staleness when navigating between stale, fresh, and timestamp-free links', () => {
    setUrl({
      amount: '100',
      from: 'XLM',
      to: 'USDC',
      timestamp: String(STALE_TIMESTAMP),
    });

    const { result, rerender } = renderHook(() => useShareableQuote());
    expect(result.current.isStale).toBe(true);

    // Navigate to a fresh link in the same mount.
    act(() => {
      setUrl({
        amount: '100',
        from: 'XLM',
        to: 'USDC',
        timestamp: String(FRESH_TIMESTAMP),
      });
    });
    rerender();
    expect(result.current.isStale).toBe(false);

    // Navigate to a timestamp-free link.
    act(() => {
      setUrl({ amount: '100', from: 'XLM', to: 'USDC' });
    });
    rerender();
    expect(result.current.quote).toBeNull();
    expect(result.current.isStale).toBe(false);

    // Navigate back to a stale link.
    act(() => {
      setUrl({
        amount: '100',
        from: 'XLM',
        to: 'USDC',
        timestamp: String(STALE_TIMESTAMP),
      });
    });
    rerender();
    expect(result.current.isStale).toBe(true);
  });

  it('treats malformed timestamps as not stale', () => {
    setUrl({
      amount: '100',
      from: 'XLM',
      to: 'USDC',
      timestamp: 'not-a-number',
    });

    const { result } = renderHook(() => useShareableQuote());

    expect(result.current.quote).toBeNull();
    expect(result.current.isStale).toBe(false);
  });
});
