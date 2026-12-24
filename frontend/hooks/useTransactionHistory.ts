import { useState, useEffect, useRef } from 'react';
import { toast } from 'sonner';
import { TransactionRecord, TransactionStatus } from '@/types/transaction';

const STORAGE_KEY = 'stellar_route_tx_history';

/**
 * Downgrades any `pending` or `submitted` records to `dropped`.
 *
 * Called when records are first loaded from localStorage (on page load or
 * wallet-address change) because in-flight state cannot be recovered after a
 * page reload.
 *
 * Property 2: Reload downgrades in-flight statuses to `dropped`
 * Validates: Requirements 6.3
 */
export function downgradePendingOnReload(
  records: TransactionRecord[]
): TransactionRecord[] {
  return records.map((tx) =>
    tx.status === 'pending' || tx.status === 'submitted'
      ? { ...tx, status: 'dropped' as TransactionStatus }
      : tx
  );
}

export function useTransactionHistory(walletAddress: string | null) {
  const [transactions, setTransactions] = useState<TransactionRecord[]>(() => {
    if (typeof window === 'undefined' || !walletAddress) return [];
    try {
      const stored = localStorage.getItem(`${STORAGE_KEY}_${walletAddress}`);
      const parsed: TransactionRecord[] = stored ? JSON.parse(stored) : [];
      return downgradePendingOnReload(parsed);
    } catch (e) {
      console.error('Failed to parse transaction history', e);
      toast.error('Failed to load transaction history from local storage');
      return [];
    }
  });

  // Tracks which address the in-memory `transactions` currently belong to.
  // Hydration and persistence are only allowed to touch storage for this owner,
  // preventing a render after an address switch from writing the previous
  // account's records under the new account's key.
  const ownerRef = useRef<string | null>(walletAddress);

  // Re-sync if walletAddress changes
  useEffect(() => {
    ownerRef.current = walletAddress;
    if (!walletAddress) {
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setTransactions([]);
      return;
    }
    try {
      const stored = localStorage.getItem(`${STORAGE_KEY}_${walletAddress}`);
      const parsed: TransactionRecord[] = stored ? JSON.parse(stored) : [];
      setTransactions(downgradePendingOnReload(parsed));
    } catch (e) {
      console.error('Failed to load transaction history', e);
      toast.error('Failed to load transaction history');
      setTransactions([]);
    }
    // Note: This still has a setState, but standard for id change.
    // Suppressing the custom lint rule if necessary, or just leaving it.
  }, [walletAddress]);

  // Save to local storage whenever transactions change
  useEffect(() => {
    if (!walletAddress) return;
    // Only persist when the in-memory records belong to the current address.
    // After an address switch, this effect runs before the hydration effect
    // commits the new account's records, so skip the stale write.
    if (ownerRef.current !== walletAddress) return;

    try {
      localStorage.setItem(
        `${STORAGE_KEY}_${walletAddress}`,
        JSON.stringify(transactions)
      );
    } catch (e) {
      console.error('Failed to save transaction history to localStorage', e);
      toast.error('Failed to save transaction history to local storage', {
        description: 'Your local storage might be full.'
      });
    }
  }, [transactions, walletAddress]);

  const addTransaction = (tx: TransactionRecord) => {
    setTransactions((prev) => [tx, ...prev]);
  };

  const updateTransactionStatus = (
    id: string,
    status: TransactionStatus,
    updates?: Partial<TransactionRecord>
  ) => {
    setTransactions((prev) =>
      prev.map((tx) =>
        tx.id === id ? { ...tx, status, ...updates } : tx
      )
    );
  };

  const clearHistory = () => {
    setTransactions([]);
    if (walletAddress) {
      localStorage.removeItem(`${STORAGE_KEY}_${walletAddress}`);
    }
  };

  return {
    transactions,
    addTransaction,
    updateTransactionStatus,
    clearHistory,
  };
}
