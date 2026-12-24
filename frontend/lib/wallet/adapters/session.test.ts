import { describe, expect, it, vi, beforeEach } from 'vitest';
import { WalletAdapterError } from './errors';
import {
  connectChainWallet,
  createEmptyChainWalletState,
  disconnectChainWallet,
  getChainExecutionSupport,
  refreshAvailableWallets,
  sendWithChainWallet,
  signMessageWithChainWallet,
  signWithChainWallet,
} from './session';
import * as registry from './registry';
import type {
  ChainNetworkInfo,
  ChainWalletAdapter,
  ChainWalletSession,
  ExecutionSupport,
  SendTransactionResult,
  SignedMessageResult,
  SignedTransactionResult,
} from './types';

vi.mock('./registry', () => ({
  getAdapter: vi.fn(),
  listAvailableChainWallets: vi.fn(),
}));

function makeSession(overrides: Partial<ChainWalletSession> = {}): ChainWalletSession {
  return {
    adapterId: 'evm-injected',
    chainFamily: 'evm',
    account: { address: '0xabc' },
    network: 'eip155:11155111',
    isConnected: true,
    ...overrides,
  };
}

function makeNetworkInfo(overrides: Partial<ChainNetworkInfo> = {}): ChainNetworkInfo {
  return {
    network: 'eip155:11155111',
    raw: '0xaa36a7',
    matchesExpected: true,
    expected: 'eip155:11155111',
    ...overrides,
  };
}

function makeAdapter(overrides: Partial<ChainWalletAdapter> = {}): ChainWalletAdapter {
  return {
    id: 'evm-injected',
    label: 'Injected EVM',
    chainFamily: 'evm',
    detectInstalled: vi.fn(async () => true),
    connect: vi.fn(async () => makeSession()),
    disconnect: vi.fn(async () => undefined),
    getSession: vi.fn(async () => makeSession()),
    getNetwork: vi.fn(async () => makeNetworkInfo()),
    signMessage: vi.fn(async () => ({ signature: '0xsig', address: '0xabc' } as SignedMessageResult)),
    signTransaction: vi.fn(async () => ({ kind: 'evm_transaction', hash: '0xhash' } as SignedTransactionResult)),
    getCapabilities: vi.fn(async () => ({ checkedAt: 1, statuses: [] })),
    getExecutionSupport: vi.fn(() => ({
      kind: 'signing_only',
      code: 'chain_signing_available',
      message: 'ok',
    } as ExecutionSupport)),
    ...overrides,
  };
}

