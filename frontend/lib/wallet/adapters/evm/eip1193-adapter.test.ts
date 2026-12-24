import { afterEach, describe, expect, it, vi } from 'vitest';

import { createEip1193ChainAdapter } from './eip1193-adapter';
import { WalletAdapterError } from '../errors';
import type { Eip1193Provider } from './provider';

type RequestArgs = { method: string; params?: unknown[] | Record<string, unknown> };

type MockProvider = Eip1193Provider & {
  request: ReturnType<typeof vi.fn>;
  emit: (event: string, ...args: unknown[]) => void;
  listeners: Record<string, Array<(...args: unknown[]) => void>>;
};

function makeProvider(overrides: Partial<Record<string, unknown>> = {}): MockProvider {
  const listeners: Record<string, Array<(...args: unknown[]) => void>> = {};
  let chainId = (overrides.chainId as string) ?? '0xaa36a7'; // sepolia
  let accounts = (overrides.accounts as string[]) ?? ['0xabc'];

  const request = vi.fn(async ({ method, params }: RequestArgs) => {
    switch (method) {
      case 'eth_requestAccounts':
        return accounts;
      case 'eth_accounts':
        return accounts;
      case 'eth_chainId':
        return chainId;
      case 'personal_sign':
        return '0xsigned';
      case 'wallet_switchEthereumChain': {
        const next = (params as Array<{ chainId: string }>)?.[0]?.chainId;
        if (overrides.switchError) {
          throw overrides.switchError;
        }
        if (next) chainId = next;
        return null;
      }
      case 'wallet_addEthereumChain': {
        if (overrides.addChainError) {
          throw overrides.addChainError;
        }
        // After add, simulate wallet now on the requested chain.
        const next = (params as Array<{ chainId: string }>)?.[0]?.chainId;
        if (next) chainId = next;
        return null;
      }
      default:
        return null;
    }
  });

  return {
    request,
    on: vi.fn((event: string, listener: (...args: unknown[]) => void) => {
      listeners[event] = listeners[event] ?? [];
      listeners[event].push(listener);
    }),
    removeListener: vi.fn((event: string, listener: (...args: unknown[]) => void) => {
      listeners[event] = (listeners[event] ?? []).filter((l) => l !== listener);
    }),
    listeners,
    emit(event: string, ...args: unknown[]) {
      for (const listener of listeners[event] ?? []) listener(...args);
      // Simulate real provider state changes on common events.
      if (event === 'accountsChanged') {
        accounts = (args[0] as string[]) ?? [];
      }
      if (event === 'chainChanged') {
        chainId = String(args[0]);
      }
    },
  };
}

function makeAdapter(provider: MockProvider | null) {
  return createEip1193ChainAdapter({
    id: 'evm-test',
    label: 'Test EVM',
    notInstalledMessage: 'No EVM wallet',
    notInstalledResolution: 'Install one',
    detectInstalled: async () => provider !== null,
    getProvider: () => provider,
    acquireProvider: async () => {
      if (!provider) {
        throw new WalletAdapterError('No EVM wallet', 'not_installed', 'evm-test');
      }
      return provider;
    },
  });
}

describe('createEip1193ChainAdapter', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('reflects accountsChanged/chainChanged by reading current provider state', async () => {
    const provider = makeProvider({ accounts: ['0xabc'], chainId: '0xaa36a7' });
    const adapter = makeAdapter(provider);

    const session = await adapter.connect('eip155:11155111');
    expect(session.account.address).toBe('0xabc');
    expect(session.network).toBe('eip155:11155111');

    // Simulate wallet-side events changing the active account/network.
    provider.emit('accountsChanged', ['0xdef']);
    provider.emit('chainChanged', '0x1');

    const nextSession = await adapter.getSession();
    expect(nextSession).toMatchObject({
      adapterId: 'evm-test',
      account: { address: '0xdef' },
      network: 'eip155:1',
      isConnected: true,
    });

    const network = await adapter.getNetwork('eip155:11155111');
    expect(network.network).toBe('eip155:1');
    expect(network.matchesExpected).toBe(false);
  });

  it('normalizes 4001 user rejection into WalletAdapterError', async () => {
    const provider = makeProvider();
    provider.request.mockImplementation(async ({ method }: RequestArgs) => {
      if (method === 'eth_requestAccounts') return ['0xabc'];
      if (method === 'eth_accounts') return ['0xabc'];
      if (method === 'eth_chainId') return '0xaa36a7';
      if (method === 'personal_sign') {
        throw Object.assign(new Error('User rejected the request'), { code: 4001 });
      }
      return null;
    });
    const adapter = makeAdapter(provider);
    await adapter.connect('eip155:11155111');

    await expect(
      adapter.signMessage({ kind: 'message', message: 'hello' }),
    ).rejects.toMatchObject({
      name: 'WalletAdapterError',
      code: 'user_rejected',
      message: 'User rejected the wallet request',
    } satisfies Partial<WalletAdapterError>);
  });

  it('handles 4902 switch error by adding the chain then continuing', async () => {
    const provider = makeProvider({
      chainId: '0x1', // wallet starts on mainnet
      switchError: Object.assign(new Error('Unrecognized chain'), { code: 4902 }),
    });
    const adapter = makeAdapter(provider);

    // connect() attempts switch on mismatch; 4902 should trigger wallet_addEthereumChain.
    const session = await adapter.connect('eip155:11155111');

    expect(provider.request).toHaveBeenCalledWith({
      method: 'wallet_switchEthereumChain',
      params: [{ chainId: '0xaa36a7' }],
    });
    expect(provider.request).toHaveBeenCalledWith(
      expect.objectContaining({
        method: 'wallet_addEthereumChain',
        params: [expect.objectContaining({ chainId: '0xaa36a7' })],
      }),
    );
    // After addChain the mock moves to the requested chain; connect returns the post-switch session.
    expect(session.network).toBe('eip155:11155111');
    expect(session.isConnected).toBe(true);
  });
});
