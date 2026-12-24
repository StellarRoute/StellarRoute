import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createOkxBitcoinAdapter } from './okx';
import type { OkxBitcoinProvider } from './types';

const BTC_ADDRESS = 'bc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh';
const BTC_ADDRESS_2 = 'tb1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqmql8k8';

function mockOkx(overrides: Partial<OkxBitcoinProvider> = {}): OkxBitcoinProvider {
  return {
    connect: vi.fn().mockResolvedValue({ address: BTC_ADDRESS, publicKey: 'okx-pub' }),
    getAccounts: vi.fn().mockResolvedValue([BTC_ADDRESS]),
    getNetwork: vi.fn().mockResolvedValue('livenet'),
    switchNetwork: vi.fn().mockResolvedValue(undefined),
    getPublicKey: vi.fn().mockResolvedValue('okx-pub'),
    signMessage: vi.fn().mockResolvedValue('okx-sig'),
    signPsbt: vi.fn().mockResolvedValue('okx-signed-psbt'),
    on: vi.fn(),
    off: vi.fn(),
    ...overrides,
  };
}

function setProvider(provider?: OkxBitcoinProvider) {
  if (provider) {
    window.okxwallet = { bitcoin: provider };
  } else {
    delete window.okxwallet;
  }
}

describe('OKX Bitcoin wallet adapter', () => {
  beforeEach(() => {
    delete window.okxwallet;
  });

  afterEach(() => {
    delete window.okxwallet;
  });

  it('reports not installed and rejects connect when provider is missing', async () => {
    setProvider(undefined);
    const adapter = createOkxBitcoinAdapter();

    await expect(adapter.detectInstalled()).resolves.toBe(false);

    await expect(adapter.connect('bitcoin:mainnet')).rejects.toMatchObject({
      code: 'not_installed',
      message: expect.stringContaining('not installed'),
    });
  });

  it('connects and returns a session with address/network', async () => {
    const provider = mockOkx({
      connect: vi.fn().mockResolvedValue({ address: BTC_ADDRESS, publicKey: 'okx-pub' }),
      getNetwork: vi.fn().mockResolvedValue('testnet'),
    });
    setProvider(provider);
    const adapter = createOkxBitcoinAdapter();

    await expect(adapter.detectInstalled()).resolves.toBe(true);

    const session = await adapter.connect('bitcoin:testnet');

    expect(session).toMatchObject({
      adapterId: 'okx-bitcoin',
      chainFamily: 'bitcoin',
      isConnected: true,
      network: 'bitcoin:testnet',
      account: { address: BTC_ADDRESS, publicKey: 'okx-pub' },
    });
    expect(provider.connect).toHaveBeenCalled();

    const caps = await adapter.checkCapabilities('bitcoin:testnet');
    const signTx = caps.statuses.find((s) => s.capability === 'sign_transaction');
    expect(signTx?.allowed).toBe(true);
  });

  it('maps sign rejection to user_rejected', async () => {
    const provider = mockOkx({
      getNetwork: vi.fn().mockResolvedValue('livenet'),
      signMessage: vi
        .fn()
        .mockRejectedValue(Object.assign(new Error('User rejected the request'), { code: 4001 })),
      signPsbt: vi
        .fn()
        .mockRejectedValue(new Error('User canceled signature')),
    });
    setProvider(provider);
    const adapter = createOkxBitcoinAdapter();
    await adapter.connect('bitcoin:mainnet');

    await expect(
      adapter.signMessage({ kind: 'message', message: 'hello' })
    ).rejects.toMatchObject({ code: 'user_rejected' });

    await expect(
      adapter.signTransaction({ kind: 'bitcoin_psbt', psbt: '00', format: 'hex' })
    ).rejects.toMatchObject({ code: 'user_rejected' });
  });

  it('reflects account changes and clears session when accounts are removed', async () => {
    const provider = mockOkx({
      getAccounts: vi.fn().mockResolvedValue([BTC_ADDRESS]),
      getNetwork: vi.fn().mockResolvedValue('livenet'),
    });
    setProvider(provider);
    const adapter = createOkxBitcoinAdapter();

    const session = await adapter.connect('bitcoin:mainnet');
    expect(session.account.address).toBe(BTC_ADDRESS);

    // Simulate the wallet switching to a different account.
    (provider.getAccounts as ReturnType<typeof vi.fn>).mockResolvedValue([BTC_ADDRESS_2]);
    await expect(adapter.getSession()).resolves.toMatchObject({
      account: { address: BTC_ADDRESS_2 },
      isConnected: true,
      network: 'bitcoin:mainnet',
    });

    // Simulate lock/disconnect (no accounts exposed).
    (provider.getAccounts as ReturnType<typeof vi.fn>).mockResolvedValue([]);
    await expect(adapter.getSession()).resolves.toBeNull();
  });
});
