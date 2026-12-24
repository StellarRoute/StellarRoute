/**
 * Card Cross-Chain Top-Up Proof of Deposit Receipt (CARD-51).
 *
 * Consolidates EVM source burn and Stellar destination mint metadata
 * into a single verifiable receipt for audits and troubleshooting.
 */

export interface DepositSagaState {
  sourceChain?: string;
  sourceChainId?: string;
  source_chain_id?: string;
  burnTxHash?: string;
  sourceTxHash?: string;
  source_tx_hash?: string;
  mintTxHash?: string;
  destTxHash?: string;
  destinationTxHash?: string;
  destination_tx_hash?: string;
  amount?: string | number;
  usdcAmount?: string | number;
  source_amount?: string | number;
  destination_amount?: string | number;
  timestamp?: number | string;
  createdAt?: number | string;
  recipient?: string;
  status?: string;
  quote?: {
    source_amount?: string;
    destination_amount?: string;
    source_chain_id?: string;
    destination_chain_id?: string;
    direction?: string;
    transfer_id?: string;
  } | null;
  transferStatus?: {
    source_tx_hash?: string;
    destination_tx_hash?: string;
    status?: string;
    transfer_id?: string;
    support_reference_id?: string;
    direction?: string;
  } | null;
  session?: {
    createdAt?: number;
    recovery?: {
      sourceChainId?: string;
      destChainId?: string;
      amount?: string;
      recipient?: string;
    };
  } | null;
}

export interface DepositReceipt {
  sourceChain: string;
  sourceNetworkBadge: string;
  burnTxHash: string;
  mintTxHash: string;
  amount: string;
  usdcAmount: string;
  timestamp: string;
  timestampFormatted: string;
  timestampMs: number;
  recipient?: string;
  status: string;
  sourceExplorerUrl: string;
  destinationExplorerUrl: string;
  markdownSummary: string;
  textSummary: string;
}

export interface FormatDepositReceiptParams {
  sagaState?: DepositSagaState | null;
}

/**
 * Canonical chain metadata keyed by numeric EVM chain id.
 * Explorer hosts are only ever derived from this table so an unknown
 * network can never inherit another chain's explorer.
 */
interface CanonicalChain {
  label: string;
  explorerBaseUrl: string;
}

const CANONICAL_CHAINS: Record<string, CanonicalChain> = {
  '1': { label: 'Ethereum Mainnet', explorerBaseUrl: 'https://etherscan.io' },
  '11155111': { label: 'Ethereum Sepolia', explorerBaseUrl: 'https://sepolia.etherscan.io' },
  '8453': { label: 'Base Mainnet', explorerBaseUrl: 'https://basescan.org' },
  '84532': { label: 'Base Sepolia', explorerBaseUrl: 'https://sepolia.basescan.org' },
  '42161': { label: 'Arbitrum One', explorerBaseUrl: 'https://arbiscan.io' },
  '421614': { label: 'Arbitrum Sepolia', explorerBaseUrl: 'https://sepolia.arbiscan.io' },
  '10': { label: 'Optimism Mainnet', explorerBaseUrl: 'https://optimistic.etherscan.io' },
  '11155420': { label: 'Optimism Sepolia', explorerBaseUrl: 'https://sepolia-optimism.etherscan.io' },
  '137': { label: 'Polygon Mainnet', explorerBaseUrl: 'https://polygonscan.com' },
  '80002': { label: 'Polygon Amoy', explorerBaseUrl: 'https://amoy.polygonscan.com' },
};

const STELLAR_TESTNET: CanonicalChain = {
  label: 'Stellar Testnet',
  explorerBaseUrl: 'https://stellar.expert/explorer/testnet',
};

/**
 * Extracts a canonical numeric chain id from a raw chain identifier.
 * Accepts plain ids ("84532"), CAIP-2 ids ("eip155:84532"), and
 * named identifiers ("base-sepolia", "arbitrum-sepolia").
 */
function resolveCanonicalChainId(raw?: string): string | null {
  if (!raw) return null;
  const lower = raw.trim().toLowerCase();
  if (!lower) return null;

  // CAIP-2 form: eip155:<chainId>
  const caipMatch = lower.match(/^eip155:(\d+)$/);
  if (caipMatch) return caipMatch[1];

  // Plain numeric chain id
  if (/^\d+$/.test(lower)) return lower;

  // Named identifiers mapped to canonical ids
  if (lower.includes('arbitrum')) {
    return lower.includes('mainnet') || lower === 'arbitrum' ? '42161' : '421614';
  }
  if (lower.includes('base')) {
    return lower.includes('mainnet') || lower === 'base' ? '8453' : '84532';
  }
  if (lower.includes('optimism')) {
    return lower.includes('mainnet') || lower === 'optimism' ? '10' : '11155420';
  }
  if (lower.includes('polygon')) {
    return lower.includes('mainnet') || lower === 'polygon' ? '137' : '80002';
  }
  if (lower.includes('sepolia') || lower === 'ethereum' || lower === 'eth') {
    return lower.includes('mainnet') ? '1' : '11155111';
  }

  return null;
}

