import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { StellarRouteApiError } from '@/lib/api/client';
import type { CctpApiClient } from './client';

const { getHorizonUrlMock } = vi.hoisted(() => ({
  getHorizonUrlMock: vi.fn(() => 'https://horizon-testnet.stellar.org'),
}));

vi.mock('@/lib/wallet/submit', () => ({
  getHorizonUrl: getHorizonUrlMock,
}));

import {
  submitBurnWithVerificationRetry,
  waitForHorizonTransaction,
} from './stellar-submit';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('waitForHorizonTransaction', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    getHorizonUrlMock.mockReturnValue('https://horizon-testnet.stellar.org');
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    getHorizonUrlMock.mockClear();
  });

  it('polls past Horizon 404 then resolves on 200', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(new Response('not found', { status: 404 }))
      .mockResolvedValueOnce(jsonResponse({ successful: true }, 200));
    vi.stubGlobal('fetch', fetchMock);

    const promise = waitForHorizonTransaction('0xABCDEF1234', 'testnet', {
      maxAttempts: 5,
    });

    // First attempt: 404 -> sleeps 350ms.
    await vi.advanceTimersByTimeAsync(0);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0][0]).toBe(
      'https://horizon-testnet.stellar.org/transactions/abcdef1234',
    );

    await vi.advanceTimersByTimeAsync(350);
    expect(fetchMock).toHaveBeenCalledTimes(2);

    await expect(promise).resolves.toBeUndefined();
  });

  it('stops polling after maxAttempts when Horizon keeps returning 404 (timeout bound)', async () => {
    const fetchMock = vi.fn().mockResolvedValue(new Response('not found', { status: 404 }));
    vi.stubGlobal('fetch', fetchMock);

    const promise = waitForHorizonTransaction('deadbeef', 'testnet', { maxAttempts: 3 });

    // attempt 0 (404) -> sleep 350ms -> attempt 1 (404) -> sleep 550ms -> attempt 2 (404) -> sleep 750ms -> loop ends.
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(350);
    await vi.advanceTimersByTimeAsync(550);
    await vi.advanceTimersByTimeAsync(750);

    // Exhausted maxAttempts: function returns without throwing (best-effort wait).
    await expect(promise).resolves.toBeUndefined();
    expect(fetchMock).toHaveBeenCalledTimes(3);

    // No extra polls after the bound.
    await vi.advanceTimersByTimeAsync(5_000);
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it('surfaces an on-chain failure when Horizon reports successful: false', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse({ successful: false }, 200));
    vi.stubGlobal('fetch', fetchMock);

    await expect(
      waitForHorizonTransaction('tx-bad', 'testnet', { maxAttempts: 2 }),
    ).rejects.toMatchObject({
      name: 'StellarRouteApiError',
      code: 'validation_error',
      message: 'Stellar transaction failed on-chain.',
    });
  });
});

describe('submitBurnWithVerificationRetry', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    getHorizonUrlMock.mockReturnValue('https://horizon-testnet.stellar.org');
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    getHorizonUrlMock.mockClear();
  });

  it('retries on verification lag (503) then submits successfully', async () => {
    // Horizon lookup succeeds immediately.
    const fetchMock = vi
      .fn()
      .mockResolvedValue(jsonResponse({ successful: true }, 200));
    vi.stubGlobal('fetch', fetchMock);

    const retryable = new StellarRouteApiError(
      503,
      'dependency_unavailable',
      'Indexer lag',
    );
    const submitBurn = vi
      .fn()
      .mockRejectedValueOnce(retryable)
      .mockResolvedValueOnce({ ok: true });
    const client = { submitBurn } as unknown as CctpApiClient;

    const promise = submitBurnWithVerificationRetry(
      client,
      'transfer-1',
      'hash-1',
      { accessToken: 'tok' },
      'testnet',
    );

    // waitForHorizonTransaction resolves on first poll.
    await vi.advanceTimersByTimeAsync(0);
    expect(submitBurn).toHaveBeenCalledTimes(1);

    // First submit failed retryably -> backoff 400ms (base * 2^0).
    await vi.advanceTimersByTimeAsync(400);
    expect(submitBurn).toHaveBeenCalledTimes(2);

    await expect(promise).resolves.toBeUndefined();
    expect(submitBurn).toHaveBeenNthCalledWith(
      1,
      'transfer-1',
      { tx_hash: 'hash-1' },
      { accessToken: 'tok' },
    );
    expect(submitBurn).toHaveBeenNthCalledWith(
      2,
      'transfer-1',
      { tx_hash: 'hash-1' },
      { accessToken: 'tok' },
    );
  });

  it('stops on hard failure without retrying', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValue(jsonResponse({ successful: true }, 200));
    vi.stubGlobal('fetch', fetchMock);

    const hardFailure = new StellarRouteApiError(
      400,
      'validation_error',
      'Bad burn',
    );
    const submitBurn = vi.fn().mockRejectedValue(hardFailure);
    const client = { submitBurn } as unknown as CctpApiClient;

    const promise = submitBurnWithVerificationRetry(
      client,
      'transfer-1',
      'hash-1',
      { accessToken: 'tok' },
      'testnet',
    );
    // Attach rejection handler before flushing timers to avoid unhandled rejection.
    const assertion = expect(promise).rejects.toBe(hardFailure);
    await vi.advanceTimersByTimeAsync(0);

    await assertion;
    expect(submitBurn).toHaveBeenCalledTimes(1);

    // No retry scheduled.
    await vi.advanceTimersByTimeAsync(5_000);
    expect(submitBurn).toHaveBeenCalledTimes(1);
  });
});
