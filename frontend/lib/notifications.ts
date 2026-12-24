export type NotificationStatus = 'confirmed' | 'failed' | 'dropped';

/** @deprecated Use NotificationStatus. Kept for existing imports. */
export type TerminalStatus = NotificationStatus;

export interface NotificationParams {
  status: NotificationStatus;
  txHash?: string;
  fromAsset: string;
  fromAmount: string;
  toAsset: string;
  toAmount: string;
  txId: string;
  network?: string;
}

export interface NotificationPreference {
  enabled: boolean;
}

export function buildNotificationTitle(status: NotificationStatus): string {
  switch (status) {
    case 'confirmed':
      return 'Swap Confirmed';
    case 'failed':
      return 'Swap Failed';
    case 'dropped':
      return 'Swap Dropped';
  }
}

export function buildNotificationBody(params: NotificationParams): string {
  const { status, fromAsset, fromAmount, toAsset, toAmount, txHash } = params;

  switch (status) {
    case 'confirmed':
      return `Swapped ${fromAmount} ${fromAsset} → ${toAmount} ${toAsset}\nTx: ${txHash ?? ''}`;
    case 'failed':
      return `Swap of ${fromAmount} ${fromAsset} → ${toAmount} ${toAsset} failed.`;
    case 'dropped':
      return `Swap of ${fromAmount} ${fromAsset} → ${toAmount} ${toAsset} was dropped. You may resubmit.`;
  }
}

export function buildExplorerUrl(txHash: string, network?: string): string {
  const explorerNetwork = network === 'testnet' ? 'testnet' : 'public';
  return `https://stellar.expert/explorer/${explorerNetwork}/tx/${txHash}`;
}

export function isNotificationSupported(): boolean {
  return typeof window !== 'undefined' && 'Notification' in window;
}

export function dispatchTransactionNotification(
  params: NotificationParams,
  preference: NotificationPreference,
): void {
  if (!preference.enabled) return;
  if (!isNotificationSupported()) return;
  if (Notification.permission !== 'granted') return;

  const title = buildNotificationTitle(params.status);
  const body = buildNotificationBody(params);

  const options: NotificationOptions = {
    body,
    tag: params.txId,
    icon: '/icons/icon-192.png',
  };

  if (params.status === 'confirmed' && params.txHash) {
    options.data = { url: buildExplorerUrl(params.txHash, params.network) };
  }

  new Notification(title, options);
}
