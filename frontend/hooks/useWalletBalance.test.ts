import { renderHook, waitFor, act } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useWalletBalance } from './useWalletBalance';
import { XLM_FEE_RESERVE } from '@/lib/stellar-reserves';

const TEST_ADDRESS = 'GABCDEFGHIJKLMNOPWXYZ';
const OTHER_ADDRESS = 'GOTHERADDRESS1234567890';

function mockHorizonAccount(balances: Array<{ balance: string; asset_type: string; asset_code?: string; asset_issuer?: string }>) {
  return vi.fn(() =>
    Promise.resolve({
      ok: true,
      json: () => Promise.resolve({ balances }),
    } as Response)
  );
}

describe('useWalletBalance', () => {
  beforeEach(() => {
    vi.spyOn(global, 'fetch').mockImplementation(() =>
      Promise.resolve({
        ok: true,
        json: () => Promise.resolve({ balances: [] }),
      } as Response),
    );
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('returns null balances when disconnected', () => {
    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: 'native',
        isConnected: false,
        network: 'testnet',
      })
    );

    expect(result.current.balance).toBeNull();
    expect(result.current.spendableBalance).toBeNull();
    expect(result.current.loading).toBe(false);
    expect(result.current.error).toBeNull();
  });

  it('returns null balances when address is missing', () => {
    const { result } = renderHook(() =>
      useWalletBalance({
        address: null,
        asset: 'native',
        isConnected: true,
        network: 'testnet',
      })
    );

    expect(result.current.balance).toBeNull();
    expect(result.current.spendableBalance).toBeNull();
    expect(result.current.loading).toBe(false);
  });

  it('fetches native balance from Horizon testnet', async () => {
    global.fetch = mockHorizonAccount([
      { balance: '42.5000000', asset_type: 'native' },
    ]) as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: 'native',
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(global.fetch).toHaveBeenCalledWith(
      `https://horizon-testnet.stellar.org/accounts/${encodeURIComponent(TEST_ADDRESS)}`,
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
    expect(result.current.balance).toBe('42.5000000');
    expect(result.current.spendableBalance).toBe(
      (42.5 - XLM_FEE_RESERVE).toFixed(7)
    );
    expect(result.current.error).toBeNull();
  });

  it('fetches token balance by code and issuer', async () => {
    const issuer = 'GATEMHCCKCY67ZUCKTROYN24ZYT5GK4EQZ65JJLDHKHRUZI3EUEKMTCH';
    global.fetch = mockHorizonAccount([
      { balance: '50.0000000', asset_type: 'native' },
      {
        balance: '250.1234567',
        asset_type: 'credit_alphanum4',
        asset_code: 'USDC',
        asset_issuer: issuer,
      },
    ]) as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: `USDC:${issuer}`,
        isConnected: true,
        network: 'mainnet',
      })
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(global.fetch).toHaveBeenCalledWith(
      `https://horizon.stellar.org/accounts/${encodeURIComponent(TEST_ADDRESS)}`,
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
    expect(result.current.balance).toBe('250.1234567');
    expect(result.current.spendableBalance).toBe('250.1234567');
  });

  it('subtracts selling liabilities from issued-asset spendable balance (keeps total)', async () => {
    const issuer = 'GATEMHCCKCY67ZUCKTROYN24ZYT5GK4EQZ65JJLDHKHRUZI3EUEKMTCH';
    global.fetch = mockHorizonAccount([
      {
        balance: '100.0000000',
        asset_type: 'credit_alphanum4',
        asset_code: 'USDC',
        asset_issuer: issuer,
        selling_liabilities: '12.3456789',
      },
    ]) as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: `USDC:${issuer}`,
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => expect(result.current.loading).toBe(false));

    expect(result.current.balance).toBe('100.0000000');
    expect(result.current.spendableBalance).toBe('87.6543211');
  });

  it('clamps issued-asset spendable balance at zero when fully reserved', async () => {
    const issuer = 'GATEMHCCKCY67ZUCKTROYN24ZYT5GK4EQZ65JJLDHKHRUZI3EUEKMTCH';
    global.fetch = mockHorizonAccount([
      {
        balance: '5.0000000',
        asset_type: 'credit_alphanum4',
        asset_code: 'USDC',
        asset_issuer: issuer,
        selling_liabilities: '5.0000000',
      },
    ]) as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: `USDC:${issuer}`,
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => expect(result.current.loading).toBe(false));

    expect(result.current.balance).toBe('5.0000000');
    expect(result.current.spendableBalance).toBe('0.0000000');
  });

  it('handles smallest supported unit for issued assets', async () => {
    const issuer = 'GATEMHCCKCY67ZUCKTROYN24ZYT5GK4EQZ65JJLDHKHRUZI3EUEKMTCH';
    global.fetch = mockHorizonAccount([
      {
        balance: '0.0000002',
        asset_type: 'credit_alphanum4',
        asset_code: 'USDC',
        asset_issuer: issuer,
        selling_liabilities: '0.0000001',
      },
    ]) as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: `USDC:${issuer}`,
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => expect(result.current.loading).toBe(false));

    expect(result.current.balance).toBe('0.0000002');
    expect(result.current.spendableBalance).toBe('0.0000001');
  });

  it('returns zero when asset is not held', async () => {
    global.fetch = mockHorizonAccount([
      { balance: '10.0000000', asset_type: 'native' },
    ]) as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: 'USDC:GATEMHCCKCY67ZUCKTROYN24ZYT5GK4EQZ65JJLDHKHRUZI3EUEKMTCH',
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.balance).toBe('0');
    expect(result.current.spendableBalance).toBe('0');
  });

  it('treats Horizon 404 as zero balance (unfunded account)', async () => {
    global.fetch = vi.fn(() =>
      Promise.resolve({
        ok: false,
        status: 404,
        json: () => Promise.reject(new Error('not found')),
      })
    ) as unknown as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: 'native',
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.balance).toBe('0');
    expect(result.current.spendableBalance).toBe(
      Math.max(0, 0 - XLM_FEE_RESERVE).toFixed(7)
    );
    expect(result.current.error).toBeNull();
  });

  it('sets error when Horizon responds with failure', async () => {
    global.fetch = vi.fn(() =>
      Promise.resolve({
        ok: false,
        status: 500,
        json: () => Promise.reject(new Error('server error')),
      })
    ) as unknown as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: 'native',
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.balance).toBeNull();
    expect(result.current.spendableBalance).toBeNull();
    expect(result.current.error?.message).toBe('Unable to load wallet balance.');
  });

  it('aborts in-flight fetch when dependencies change', async () => {
    let resolveFirst: (value: unknown) => void;
    const firstPromise = new Promise((resolve) => {
      resolveFirst = resolve;
    });

    global.fetch = vi.fn(() => firstPromise) as typeof fetch;

    const { rerender, unmount } = renderHook(
      (props: { asset: string }) =>
        useWalletBalance({
          address: TEST_ADDRESS,
          asset: props.asset,
          isConnected: true,
          network: 'testnet',
        }),
      { initialProps: { asset: 'native' } }
    );

    rerender({ asset: 'USDC:GABC' });

    await act(async () => {
      resolveFirst!({
        ok: true,
        json: () =>
          Promise.resolve({
            balances: [{ balance: '99.0000000', asset_type: 'native' }],
          }),
      });
    });

    unmount();
    expect(global.fetch).toHaveBeenCalled();
  });

  it('discards the previous balance during a deferred account switch and ignores late responses', async () => {
    let resolveFirst: (value: unknown) => void;
    const firstPromise = new Promise((resolve) => {
      resolveFirst = resolve;
    });
    const secondPromise = new Promise(() => {});

    global.fetch = vi
      .fn()
      .mockImplementationOnce(() => firstPromise)
      .mockImplementationOnce(() => secondPromise) as typeof fetch;

    const { result, rerender } = renderHook(
      (props: { address: string }) =>
        useWalletBalance({
          address: props.address,
          asset: 'native',
          isConnected: true,
          network: 'testnet',
        }),
      { initialProps: { address: TEST_ADDRESS } }
    );

    await act(async () => {
      resolveFirst!({
        ok: true,
        json: () =>
          Promise.resolve({
            balances: [{ balance: '99.0000000', asset_type: 'native' }],
          }),
      });
    });

    await waitFor(() => {
      expect(result.current.balance).toBe('99.0000000');
    });

    rerender({ address: OTHER_ADDRESS });

    expect(result.current.balance).toBeNull();
    expect(result.current.spendableBalance).toBeNull();
    expect(result.current.loading).toBe(true);
  });

  it('discards the previous balance during a deferred network switch', async () => {
    let resolveFirst: (value: unknown) => void;
    const firstPromise = new Promise((resolve) => {
      resolveFirst = resolve;
    });
    const secondPromise = new Promise(() => {});

    global.fetch = vi
      .fn()
      .mockImplementationOnce(() => firstPromise)
      .mockImplementationOnce(() => secondPromise) as typeof fetch;

    const { result, rerender } = renderHook(
      (props: { network: 'mainnet' | 'testnet' }) =>
        useWalletBalance({
          address: TEST_ADDRESS,
          asset: 'native',
          isConnected: true,
          network: props.network,
        }),
      { initialProps: { network: 'testnet' as 'mainnet' | 'testnet' } }
    );

    await act(async () => {
      resolveFirst!({
        ok: true,
        json: () =>
          Promise.resolve({
            balances: [{ balance: '12.0000000', asset_type: 'native' }],
          }),
      });
    });

    await waitFor(() => {
      expect(result.current.balance).toBe('12.0000000');
    });

    rerender({ network: 'mainnet' });

    expect(result.current.balance).toBeNull();
    expect(result.current.spendableBalance).toBeNull();
    expect(result.current.loading).toBe(true);
  });

  it('discards the previous balance during a deferred asset switch', async () => {
    let resolveFirst: (value: unknown) => void;
    const firstPromise = new Promise((resolve) => {
      resolveFirst = resolve;
    });
    const secondPromise = new Promise(() => {});

    global.fetch = vi
      .fn()
      .mockImplementationOnce(() => firstPromise)
      .mockImplementationOnce(() => secondPromise) as typeof fetch;

    const { result, rerender } = renderHook(
      (props: { asset: string }) =>
        useWalletBalance({
          address: TEST_ADDRESS,
          asset: props.asset,
          isConnected: true,
          network: 'testnet',
        }),
      { initialProps: { asset: 'native' } }
    );

    await act(async () => {
      resolveFirst!({
        ok: true,
        json: () =>
          Promise.resolve({
            balances: [{ balance: '7.0000000', asset_type: 'native' }],
          }),
      });
    });

    await waitFor(() => {
      expect(result.current.balance).toBe('7.0000000');
    });

    rerender({ asset: 'USDC:GABC' });

    expect(result.current.balance).toBeNull();
    expect(result.current.spendableBalance).toBeNull();
    expect(result.current.loading).toBe(true);
  });

  it('never returns hardcoded stub balance in production path', async () => {
    global.fetch = mockHorizonAccount([
      { balance: '7.2500000', asset_type: 'native' },
    ]) as typeof fetch;

    const { result } = renderHook(() =>
      useWalletBalance({
        address: TEST_ADDRESS,
        asset: 'native',
        isConnected: true,
        network: 'testnet',
      })
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.balance).not.toBe('10000.0000000');
    expect(result.current.spendableBalance).not.toBe('10000.0000000');
  });
});