/**
 * Resolves a human-readable network label from chain id or network identifier.
 */
export function resolveChainLabel(chainIdOrName?: string): string {
  if (!chainIdOrName) return 'Ethereum Sepolia';
  const lower = chainIdOrName.trim().toLowerCase();
  if (lower.includes('stellar')) return STELLAR_TESTNET.label;

  const chainId = resolveCanonicalChainId(chainIdOrName);
  if (chainId && CANONICAL_CHAINS[chainId]) {
    return CANONICAL_CHAINS[chainId].label;
  }

  return chainIdOrName;
}

/**
 * Generates the block explorer URL for a given transaction hash.
 */
export function getExplorerUrl(
  hash: string,
  chainOrNetwork?: string,
  leg: 'source' | 'dest' = 'source',
): string {
  if (!hash) return '';
  const encoded = encodeURIComponent(hash);

  if (leg === 'dest') {
    // Destination for card top-up is Stellar Testnet USDC
    return `${STELLAR_TESTNET.explorerBaseUrl}/tx/${encoded}`;
  }

  const lower = (chainOrNetwork || '').trim().toLowerCase();
  if (lower.includes('stellar')) {
    return `${STELLAR_TESTNET.explorerBaseUrl}/tx/${encoded}`;
  }

  const chainId = resolveCanonicalChainId(chainOrNetwork);
  const chain = chainId ? CANONICAL_CHAINS[chainId] : undefined;
  if (chain) {
    return `${chain.explorerBaseUrl}/tx/${encoded}`;
  }

  // Unknown network: never assign another chain's explorer.
  return '';
}

/**
 * Formats a clean Markdown receipt for clipboard export.
 */
export function generateReceiptMarkdown(data: {
  amount: string;
  sourceChain: string;
  timestamp: string;
  burnTxHash: string;
  mintTxHash: string;
  sourceExplorerUrl: string;
  destinationExplorerUrl: string;
  status: string;
  recipient?: string;
}): string {
  const shortBurn = data.burnTxHash ? shortenHash(data.burnTxHash) : 'N/A';
  const shortMint = data.mintTxHash ? shortenHash(data.mintTxHash) : 'N/A';

  const burnLink = data.burnTxHash && data.sourceExplorerUrl
    ? `[${shortBurn}](${data.sourceExplorerUrl}) (\`${data.burnTxHash}\`)`
    : `\`${data.burnTxHash || 'N/A'}\``;

  const mintLink = data.mintTxHash && data.destinationExplorerUrl
    ? `[${shortMint}](${data.destinationExplorerUrl}) (\`${data.mintTxHash}\`)`
    : `\`${data.mintTxHash || 'N/A'}\``;

  const lines = [
    '# Cross-Chain Top-Up Proof of Deposit',
    '',
    `- **Status**: ${data.status}`,
    `- **Bridged Amount**: ${data.amount} USDC`,
    `- **Source Network**: ${data.sourceChain}`,
    `- **Destination Network**: Stellar Testnet`,
    `- **Deposit Timestamp**: ${data.timestamp}`,
    `- **Source EVM Burn Tx**: ${burnLink}`,
    `- **Destination Stellar Mint Tx**: ${mintLink}`,
  ];

  if (data.recipient) {
    lines.push(`- **Recipient Address**: \`${data.recipient}\``);
  }

  return lines.join('\n');
}

/**
 * Formats a plain text receipt summary.
 */
