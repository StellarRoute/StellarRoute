// frontend/lib/trade-format.ts

export const UNKNOWN_TIMESTAMP_LABEL = 'Unknown';

export function truncateTxHash(hash: string): string {
  if (hash.length <= 12) return hash;
  return hash.slice(0, 8) + '…' + hash.slice(-4);
}

/**
 * Parses an indexed confirmation timestamp into a valid Date, or returns null
 * when the timestamp is missing or malformed (never substituting the current time).
 */
export function parseTradeTimestamp(
  value: string | Date | null | undefined,
): Date | null {
  if (value === null || value === undefined) return null;
  if (value instanceof Date) {
    return Number.isNaN(value.getTime()) ? null : value;
  }
  const trimmed = value.trim();
  if (!trimmed) return null;
  const parsed = new Date(trimmed);
  return Number.isNaN(parsed.getTime()) ? null : parsed;
}

export function formatTradeTimestamp(date: Date | null | undefined): string {
  if (!date || Number.isNaN(date.getTime())) {
    return UNKNOWN_TIMESTAMP_LABEL;
  }
  const year = Math.abs(date.getUTCFullYear()) % 10000;
  const pad = (n: number) => n.toString().padStart(2, '0');
  return `${year.toString().padStart(4, '0')}-${pad(date.getUTCMonth() + 1)}-${pad(date.getUTCDate())} ${pad(date.getUTCHours())}:${pad(date.getUTCMinutes())} UTC`;
}

export function formatTradeTimestampCsv(date: Date | null | undefined): string {
  if (!date || Number.isNaN(date.getTime())) {
    return UNKNOWN_TIMESTAMP_LABEL;
  }
  return date.toISOString();
}

export function formatTradeAmount(amount: string): string {
  const num = parseFloat(amount);
  if (isNaN(num)) return amount;

  // Use Number() to convert to a clean number, then string
  // This effectively handles trailing zeros automatically (e.g., 1.50 -> 1.5)
  // We only return "0" if the number is actually 0.
  return Number(num.toFixed(7)).toString();
}

export function stellarExplorerUrl(txHash: string): string {
  return `https://stellar.expert/explorer/public/tx/${txHash}`;
}
