import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createTronLinkAdapter } from './tronlink';
import type { TronLinkProvider, TronWebLike } from './types';

const TRON_ADDRESS = 'TXYZopYRdj2D9XRtbG411XZZ3kM5VkAeBf';

function mockTronWeb(overrides: Partial<TronWebLike> = {}): TronWebLike {
  return {
    ready: true,
    defaultAddress: { base58: TRON_ADDRESS, hex: '41abc' },
    fullNode: { host: 'https://api.trongrid.io' },
    solidityNode: { host: 'https://api.trongrid.io' },
    trx: {
      sign: vi.fn().mockResolvedValue({ txID: 'signed-tx' }),
      signMessageV2: vi.fn().mockResolvedValue('tron-sig'),
    },
    ...overrides,
  };
}

function mockTronLink(overrides: Partial<TronLinkProvider> = {}): TronLinkProvider {
  return {
    ready: true,
    tronWeb: mockTronWeb(),
    request: vi.fn().mockResolvedValue({ code: 200 }),
    ...overrides,
  };
}

function setProvider(provider?: TronLinkProvider) {
  if (provider) {
    window.tronLink = provider;
    if (provider.tronWeb) {
      window.tronWeb = provider.tronWeb as unknown as Record<string, unknown>;
    } else {
      delete window.tronWeb;
    }
  } else {
    delete window.tronLink;
    delete window.tronWeb;
  }
}

describe('TronLink wallet adapter', () => {
  beforeEach(() => {
    delete window.tronLink;
    delete window.tronWeb;
  });

  afterEach(() => {
    delete window.tronLink;
    delete window.tronWeb;
  });

  it('treats a locked wallet (no exposed account) as not connected', async () => {
    const tronWeb = mockTronWeb({
      defaultAddress: { base58: '', hex: '' },
    });
    const provider = mockTronLink({
      tronWeb,
      request: vi.fn().mockResolvedValue({ code: 200 }),
    });
    setProvider(provider);
    const adapter = createTronLinkAdapter();

    await expect(adapter.detectInstalled()).resolves.toBe(true);
    await expect(adapter.getSession()).resolves.toBeNull();
    await expect(adapter.connect('tron:mainnet')).rejects.toMatchObject({
      code: 'not_connected',
    });
  });

  it('requests accounts and returns a connected session', async () => {
    const request = vi.fn().mockResolvedValue({ code: 200 });
    const provider = mockTronLink({
      request,
      tronWeb: mockTronWeb({
        fullNode: { host: 'https://nile.trongrid.io' },
      }),
    });
    setProvider(provider);
    const adapter = createTronLinkAdapter();

    const session = await adapter.connect('tron:nile');

    expect(request).toHaveBeenCalledWith({ method: 'tron_requestAccounts' });
    expect(session).toMatchObject({
      adapterId: 'tronlink',
      chainFamily: 'tron',
      isConnected: true,
      network: 'tron:nile',
      account: { address: TRON_ADDRESS },
    });
  });

  it('surfaces wrong-network mismatch without blocking connect', async () => {
    const provider = mockTronLink({
      tronWeb: mockTronWeb({
        fullNode: { host: 'https://api.trongrid.io' }, // mainnet
      }),
    });
    setProvider(provider);
    const adapter = createTronLinkAdapter();

    // Soft connect: returns session even if network differs from expected.
    const session = await adapter.connect('tron:nile');
    expect(session.network).toBe('tron:mainnet');

    const network = await adapter.getNetwork('tron:nile');
    expect(network).toMatchObject({
      network: 'tron:mainnet',
      expected: 'tron:nile',
      matchesExpected: false,
    });

    const caps = await adapter.checkCapabilities('tron:nile');
    const signTx = caps.statuses.find((s) => s.capability === 'sign_transaction');
    expect(signTx?.allowed).toBe(false);
  });

  it('maps user rejection from request/sign flows', async () => {
    const rejectErr = Object.assign(new Error('User rejected'), { code: 4001 });

    // Rejection during account request.
    const providerReject = mockTronLink({
      request: vi.fn().mockResolvedValue({ code: 4001, message: 'Rejected' }),
    });
    setProvider(providerReject);
    const adapterReject = createTronLinkAdapter();
    await expect(adapterReject.connect('tron:mainnet')).rejects.toMatchObject({
      code: 'user_rejected',
    });

    // Rejection during signing.
    const provider = mockTronLink({
      tronWeb: mockTronWeb({
        trx: {
          sign: vi.fn().mockRejectedValue(rejectErr),
          signMessageV2: vi.fn().mockRejectedValue(new Error('User denied message signature')),
        },
      }),
    });
    setProvider(provider);
    const adapter = createTronLinkAdapter();
    await adapter.connect('tron:mainnet');

    await expect(
      adapter.signMessage({ kind: 'message', message: 'hello' })
    ).rejects.toMatchObject({ code: 'user_rejected' });

    await expect(
      adapter.signTransaction({ kind: 'tron_transaction', transaction: { raw_data_hex: '00' } })
    ).rejects.toMatchObject({ code: 'user_rejected' });
  });
});