describe('session helpers', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('createEmptyChainWalletState returns empty disconnected state', () => {
    expect(createEmptyChainWalletState('eip155:11155111')).toEqual({
      session: null,
      expectedNetwork: 'eip155:11155111',
      networkInfo: null,
      networkMismatch: false,
      availableWallets: [],
      isLoading: false,
      error: null,
    });
  });

  it('refreshAvailableWallets delegates to registry', async () => {
    const wallets = [{ id: 'evm-injected', label: 'Injected', chainFamily: 'evm', installed: true }];
    vi.mocked(registry.listAvailableChainWallets).mockResolvedValue(wallets as any);

    const result = await refreshAvailableWallets('evm');

    expect(registry.listAvailableChainWallets).toHaveBeenCalledWith('evm');
    expect(result).toBe(wallets);
  });

  describe('connectChainWallet', () => {
    it('connects and reports no mismatch when network matches', async () => {
      const adapter = makeAdapter();
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      const result = await connectChainWallet('evm-injected', 'eip155:11155111');

      expect(adapter.connect).toHaveBeenCalledWith('eip155:11155111');
      expect(adapter.getNetwork).toHaveBeenCalledWith('eip155:11155111');
      expect(result.session.adapterId).toBe('evm-injected');
      expect(result.networkMismatch).toBe(false);
    });

    it('reports network mismatch when expected network does not match', async () => {
      const adapter = makeAdapter({
        getNetwork: vi.fn(async () => makeNetworkInfo({
          network: 'eip155:1',
          raw: '0x1',
          matchesExpected: false,
          expected: 'eip155:11155111',
        })),
      });
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      const result = await connectChainWallet('evm-injected', 'eip155:11155111');

      expect(result.networkMismatch).toBe(true);
      expect(result.networkInfo.matchesExpected).toBe(false);
    });

    it('throws WalletAdapterError for unknown adapter (unsupported chain/wallet)', async () => {
      vi.mocked(registry.getAdapter).mockReturnValue(undefined);

      await expect(connectChainWallet('nope-wallet')).rejects.toMatchObject({
        name: 'WalletAdapterError',
        code: 'not_installed',
        message: 'Unknown wallet adapter: nope-wallet',
      });
    });
  });

  describe('disconnectChainWallet', () => {
    it('is a no-op when adapter id is missing', async () => {
      await disconnectChainWallet(null);
      await disconnectChainWallet(undefined);
      expect(registry.getAdapter).not.toHaveBeenCalled();
    });

    it('is a no-op when adapter is not registered', async () => {
      vi.mocked(registry.getAdapter).mockReturnValue(undefined);
      await expect(disconnectChainWallet('missing')).resolves.toBeUndefined();
    });

    it('calls adapter.disconnect for a connected adapter', async () => {
      const adapter = makeAdapter();
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      await disconnectChainWallet('evm-injected');

      expect(adapter.disconnect).toHaveBeenCalledTimes(1);
    });
  });

  describe('signWithChainWallet', () => {
    it('delegates to adapter.signTransaction', async () => {
      const signed = { kind: 'evm_transaction', hash: '0xabc' } as SignedTransactionResult;
      const adapter = makeAdapter({ signTransaction: vi.fn(async () => signed) });
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      const req = { kind: 'evm_transaction', transaction: { to: '0x1' } } as const;
      await expect(signWithChainWallet('evm-injected', req)).resolves.toBe(signed);
      expect(adapter.signTransaction).toHaveBeenCalledWith(req);
    });

    it('throws for unknown adapter', async () => {
      vi.mocked(registry.getAdapter).mockReturnValue(undefined);
      await expect(
        signWithChainWallet('missing', { kind: 'evm_transaction', transaction: { to: '0x1' } })
      ).rejects.toBeInstanceOf(WalletAdapterError);
    });

    it('propagates sign errors from adapter', async () => {
      const err = new WalletAdapterError('User rejected', 'user_rejected', 'evm-injected');
      const adapter = makeAdapter({ signTransaction: vi.fn(async () => { throw err; }) });
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      await expect(
        signWithChainWallet('evm-injected', { kind: 'evm_transaction', transaction: { to: '0x1' } })
      ).rejects.toBe(err);
    });
  });

  describe('signMessageWithChainWallet', () => {
    it('throws for unknown adapter', async () => {
      vi.mocked(registry.getAdapter).mockReturnValue(undefined);
      await expect(
        signMessageWithChainWallet('missing', { kind: 'message', message: 'hi' })
      ).rejects.toMatchObject({ code: 'not_installed' });
    });

    it('propagates sign-message errors', async () => {
      const err = new Error('boom');
      const adapter = makeAdapter({ signMessage: vi.fn(async () => { throw err; }) });
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      await expect(
        signMessageWithChainWallet('evm-injected', { kind: 'message', message: 'hi' })
      ).rejects.toBe(err);
    });
  });

  describe('sendWithChainWallet', () => {
    it('sends when adapter supports sendTransaction', async () => {
      const sent: SendTransactionResult = { kind: 'evm_transaction', hash: '0x1' };
      const adapter = makeAdapter({ sendTransaction: vi.fn(async () => sent) });
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      const req = { kind: 'evm_transaction', transaction: { to: '0x2' } } as const;
      await expect(sendWithChainWallet('evm-injected', req)).resolves.toBe(sent);
    });

    it('throws unsupported_capability when adapter lacks sendTransaction', async () => {
      const adapter = makeAdapter();
      // ensure sendTransaction is absent
      // @ts-expect-error - intentionally removing optional capability
      delete adapter.sendTransaction;
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      await expect(
        sendWithChainWallet('evm-injected', { kind: 'evm_transaction', transaction: { to: '0x2' } })
      ).rejects.toMatchObject({ code: 'unsupported_capability' });
    });

    it('throws for unknown adapter', async () => {
      vi.mocked(registry.getAdapter).mockReturnValue(undefined);
      await expect(
        sendWithChainWallet('missing', { kind: 'evm_transaction', transaction: { to: '0x2' } })
      ).rejects.toMatchObject({ code: 'not_installed' });
    });

    it('propagates send errors', async () => {
      const err = new WalletAdapterError('denied', 'user_rejected', 'evm-injected');
      const adapter = makeAdapter({ sendTransaction: vi.fn(async () => { throw err; }) });
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      await expect(
        sendWithChainWallet('evm-injected', { kind: 'evm_transaction', transaction: { to: '0x2' } })
      ).rejects.toBe(err);
    });
  });

  describe('getChainExecutionSupport', () => {
    it('returns unsupported/not_connected for unknown adapter', () => {
      vi.mocked(registry.getAdapter).mockReturnValue(undefined);
      expect(getChainExecutionSupport('missing')).toMatchObject({
        kind: 'unsupported',
        code: 'not_connected',
      });
    });

    it('delegates to adapter.getExecutionSupport', () => {
      const support: ExecutionSupport = {
        kind: 'supported',
        code: 'stellar_native',
        message: 'ready',
      };
      const adapter = makeAdapter({ getExecutionSupport: vi.fn(() => support) });
      vi.mocked(registry.getAdapter).mockReturnValue(adapter);

      const hint = { sourceChain: 'stellar' as const, destinationChain: 'stellar' as const };
      expect(getChainExecutionSupport('evm-injected', hint)).toBe(support);
      expect(adapter.getExecutionSupport).toHaveBeenCalledWith(hint);
    });
  });
});
