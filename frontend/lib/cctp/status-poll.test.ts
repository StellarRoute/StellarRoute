import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { startCctpStatusPoll } from './status-poll';
import type { CctpApiClient } from './client';
import type { CctpTransferStatusResponse } from './types';

function makeStatus(
  overrides: Partial<CctpTransferStatusResponse> = {},
): CctpTransferStatusResponse {
  return {
    transfer_id: 'tr-1',
    corridor_id: 'stellar-usdc-sepolia-usdc',
    provider: 'circle-cctp',
    direction: 'stellar_to_evm',
    status: 'awaiting_attestation',
    retryable: false,
    ...overrides,
  };
}

function makeClient(getTransfer: CctpApiClient['getTransfer']): CctpApiClient {
  return { getTransfer } as unknown as CctpApiClient;
}

describe('startCctpStatusPoll', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(Math, 'random').mockReturnValue(0);
    // Ensure poll is not gated by visibility/offline guards in jsdom.
    Object.defineProperty(document, 'visibilityState', {
      value: 'visible',
      configurable: true,
    });
    Object.defineProperty(navigator, 'onLine', {
      value: true,
      configurable: true,
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('stops on terminal status and reports terminal callback', async () => {
    const completed = makeStatus({
      status: 'completed',
      destination_tx_hash: '0xabc',
    });
    const getTransfer = vi.fn().mockResolvedValue(completed);
    const onUpdate = vi.fn();
    const onTerminal = vi.fn();
    const onError = vi.fn();

    startCctpStatusPoll({
      client: makeClient(getTransfer),
      transferId: 'tr-1',
      accessToken: 'tok',
      callbacks: { onUpdate, onTerminal, onError },
    });

    await vi.advanceTimersByTimeAsync(0);

    expect(getTransfer).toHaveBeenCalledTimes(1);
    expect(getTransfer).toHaveBeenCalledWith('tr-1', {
      accessToken: 'tok',
      signal: expect.any(AbortSignal),
    });
    expect(onUpdate).toHaveBeenCalledTimes(1);
    expect(onUpdate).toHaveBeenCalledWith(completed);
    expect(onTerminal).toHaveBeenCalledTimes(1);
    expect(onTerminal).toHaveBeenCalledWith(completed);
    expect(onError).not.toHaveBeenCalled();

    // No further polls after terminal.
    await vi.advanceTimersByTimeAsync(60_000);
    expect(getTransfer).toHaveBeenCalledTimes(1);
  });

  it('stops on cancel and does not invoke callbacks after stop', async () => {
    const pending = makeStatus({ status: 'awaiting_attestation' });
    const getTransfer = vi
      .fn()
      .mockResolvedValueOnce(pending)
      .mockImplementationOnce(
        (_id: string, opts?: { signal?: AbortSignal }) =>
          new Promise<CctpTransferStatusResponse>((_resolve, reject) => {
            opts?.signal?.addEventListener('abort', () =>
              reject(new DOMException('Aborted', 'AbortError')),
            );
          }),
      );
    const onUpdate = vi.fn();
    const onTerminal = vi.fn();
    const onError = vi.fn();

    const handle = startCctpStatusPoll({
      client: makeClient(getTransfer),
      transferId: 'tr-1',
      accessToken: 'tok',
      callbacks: { onUpdate, onTerminal, onError },
    });

    // First tick resolves as pollable -> schedules next.
    await vi.advanceTimersByTimeAsync(0);
    expect(getTransfer).toHaveBeenCalledTimes(1);
    expect(onUpdate).toHaveBeenCalledTimes(1);

    // Advance to trigger the scheduled follow-up poll (in-flight).
    await vi.advanceTimersByTimeAsync(1_500);
    expect(getTransfer).toHaveBeenCalledTimes(2);

    // Cancel while the second request is in flight.
    handle.stop();
    await vi.advanceTimersByTimeAsync(0);

    // Aborted in-flight request must not surface as an error or terminal.
    expect(onTerminal).not.toHaveBeenCalled();
    expect(onError).not.toHaveBeenCalled();
    expect(onUpdate).toHaveBeenCalledTimes(1);

    // No further scheduling after stop.
    await vi.advanceTimersByTimeAsync(60_000);
    expect(getTransfer).toHaveBeenCalledTimes(2);
  });

  it('tolerates message: null PENDING responses and keeps polling', async () => {
    // Iris pending_confirmations can surface message: null / attestation PENDING;
    // the client surfaces a pollable transfer status. The poller must not choke.
    const pendingNullMessage = makeStatus({
      status: 'awaiting_attestation',
      // No message field in the typed response; error/details absent is the
      // real-world "null message" case the UI must survive.
      error: undefined,
    });
    const completed = makeStatus({ status: 'completed' });
    const getTransfer = vi
      .fn()
      .mockResolvedValueOnce(pendingNullMessage)
      .mockResolvedValueOnce(completed);
    const onUpdate = vi.fn();
    const onTerminal = vi.fn();
    const onError = vi.fn();

    startCctpStatusPoll({
      client: makeClient(getTransfer),
      transferId: 'tr-1',
      accessToken: 'tok',
      callbacks: { onUpdate, onTerminal, onError },
    });

    await vi.advanceTimersByTimeAsync(0);
    expect(onUpdate).toHaveBeenCalledTimes(1);
    expect(onUpdate.mock.calls[0][0].status).toBe('awaiting_attestation');
    expect(onTerminal).not.toHaveBeenCalled();

    // Next scheduled poll (backoff base 1500ms, random 0).
    await vi.advanceTimersByTimeAsync(1_500);
    expect(getTransfer).toHaveBeenCalledTimes(2);
    expect(onUpdate).toHaveBeenCalledTimes(2);
    expect(onTerminal).toHaveBeenCalledTimes(1);
    expect(onTerminal.mock.calls[0][0].status).toBe('completed');
    expect(onError).not.toHaveBeenCalled();
  });

  it('retries on network error and reports the error callback', async () => {
    const networkErr = new Error('network down');
    const completed = makeStatus({ status: 'completed' });
    const getTransfer = vi
      .fn()
      .mockRejectedValueOnce(networkErr)
      .mockResolvedValueOnce(completed);
    const onUpdate = vi.fn();
    const onTerminal = vi.fn();
    const onError = vi.fn();

    startCctpStatusPoll({
      client: makeClient(getTransfer),
      transferId: 'tr-1',
      accessToken: 'tok',
      callbacks: { onUpdate, onTerminal, onError },
    });

    // First tick rejects.
    await vi.advanceTimersByTimeAsync(0);
    expect(getTransfer).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledWith(networkErr);
    expect(onUpdate).not.toHaveBeenCalled();
    expect(onTerminal).not.toHaveBeenCalled();

    // Retry after backoff (attempt became 1 after first schedule) => 1500ms.
    await vi.advanceTimersByTimeAsync(1_500);
    expect(getTransfer).toHaveBeenCalledTimes(2);
    expect(onUpdate).toHaveBeenCalledTimes(1);
    expect(onTerminal).toHaveBeenCalledTimes(1);
  });
});
