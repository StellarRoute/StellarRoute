import { buildWalletRoleBindings, type WalletRoleBindings } from './wallet-role-binding';

export const CCTP_SESSION_STORAGE_KEY = 'stellarroute:cctp:v1';
export const CCTP_SESSION_VERSION = 2;
export const CCTP_SESSION_TTL_MS = 30 * 60 * 1000;
export const CCTP_BROADCAST_RECOVERY_TTL_MS = 24 * 60 * 60 * 1000;

export type CctpDirection = 'evm_to_stellar' | 'stellar_to_evm';

export type PendingEvmTxPurpose = 'approve' | 'burn' | 'mint';

export interface PendingEvmTx {
  txHash: string;
  purpose: PendingEvmTxPurpose;
  expiresAt: number;
}

export type BurnPrepareStep =
  | 'idle'
  | 'approval_required'
  | 'approval_pending'
  | 'approval_ready'
  | 'burn_pending'
  | 'burn_broadcast';

export interface CctpSessionRecovery {
  corridorId: string;
  direction: CctpDirection;
  sourceChainId: string;
  destChainId: string;
  amount: string;
  recipient: string;
  walletBindings?: WalletRoleBindings;
  pendingEvmTx?: PendingEvmTx;
  burnPrepareStep?: BurnPrepareStep;
  quoteExpiresAt?: number;
  broadcastAt?: number;
}

export interface CctpSessionRecord {
  version: number;
  transferId: string;
  accessToken: string;
  idempotencyKey: string;
  recovery: CctpSessionRecovery;
  createdAt: number;
  expiresAt: number;
}

export interface BuildCctpSessionRecordInput {
  transferId: string;
  accessToken: string;
  idempotencyKey: string;
  recovery: CctpSessionRecovery;
  now?: number;
  ttlMs?: number;
}

export type LoadCctpSessionResult =
  | { ok: true; record: CctpSessionRecord }
  | { ok: false; reason: 'missing' | 'invalid' | 'expired' };

function isBroadcastTransfer(recovery: CctpSessionRecovery): boolean {
  return (
    recovery.burnPrepareStep === 'burn_broadcast' ||
    recovery.burnPrepareStep === 'burn_pending' ||
    recovery.pendingEvmTx?.purpose === 'burn' ||
    typeof recovery.broadcastAt === 'number'
  );
}

function computeExpiresAt(
  recovery: CctpSessionRecovery,
  now: number,
  ttlMs: number,
): number {
  if (isBroadcastTransfer(recovery)) {
    const broadcastAt = recovery.broadcastAt ?? now;
    return Math.max(now + ttlMs, broadcastAt + CCTP_BROADCAST_RECOVERY_TTL_MS);
  }
  return now + ttlMs;
}

export function buildCctpSessionRecord(
  input: BuildCctpSessionRecordInput,
): CctpSessionRecord {
  const now = input.now ?? Date.now();
  const ttlMs = input.ttlMs ?? CCTP_SESSION_TTL_MS;
  const recovery: CctpSessionRecovery = { ...input.recovery };
  if (isBroadcastTransfer(recovery) && recovery.broadcastAt === undefined) {
    recovery.broadcastAt = now;
  }
  return {
    version: CCTP_SESSION_VERSION,
    transferId: input.transferId,
    accessToken: input.accessToken,
    idempotencyKey: input.idempotencyKey,
    recovery,
    createdAt: now,
    expiresAt: computeExpiresAt(recovery, now, ttlMs),
  };
}

export function saveCctpSession(record: CctpSessionRecord): void {
  if (typeof sessionStorage === 'undefined') return;
  sessionStorage.setItem(CCTP_SESSION_STORAGE_KEY, JSON.stringify(record));
}

export function clearCctpSession(): void {
  if (typeof sessionStorage === 'undefined') return;
  sessionStorage.removeItem(CCTP_SESSION_STORAGE_KEY);
}

export function loadCctpSession(now: number = Date.now()): LoadCctpSessionResult {
  if (typeof sessionStorage === 'undefined') return { ok: false, reason: 'missing' };
  const raw = sessionStorage.getItem(CCTP_SESSION_STORAGE_KEY);
  if (!raw) return { ok: false, reason: 'missing' };
  let parsed: CctpSessionRecord;
  try {
    parsed = JSON.parse(raw) as CctpSessionRecord;
  } catch {
    clearCctpSession();
    return { ok: false, reason: 'invalid' };
  }
  if (!parsed || typeof parsed !== 'object' || !parsed.recovery) {
    clearCctpSession();
    return { ok: false, reason: 'invalid' };
  }
  const effectiveExpiresAt = computeExpiresAt(
    parsed.recovery,
    parsed.createdAt ?? now,
    Math.max(0, (parsed.expiresAt ?? now) - (parsed.createdAt ?? now)),
  );
  if (now >= effectiveExpiresAt) {
    clearCctpSession();
    return { ok: false, reason: 'expired' };
  }
  if (parsed.recovery.pendingEvmTx && parsed.recovery.pendingEvmTx.expiresAt <= now) {
    parsed.recovery.pendingEvmTx = undefined;
  }
  return { ok: true, record: parsed };
}

export function patchCctpSessionRecovery(
  patch: Partial<CctpSessionRecovery>,
  now: number = Date.now(),
): CctpSessionRecord | null {
  const loaded = loadCctpSession(now);
  if (!loaded.ok) return null;
  const record = loaded.record;
  const nextRecovery: CctpSessionRecovery = { ...record.recovery, ...patch };
  if (isBroadcastTransfer(nextRecovery) && nextRecovery.broadcastAt === undefined) {
    nextRecovery.broadcastAt = now;
  }
  record.recovery = nextRecovery;
  record.expiresAt = computeExpiresAt(
    nextRecovery,
    record.createdAt ?? now,
    Math.max(0, record.expiresAt - (record.createdAt ?? now)),
  );
  saveCctpSession(record);
  return record;
}

export function setPendingEvmTx(
  tx: PendingEvmTx,
  now: number = Date.now(),
): CctpSessionRecord | null {
  return patchCctpSessionRecovery({ pendingEvmTx: tx }, now);
}

export function sessionRequiresBindingRecovery(record: CctpSessionRecord): boolean {
  return record.version < CCTP_SESSION_VERSION || !record.recovery.walletBindings;
}

export function ensureWalletBindings(
  record: CctpSessionRecord,
  input: Parameters<typeof buildWalletRoleBindings>[0],
): CctpSessionRecord {
  const bindings = buildWalletRoleBindings(input);
  if (bindings) {
    record.recovery.walletBindings = bindings;
    record.version = CCTP_SESSION_VERSION;
  }
  return record;
}
