export function truncateTxHash(hash: string): string {
  if (!hash) return '';
  if (hash.length <= 12) return hash;
  return hash.slice(0, 8) + "…" + hash.slice(-4);
}

export function formatTradeTimestamp(date: Date): string {
  const year = date.getUTCFullYear();
  const month = String(date.getUTCMonth() + 1).padStart(2, '0');
  const day = String(date.getUTCDate()).padStart(2, '0');
  const hours = String(date.getUTCHours()).padStart(2, '0');
  const minutes = String(date.getUTCMinutes()).padStart(2, '0');
  return `${year}-${month}-${day} ${hours}:${minutes} UTC`;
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
