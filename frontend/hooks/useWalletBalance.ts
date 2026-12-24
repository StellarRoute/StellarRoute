'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WalletNetwork } from '@/lib/wallet/types';
import { getHorizonUrl } from '@/lib/network-endpoints';
import { XLM_FEE_RESERVE } from '@/lib/stellar-reserves';

interface HorizonBalanceLine {
  balance: string;
  asset_type: string;
  asset_code?: string;
  asset_issuer?: string;
  selling_liabilities?: string;
}

interface HorizonAccountResponse {
  balances?: HorizonBalanceLine[];
}

interface WalletBalanceState {
  /** Total trustline/account balance as reported by Horizon. */
  balance: string | null;
  /** Balance available to spend (excludes selling liabilities and, for native, fee reserve). */
  spendableBalance: string | null;
  loading: boolean;
  error: Error | null;
  refetch: () => void;
}

const REFETCH_DEBOUNCE_MS = 1_500;
const STROOPS_PER_UNIT = 10_000_000n;

function toStroops(value: string): bigint {
  const trimmed = value.trim();
  if (!/^-?\d+(?:\.\d+)?$/.test(trimmed)) return 0n;
  const negative = trimmed.startsWith('-');
  const unsigned = negative ? trimmed.slice(1) : trimmed;
  const [wholePart, fractionPart = ''] = unsigned.split('.');
  const fraction = (fractionPart + '0000000').slice(0, 7);
  const stroops = BigInt(wholePart || '0') * STROOPS_PER_UNIT + BigInt(fraction);
  return negative ? -stroops : stroops;
}

function fromStroops(stroops: bigint): string {
  const sign = stroops < 0n ? '-' : '';
  const abs = stroops < 0n ? -stroops : stroops;
  const whole = abs / STROOPS_PER_UNIT;
  const fraction = (abs % STROOPS_PER_UNIT).toString().padStart(7, '0');
  return `${sign}${whole.toString()}.${fraction}`;
}

function clampToZero(value: bigint): bigint {
  return value < 0n ? 0n : value;
}

function findAssetBalance(
  balances: HorizonBalanceLine[],
  asset: string,
): HorizonBalanceLine | null {
  if (asset === 'native') {
    return balances.find((line) => line.asset_type === 'native') ?? null;
  }

  const [code, issuer] = asset.split(':');
  if (!code || !issuer) return null;

  return (
    balances.find(
      (line) => line.asset_code === code && line.asset_issuer === issuer,
    ) ?? null
  );
}

function formatSpendableNativeBalance(balance: string, sellingLiabilities = '0'): string {
  const spendable = toStroops(balance) - toStroops(sellingLiabilities) - toStroops(String(XLM_FEE_RESERVE));
  return fromStroops(clampToZero(spendable));
}

function formatSpendableIssuedBalance(balance: string, sellingLiabilities = '0'): string {
  const spendable = toStroops(balance) - toStroops(sellingLiabilities);
  return fromStroops(clampToZero(spendable));
}

export function useWalletBalance({
  address,
  asset,
  isConnected,
  network,
}: {
  address: string | null;
  asset: string;
  isConnected: boolean;
  network: WalletNetwork | null;
}): WalletBalanceState {
  // State is tagged with the account/network/asset it was loaded for, so a
  // switch never shows the previous selection's balance, even for one render.
  const key = `${isConnected ? 'connected' : 'disconnected'}|${address ?? ''}|${network ?? ''}|${asset}`;
  const [state, setState] = useState<Omit<WalletBalanceState, 'refetch'> & { key: string }>({
    key,
    balance: null,
    spendableBalance: null,
    loading: false,
    error: null,
  });

  const lastFetchAt = useRef(0);
  const [fetchTick, setFetchTick] = useState(0);

  const refetch = useCallback(() => {
    const now = Date.now();
    if (now - lastFetchAt.current < REFETCH_DEBOUNCE_MS) return;
    setFetchTick((n) => n + 1);
  }, []);

  useEffect(() => {
    if (!isConnected || !address) {
      setState({
        key,
        balance: null,
        spendableBalance: null,
        loading: false,
        error: null,
      });
      return;
    }

    const horizonUrl = getHorizonUrl(network);

    const controller = new AbortController();
    lastFetchAt.current = Date.now();
    setState((previous) =>
      previous.key === key
        ? { ...previous, loading: true, error: null }
        : { key, balance: null, spendableBalance: null, loading: true, error: null },
    );

    fetch(`${horizonUrl}/accounts/${encodeURIComponent(address)}`, {
      signal: controller.signal,
    })
      .then(async (response) => {
        // Unfunded accounts are normal on testnet — treat as zero balance.
        if (response.status === 404) {
          return { balances: [] } as HorizonAccountResponse;
        }
        if (!response.ok) {
          throw new Error('Unable to load wallet balance.');
        }
        return (await response.json()) as HorizonAccountResponse;
      })
      .then((account) => {
        if (controller.signal.aborted) return;
        const line = findAssetBalance(account.balances ?? [], asset);
        const balance = line?.balance ?? '0';
        const sellingLiabilities = line?.selling_liabilities ?? '0';
        setState({
          key,
          balance,
          spendableBalance:
            asset === 'native'
              ? formatSpendableNativeBalance(balance, sellingLiabilities)
              : formatSpendableIssuedBalance(balance, sellingLiabilities),
          loading: false,
          error: null,
        });
      })
      .catch((error: unknown) => {
        if (controller.signal.aborted) return;
        setState({
          key,
          balance: null,
          spendableBalance: null,
          loading: false,
          error: error instanceof Error ? error : new Error(String(error)),
        });
      });

    return () => controller.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- key is derived from these deps
  }, [address, asset, isConnected, network, fetchTick]);

  return useMemo(() => {
    if (state.key !== key) {
      return {
        balance: null,
        spendableBalance: null,
        loading: isConnected && Boolean(address),
        error: null,
        refetch,
      };
    }
    const { key: _key, ...visible } = state;
    return { ...visible, refetch };
  }, [state, key, isConnected, address, refetch]);
}
