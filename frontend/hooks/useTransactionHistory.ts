import { useCallback, useEffect, useState } from 'react';
import { useWallet } from '../context/WalletContext';
import { useNetwork } from '../context/NetworkContext';
import type { TransactionRecord } from '../types/transaction';

const LEGACY_HISTORY_PREFIX = 'stellarroute:history:';
const HISTORY_PREFIX = 'stellarroute:history:v2:';

/**
 * Build the storage key for a given network and account.
 *
 * Legacy entries (written before network scoping) used only the wallet
 * address. They are treated as belonging to the current network and are
 * migrated once on first read, then removed from the legacy key.
 */
export function getHistoryKey(network: string, address: string): string {
  return `${HISTORY_PREFIX}${network}:${address}`;
}

export function getLegacyHistoryKey(address: string): string {
  return `${LEGACY_HISTORY_PREFIX}${address}`;
}

function readHistory(network: string, address: string): TransactionRecord[] {
  if (typeof window === 'undefined' || !address) return [];

  const key = getHistoryKey(network, address);
  const legacyKey = getLegacyHistoryKey(address);

  try {
    const scoped = window.localStorage.getItem(key);
    if (scoped) {
      return JSON.parse(scoped) as TransactionRecord[];
    }

    // Migrate legacy entries (no network marker) to the current network once.
    const legacy = window.localStorage.getItem(legacyKey);
    if (legacy) {
      const parsed = JSON.parse(legacy) as TransactionRecord[];
      window.localStorage.setItem(key, JSON.stringify(parsed));
      window.localStorage.removeItem(legacyKey);
      return parsed;
    }
  } catch {
    // Ignore malformed storage entries.
  }

  return [];
}

function writeHistory(network: string, address: string, records: TransactionRecord[]): void {
  if (typeof window === 'undefined' || !address) return;
  try {
    window.localStorage.setItem(getHistoryKey(network, address), JSON.stringify(records));
  } catch {
    // Ignore storage write failures (e.g. quota exceeded).
  }
}

export function useTransactionHistory() {
  const { address } = useWallet();
  const { network } = useNetwork();
  const [history, setHistory] = useState<TransactionRecord[]>([]);

  useEffect(() => {
    setHistory(readHistory(network, address));
  }, [network, address]);

  const addTransaction = useCallback(
    (record: TransactionRecord) => {
      setHistory((prev) => {
        const next = [record, ...prev];
        writeHistory(network, address, next);
        return next;
      });
    },
    [network, address],
  );

  const clearHistory = useCallback(() => {
    setHistory([]);
    writeHistory(network, address, []);
  }, [network, address]);

  return { history, addTransaction, clearHistory };
}
