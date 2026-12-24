import { describe, expect, it } from 'vitest';
import { formatCctpFinalityLabel, formatCctpTraderStatus } from './status-copy';
import type { CctpTransferStatus } from './types';
import type { CctpSagaStage } from '@/hooks/useCctpSaga';

const ALL_STATUSES: CctpTransferStatus[] = [
  'created',
  'burn_prepared',
  'burn_submitted',
  'awaiting_attestation',
  'attestation_ready',
  'mint_prepared',
  'mint_submitted',
  'completed',
  'attestation_failed',
  'mint_failed_retryable',
  'cancelled',
  'provider_killed',
];

describe('CCTP status copy', () => {
  it('maps every transfer status to non-empty copy', () => {
    for (const status of ALL_STATUSES) {
      const label = formatCctpTraderStatus('idle', status);
      expect(label, `status ${status}`).toBeTypeOf('string');
      expect(label.trim().length, `status ${status}`).toBeGreaterThan(0);
    }
  });

  it('maps known statuses to expected user-facing labels', () => {
    expect(formatCctpTraderStatus('idle', 'created')).toBe('Started');
    expect(formatCctpTraderStatus('idle', 'burn_prepared')).toBe('Ready to lock');
    expect(formatCctpTraderStatus('idle', 'burn_submitted')).toBe('Lock submitted');
    expect(formatCctpTraderStatus('idle', 'awaiting_attestation')).toBe('Waiting for confirmation');
    expect(formatCctpTraderStatus('idle', 'attestation_ready')).toBe('Ready to receive');
    expect(formatCctpTraderStatus('idle', 'mint_prepared')).toBe('Ready to receive');
    expect(formatCctpTraderStatus('idle', 'mint_submitted')).toBe('Receive submitted');
    expect(formatCctpTraderStatus('idle', 'completed')).toBe('Complete');
    expect(formatCctpTraderStatus('idle', 'attestation_failed')).toBe('Confirmation failed');
    expect(formatCctpTraderStatus('idle', 'mint_failed_retryable')).toBe('Receive failed — retry');
    expect(formatCctpTraderStatus('idle', 'cancelled')).toBe('Cancelled');
    expect(formatCctpTraderStatus('idle', 'provider_killed')).toBe('Bridge paused');
  });

  it('prefers completion/pending-reconcile stage semantics', () => {
    expect(formatCctpTraderStatus('completed', 'mint_submitted')).toBe('Complete');
    expect(formatCctpTraderStatus('pending_reconcile', 'burn_submitted')).toBe('Transaction pending');
  });

  it('falls back to stage labels when status is missing', () => {
    const cases: Array<[CctpSagaStage, string]> = [
      ['sign_approval', 'Approve USDC spend'],
      ['sign_burn', 'Confirm lock'],
      ['sign_trustline', 'Open USDC trustline'],
      ['sign_mint', 'Confirm receive'],
      ['quoted', 'Quote ready'],
    ];
    for (const [stage, expected] of cases) {
      expect(formatCctpTraderStatus(stage)).toBe(expected);
    }
  });

  it('humanizes unknown stages when no status is provided', () => {
    expect(formatCctpTraderStatus('resume_pending')).toBe('resume pending');
  });
});

describe('formatCctpFinalityLabel', () => {
  it('maps Fast vs Standard labels', () => {
    expect(formatCctpFinalityLabel('fast')).toBe('Faster');
    expect(formatCctpFinalityLabel('standard')).toBe('Standard timing');
  });

  it('returns unknown finality unchanged', () => {
    expect(formatCctpFinalityLabel('instant')).toBe('instant');
  });
});