export function generateReceiptText(data: {
  amount: string;
  sourceChain: string;
  timestamp: string;
  burnTxHash: string;
  mintTxHash: string;
  sourceExplorerUrl: string;
  destinationExplorerUrl: string;
  status: string;
  recipient?: string;
}): string {
  const lines = [
    '=== Cross-Chain Top-Up Proof of Deposit ===',
    `Status: ${data.status}`,
    `Bridged Amount: ${data.amount} USDC`,
    `Source Network: ${data.sourceChain}`,
    `Destination Network: Stellar Testnet`,
    `Deposit Timestamp: ${data.timestamp}`,
    `Source EVM Burn Tx: ${data.burnTxHash || 'N/A'}`,
    `Destination Stellar Mint Tx: ${data.mintTxHash || 'N/A'}`,
    `Source Explorer: ${data.sourceExplorerUrl || 'N/A'}`,
    `Destination Explorer: ${data.destinationExplorerUrl || 'N/A'}`,
  ];

  if (data.recipient) {
    lines.push(`Recipient Address: ${data.recipient}`);
  }

  return lines.join('\n');
}

/**
 * Aggregates deposit metadata from a cross-chain saga state into a unified receipt.
 */
export function formatDepositReceipt(
  params: FormatDepositReceiptParams = {},
): DepositReceipt {
  const state = params.sagaState ?? {};

  const sourceChainRaw =
    state.sourceChain ??
    state.sourceChainId ??
    state.source_chain_id ??
    state.quote?.source_chain_id ??
    state.session?.recovery?.sourceChainId ??
    'ethereum-sepolia';

  const sourceChain = resolveChainLabel(sourceChainRaw);
  const sourceNetworkBadge = sourceChain;

  const burnTxHash =
    state.burnTxHash ??
    state.sourceTxHash ??
    state.source_tx_hash ??
    state.transferStatus?.source_tx_hash ??
    '';

  const mintTxHash =
    state.mintTxHash ??
    state.destinationTxHash ??
    state.destTxHash ??
    state.destination_tx_hash ??
    state.transferStatus?.destination_tx_hash ??
    '';

  const rawAmount =
    state.amount ??
    state.usdcAmount ??
    state.destination_amount ??
    state.source_amount ??
    state.quote?.destination_amount ??
    state.quote?.source_amount ??
    state.session?.recovery?.amount ??
    '0.00';

  const amount = String(rawAmount).trim() || '0.00';
  const usdcAmount = amount.endsWith('USDC') ? amount : `${amount} USDC`;

  const rawTs =
    state.timestamp ??
    state.createdAt ??
    state.session?.createdAt;

  let timestampMs: number;
  if (typeof rawTs === 'number') {
    timestampMs = rawTs < 10000000000 ? rawTs * 1000 : rawTs;
  } else if (typeof rawTs === 'string' && rawTs.trim()) {
    const parsed = Date.parse(rawTs);
    timestampMs = Number.isNaN(parsed) ? Date.now() : parsed;
  } else {
    timestampMs = Date.now();
  }

  const timestamp = new Date(timestampMs).toISOString();
  const timestampFormatted = new Date(timestampMs).toLocaleString();

  const sourceExplorerUrl = getExplorerUrl(burnTxHash, sourceChainRaw, 'source');
  const destinationExplorerUrl = getExplorerUrl(mintTxHash, 'stellar-testnet', 'dest');

  const status = state.status ?? state.transferStatus?.status ?? 'completed';

  const markdownSummary = generateReceiptMarkdown({
    amount,
    sourceChain,
    timestamp,
    burnTxHash,
    mintTxHash,
    sourceExplorerUrl,
    destinationExplorerUrl,
    status,
    recipient: state.recipient,
  });

  const textSummary = generateReceiptText({
    amount,
    sourceChain,
    timestamp,
    burnTxHash,
    mintTxHash,
    sourceExplorerUrl,
    destinationExplorerUrl,
    status,
    recipient: state.recipient,
  });

  return {
    sourceChain,
    sourceNetworkBadge,
    burnTxHash,
    mintTxHash,
    amount,
    usdcAmount,
    timestamp,
    timestampFormatted,
    timestampMs,
    recipient: state.recipient,
    status,
    sourceExplorerUrl,
    destinationExplorerUrl,
    markdownSummary,
    textSummary,
  };
}

/**
 * Shortens a blockchain transaction hash or public key for clean display.
 */
export function shortenHash(
  value: string,
  head = 10,
  tail = 8,
): string {
  if (!value) return '';
  if (value.length <= head + tail + 1) return value;
  return `${value.slice(0, head)}…${value.slice(-tail)}`;
}

/**
 * Shortens an account or contract address for clean display.
 */
export function shortenAddress(value: string): string {
  if (!value) return '';
  if (value.startsWith('0x') && value.length >= 12) {
    return `${value.slice(0, 8)}…${value.slice(-6)}`;
  }
  if (value.length > 18) {
    return `${value.slice(0, 6)}…${value.slice(-6)}`;
  }
  return value;
}

