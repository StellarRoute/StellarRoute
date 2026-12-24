import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createUnisatAdapter } from './unisat';
import { WalletAdapterError } from '../errors';

type MockUnisat = {
  requestAccounts: ReturnType<typeof vi.fn>;
  getAccounts: ReturnType<typeof vi.fn>;
  getNetwork: ReturnType<typeof vi.fn>;
  getPublicKey?: ReturnType<typeof vi.fn>;
  switchNetwork?: ReturnType<typeof vi.fn>;
  signMessage: ReturnType<typeof vi.fn>;
  signPsbt: ReturnType<typeof vi.fn>;
};

function installUnisat(provider: MockUnisat | null) {
  const win = window as unknown as Record<string, unknown>;
  if (provider) {
    win.unisat = provider;
  } else {
    delete win.unisat;
  }
}

function makeProvider(overrides: Partial<MockUnisat> = {}): MockUnisat {
  return {
    requestAccounts: vi.fn().mockResolvedValue(['bc1qtestaddress']),
    getAccounts: vi.fn().mockResolvedValue(['bc1qtestaddress']),
    getNetwork: vi.fn().mockResolvedValue('livenet'),
    getPublicKey: vi.fn().mockResolvedValue('pubkey-hex'),
    switchNetwork: vi.fn().mockResolvedValue(undefined),
    signMessage: vi.fn().mockResolvedValue('signed-message'),
    signPsbt: vi.fn().mockResolvedValue('signed-psbt-hex'),
    ...overrides,
  };
}

describe('unisat bitcoin adapter', () => {
  beforeEach(() => {
    installUnisat(null);
  });

  afterEach(() => {
    installUnisat(null);
  });

  it('reports missing extension and rejects connect when UniSat is not installed', async () => {
    const adapter = createUnisatAdapter();

    await expect(adapter.detectInstalled()).resolves.toBe(false);

    await expect(adapter.connect('bitcoin:mainnet')).rejects.toMatchObject({
      name: 'WalletAdapterError',
      code: 'not_installed',
      adapterId: 'unisat',
    } satisfies Partial<WalletAdapterError>);
  });

  it('connects and returns a normalized session', async () => {
    const provider = makeProvider();
    installUnisat(provider);
    const adapter = createUnisatAdapter();

    const session = await adapter.connect('bitcoin:mainnet');

    expect(provider.requestAccounts).toHaveBeenCalledTimes(1);
    expect(session).toMatchObject({
      adapterId: 'unisat',
      chainFamily: 'bitcoin',
      account: { address: 'bc1qtestaddress', publicKey: 'pubkey-hex' },
      network: 'bitcoin:mainnet',
      isConnected: true,
    });
  });

  it('surfaces network mismatch and attempts switch when wallet is on the wrong network', async () => {
    const provider = makeProvider({
      // Wallet stays on testnet; app expects mainnet.
      getNetwork: vi.fn().mockResolvedValue('testnet'),
    });
    installUnisat(provider);
    const adapter = createUnisatAdapter();

    const session = await adapter.connect('bitcoin:mainnet');

    // Connect is soft: it returns the actual session but attempted a switch.
    expect(provider.switchNetwork).toHaveBeenCalledWith('livenet');
    expect(session.network).toBe('bitcoin:testnet');

    const network = await adapter.getNetwork('bitcoin:mainnet');
    expect(network.matchesExpected).toBe(false);
    expect(network.network).toBe('bitcoin:testnet');

    const caps = await adapter.checkCapabilities('bitcoin:mainnet');
    const viewNetwork = caps.statuses.find((s) => s.capability === 'view_network');
    const signTx = caps.statuses.find((s) => s.capability === 'sign_transaction');
    expect(viewNetwork).toMatchObject({ allowed: false });
    expect(signTx).toMatchObject({ allowed: false, reason: 'Network mismatch' });
  });

  it('normalizes user rejection errors', async () => {
    const rejection = Object.assign(new Error('User rejected the request'), { code: 4001 });
    const provider = makeProvider({
      requestAccounts: vi.fn().mockRejectedValue(rejection),
    });
    installUnisat(provider);
    const adapter = createUnisatAdapter();

    await expect(adapter.connect('bitcoin:mainnet')).rejects.toMatchObject({
      name: 'WalletAdapterError',
      code: 'user_rejected',
      message: 'User rejected the wallet request',
    } satisfies Partial<WalletAdapterError>);
  });
});
