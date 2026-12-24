export function truncateTxHash(hash: string): string {
  if (!hash) return '';
  if (hash.length <= 12) return hash;
  return hash.slice(0, 8) + "…" + hash.slice(-4);
}

export function formatTradeTimestamp(date: Date | null): string {
  if (!date || Number.isNaN(date.getTime())) return 'Unknown';
  const year = Math.abs(date.getUTCFullYear()) % 10000;
  const pad = (n: number) => n.toString().padStart(2, '0');
  return `${year.toString().padStart(4, '0')}-${pad(date.getUTCMonth() + 1)}-${pad(date.getUTCDate())} ${pad(date.getUTCHours())}:${pad(date.getUTCMinutes())} UTC`;
}

const DECIMAL_PATTERN = /^\d+(?:\.\d+)?$/;

export function formatTradeAmount(amount: string): string {
  const trimmed = amount.trim();
  if (!DECIMAL_PATTERN.test(trimmed)) {
    return '0';
  }

  const [integerPart, fractionalPart = ''] = trimmed.split('.');
  const truncatedFraction = fractionalPart.slice(0, 7).replace(/0+$/, '');
  const normalizedInteger = integerPart.replace(/^0+(?=\d)/, '');

  return truncatedFraction ? `${normalizedInteger}.${truncatedFraction}` : normalizedInteger;
}

export function stellarExplorerUrl(txHash: string): string {
  return `https://stellar.expert/explorer/public/tx/${txHash}`;
}
