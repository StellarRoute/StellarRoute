'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WalletNetwork } from '@/lib/wallet/types';
import { getHorizonUrl } from '@/lib/network-endpoints';
import { XLM_FEE_RESERVE } from '@/lib/stellar-reserves';

export interface HorizonBalanceLine {
  balance: string;
  asset_type: string;
  asset_code?: string;
  asset_issuer?: string;
  selling_liabilities?: string;
  buying_liabilities?: string;
}

interface HorizonAccountResponse {
  balances?: HorizonBalanceLine[];
}

interface WalletBalanceState {
  balance: string | null;
  spendableBalance: string | null;
  loading: boolean;
  error: Error | null;
  refetch: () => void;
}

const REFETCH_DEBOUNCE_MS = 1_500;
const STROOP_DECIMALS = 7;

/** Parses a non-negative Stellar decimal amount into exact 7-decimal stroops. */
export function parseStroops(raw: string | undefined | null): bigint | null {
  if (raw === undefined || raw === null) return null;
  const trimmed = raw.trim();
  if (!/^\d+(?:\.\d+)?$/.test(trimmed)) return null;
  const [wholePart, fracPart = ''] = trimmed.split('.');
  const paddedFrac = fracPart.slice(0, STROOP_DECIMALS).padEnd(STROOP_DECIMALS, '0');
  return BigInt(wholePart) * 10_000_000n + BigInt(paddedFrac);
}

/** Formats non-negative stroops into a fixed 7-decimal Stellar amount string. */
export function formatStroops(stroops: bigint): string {
  const clamped = stroops > 0n ? stroops : 0n;
  const whole = clamped / 10_000_000n;
  const frac = (clamped % 10_000_000n).toString().padStart(STROOP_DECIMALS, '0');
  return `${whole}.${frac}`;
}

function findAssetLine(
  balances: HorizonBalanceLine[],
  asset: string,
): HorizonBalanceLine | undefined {
  if (asset === 'native') {
    return balances.find((line) => line.asset_type === 'native');
  }

  const [code, issuer] = asset.split(':');
  if (!code || !issuer) return undefined;

  return balances.find(
    (line) => line.asset_code === code && line.asset_issuer === issuer,
  );
}

/**
 * Computes exact spendable balance by subtracting Horizon `selling_liabilities`
 * (and `reserve`, e.g. native XLM fee reserve) in integer stroops, clamped at zero.
 */
export function computeSpendableBalance(
  balance: string,
  sellingLiabilities?: string,
  reserve = 0,
): string {
  const totalStroops = parseStroops(balance);
  if (totalStroops === null) return '0';

  const sellingStroops = parseStroops(sellingLiabilities) ?? 0n;
  const reserveStroops =
    reserve > 0 ? (parseStroops(reserve.toFixed(STROOP_DECIMALS)) ?? 0n) : 0n;

  if (sellingStroops === 0n && reserveStroops === 0n) {
    return balance;
  }

  const remaining = totalStroops - sellingStroops - reserveStroops;
  return formatStroops(remaining > 0n ? remaining : 0n);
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
  const [state, setState] = useState<Omit<WalletBalanceState, 'refetch'>>({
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
    setState((previous) => ({ ...previous, loading: true, error: null }));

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
        const line = findAssetLine(account.balances ?? [], asset);
        const balance = line?.balance ?? '0';
        const spendableBalance = computeSpendableBalance(
          balance,
          line?.selling_liabilities,
          asset === 'native' ? XLM_FEE_RESERVE : 0,
        );
        setState({
          balance,
          spendableBalance,
          loading: false,
          error: null,
        });
      })
      .catch((error: unknown) => {
        if (controller.signal.aborted) return;
        setState({
          balance: null,
          spendableBalance: null,
          loading: false,
          error: error instanceof Error ? error : new Error(String(error)),
        });
      });

    return () => controller.abort();
  }, [address, asset, isConnected, network, fetchTick]);

  return useMemo(() => ({ ...state, refetch }), [state, refetch]);
}
