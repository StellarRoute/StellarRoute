import { renderHook, act } from '@testing-library/react';
import { useTransactionHistory, getHistoryKey, getLegacyHistoryKey } from '../useTransactionHistory';

const mockWallet = { address: 'GABC123' };
const mockNetwork = { network: 'testnet' };

jest.mock('../../context/WalletContext', () => ({
  useWallet: () => mockWallet,
}));

jest.mock('../../context/NetworkContext', () => ({
  useNetwork: () => mockNetwork,
}));

describe('useTransactionHistory network scoping', () => {
  beforeEach(() => {
    window.localStorage.clear();
    mockWallet.address = 'GABC123';
    mockNetwork.network = 'testnet';
  });

  it('isolates records and clears between networks for the same address', () => {
    const { result, rerender } = renderHook(() => useTransactionHistory());

    act(() => {
      result.current.addTransaction({ id: 'tx-testnet', hash: 'h1' } as never);
    });

    mockNetwork.network = 'public';
    rerender();

    expect(result.current.history).toHaveLength(0);

    act(() => {
      result.current.addTransaction({ id: 'tx-public', hash: 'h2' } as never);
    });

    act(() => {
      result.current.clearHistory();
    });

    mockNetwork.network = 'testnet';
    rerender();

    expect(result.current.history).toHaveLength(1);
    expect(result.current.history[0].id).toBe('tx-testnet');
  });

  it('migrates legacy entries without a network marker to the current network', () => {
    const legacyKey = getLegacyHistoryKey('GABC123');
    window.localStorage.setItem(
      legacyKey,
      JSON.stringify([{ id: 'legacy-tx', hash: 'h0' }]),
    );

    const { result } = renderHook(() => useTransactionHistory());

    expect(result.current.history).toHaveLength(1);
    expect(result.current.history[0].id).toBe('legacy-tx');
    expect(window.localStorage.getItem(legacyKey)).toBeNull();
    expect(window.localStorage.getItem(getHistoryKey('testnet', 'GABC123'))).not.toBeNull();
  });
});
