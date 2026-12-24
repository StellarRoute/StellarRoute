import { renderHook, act, waitFor } from '@testing-library/react';
import { useTransactionHistory } from '../useTransactionHistory';

const STORAGE_PREFIX = 'stellarroute:tx-history:';

function seed(address: string, rows: unknown[]) {
  window.localStorage.setItem(`${STORAGE_PREFIX}${address}`, JSON.stringify(rows));
}

function read(address: string) {
  const raw = window.localStorage.getItem(`${STORAGE_PREFIX}${address}`);
  return raw ? JSON.parse(raw) : null;
}

const ADDRESS_A = 'GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF';
const ADDRESS_B = 'GBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBX';

const ROW_A = { id: 'a-1', hash: 'hash-a', status: 'success', timestamp: 1 };
const ROW_B = { id: 'b-1', hash: 'hash-b', status: 'success', timestamp: 2 };

describe('useTransactionHistory account switching', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it('never writes account A rows under account B key when switching A -> B', async () => {
    seed(ADDRESS_A, [ROW_A]);
    seed(ADDRESS_B, [ROW_B]);

    const { rerender } = renderHook(
      ({ address }: { address: string }) => useTransactionHistory(address),
      { initialProps: { address: ADDRESS_A } },
    );

    await waitFor(() => expect(read(ADDRESS_A)).toEqual([ROW_A]));

    rerender({ address: ADDRESS_B });

    await waitFor(() => expect(read(ADDRESS_B)).toEqual([ROW_B]));
    expect(read(ADDRESS_A)).toEqual([ROW_A]);
  });

  it('never writes account B rows under account A key when switching B -> A', async () => {
    seed(ADDRESS_A, [ROW_A]);
    seed(ADDRESS_B, [ROW_B]);

    const { rerender } = renderHook(
      ({ address }: { address: string }) => useTransactionHistory(address),
      { initialProps: { address: ADDRESS_B } },
    );

    await waitFor(() => expect(read(ADDRESS_B)).toEqual([ROW_B]));

    rerender({ address: ADDRESS_A });

    await waitFor(() => expect(read(ADDRESS_A)).toEqual([ROW_A]));
    expect(read(ADDRESS_B)).toEqual([ROW_B]);
  });

  it('does not persist previous account rows when switching to an empty history', async () => {
    seed(ADDRESS_A, [ROW_A]);
    window.localStorage.removeItem(`${STORAGE_PREFIX}${ADDRESS_B}`);

    const { rerender } = renderHook(
      ({ address }: { address: string }) => useTransactionHistory(address),
      { initialProps: { address: ADDRESS_A } },
    );

    await waitFor(() => expect(read(ADDRESS_A)).toEqual([ROW_A]));

    rerender({ address: ADDRESS_B });

    await waitFor(() => expect(read(ADDRESS_B)).toEqual([]));
    expect(read(ADDRESS_A)).toEqual([ROW_A]);
  });

  it('does not persist previous account rows when switching from an empty history', async () => {
    window.localStorage.removeItem(`${STORAGE_PREFIX}${ADDRESS_A}`);
    seed(ADDRESS_B, [ROW_B]);

    const { rerender } = renderHook(
      ({ address }: { address: string }) => useTransactionHistory(address),
      { initialProps: { address: ADDRESS_A } },
    );

    await waitFor(() => expect(read(ADDRESS_A)).toEqual([]));

    rerender({ address: ADDRESS_B });

    await waitFor(() => expect(read(ADDRESS_B)).toEqual([ROW_B]));
    expect(read(ADDRESS_A)).toEqual([]);
  });
});
