import { renderHook, waitFor } from '@testing-library/react';
import { useOrderbook } from '../useOrderbook';

const mockFetchOrderbook = jest.fn();

jest.mock('../useApi', () => ({
  useApi: (path: string | null, options?: { pollingInterval?: number }) => {
    if (path === null) {
      return { data: undefined, error: undefined, isLoading: false, refresh: jest.fn() };
    }
    return mockFetchOrderbook(path, options);
  },
}));

describe('useOrderbook', () => {
  beforeEach(() => {
    mockFetchOrderbook.mockReset();
    mockFetchOrderbook.mockReturnValue({
      data: undefined,
      error: undefined,
      isLoading: false,
      refresh: jest.fn(),
    });
  });

  it('does not request the orderbook until both canonical asset IDs are present', () => {
    const { rerender } = renderHook(
      ({ base, quote }: { base?: string; quote?: string }) =>
        useOrderbook(base, quote, { pollingInterval: 5000 }),
      { initialProps: { base: undefined, quote: undefined } as { base?: string; quote?: string } },
    );

    expect(mockFetchOrderbook).not.toHaveBeenCalled();

    rerender({ base: 'native', quote: undefined });
    expect(mockFetchOrderbook).not.toHaveBeenCalled();

    rerender({ base: 'native', quote: 'USDC' });
    expect(mockFetchOrderbook).toHaveBeenCalledTimes(1);
    expect(mockFetchOrderbook).toHaveBeenCalledWith(
      expect.stringContaining('native'),
      expect.objectContaining({ pollingInterval: 5000 }),
    );
  });

  it('stops polling when the selection is cleared', async () => {
    const { rerender } = renderHook(
      ({ base, quote }: { base?: string; quote?: string }) =>
        useOrderbook(base, quote, { pollingInterval: 5000 }),
      { initialProps: { base: 'native', quote: 'USDC' } as { base?: string; quote?: string } },
    );

    await waitFor(() => expect(mockFetchOrderbook).toHaveBeenCalled());

    mockFetchOrderbook.mockClear();
    rerender({ base: undefined, quote: undefined });

    expect(mockFetchOrderbook).not.toHaveBeenCalled();
  });
});
