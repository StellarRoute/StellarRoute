import { useEffect, useState } from 'react';

import { XLM_FEE_RESERVE } from '@/lib/stellar-reserves';

export interface UseWalletBalanceOptions {
  address: string | null;
  asset: string;
  isConnected: boolean;
  network: 'mainnet' | 'testnet';
}

export interface UseWalletBalanceResult {
  balance: string | null;
  spendableBalance: string | null;
  loading: boolean;
  error: Error | null;
}

interface HorizonBalance {
  balance: string;
  asset_type: string;
  asset_code?: string;
  asset_issuer?: string;
}

interface BalanceState {
  key: string;
  balance: string | null;
  spendableBalance: string | null;
  loading: boolean;
  error: Error | null;
}

function getHorizonUrl(network: 'mainnet' | 'testnet'): string {
  return network === 'mainnet'
    ? 'https://horizon.stellar.org'
    : 'https://horizon-testnet.stellar.org';
}

function getBalanceKey(
  address: string | null,
  asset: string,
  isConnected: boolean,
  network: 'mainnet' | 'testnet'
): string {
  return `${isConnected ? 'connected' : 'disconnected'}|${address ?? ''}|${network}|${asset}`;
}

function parseAsset(asset: string): { code: string; issuer: string } | null {
  const separatorIndex = asset.indexOf(':');
  if (separatorIndex === -1) {
    return null;
  }

  const code = asset.slice(0, separatorIndex);
  const issuer = asset.slice(separatorIndex + 1);
  if (!code || !issuer) {
    return null;
  }

  return { code, issuer };
}

function findBalance(balances: HorizonBalance[], asset: string): string {
  if (asset === 'native') {
    const native = balances.find((entry) => entry.asset_type === 'native');
    return native?.balance ?? '0';
  }

  const parsed = parseAsset(asset);
  if (!parsed) {
    return '0';
  }

  const token = balances.find(
    (entry) =>
      entry.asset_code === parsed.code && entry.asset_issuer === parsed.issuer
  );
  return token?.balance ?? '0';
}

function computeSpendableBalance(balance: string, asset: string): string {
  if (asset !== 'native') {
    return balance;
  }

  const numericBalance = Number(balance);
  if (!Number.isFinite(numericBalance)) {
    return balance;
  }

  return Math.max(0, numericBalance - XLM_FEE_RESERVE).toFixed(7);
}

function createEmptyState(key: string, loading: boolean): BalanceState {
  return {
    key,
    balance: null,
    spendableBalance: null,
    loading,
    error: null,
  };
}

export function useWalletBalance({
  address,
  asset,
  isConnected,
  network,
}: UseWalletBalanceOptions): UseWalletBalanceResult {
  const key = getBalanceKey(address, asset, isConnected, network);
  const shouldFetch = isConnected && Boolean(address);

  const [state, setState] = useState<BalanceState>(() =>
    createEmptyState(key, shouldFetch)
  );

  useEffect(() => {
    if (!shouldFetch || !address) {
      setState(createEmptyState(key, false));
      return;
    }

    const controller = new AbortController();
    let active = true;

    setState(createEmptyState(key, true));

    const loadBalance = async () => {
      try {
        const response = await fetch(
          `${getHorizonUrl(network)}/accounts/${encodeURIComponent(address)}`,
          { signal: controller.signal }
        );

        if (!active) {
          return;
        }

        if (response.status === 404) {
          const zeroBalance = '0';
          setState({
            key,
            balance: zeroBalance,
            spendableBalance: computeSpendableBalance(zeroBalance, asset),
            loading: false,
            error: null,
          });
          return;
        }

        if (!response.ok) {
          throw new Error('Unable to load wallet balance.');
        }

        const data = (await response.json()) as { balances?: HorizonBalance[] };
        if (!active) {
          return;
        }

        const balance = findBalance(data.balances ?? [], asset);
        setState({
          key,
          balance,
          spendableBalance: computeSpendableBalance(balance, asset),
          loading: false,
          error: null,
        });
      } catch (error) {
        if (!active || controller.signal.aborted) {
          return;
        }

        setState({
          key,
          balance: null,
          spendableBalance: null,
          loading: false,
          error:
            error instanceof Error
              ? error
              : new Error('Unable to load wallet balance.'),
        });
      }
    };

    void loadBalance();

    return () => {
      active = false;
      controller.abort();
    };
  }, [address, asset, isConnected, key, network, shouldFetch]);

  if (state.key !== key) {
    return {
      balance: null,
      spendableBalance: null,
      loading: shouldFetch,
      error: null,
    };
  }

  return {
    balance: state.balance,
    spendableBalance: state.spendableBalance,
    loading: state.loading,
    error: state.error,
  };
}
