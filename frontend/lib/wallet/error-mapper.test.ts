import { describe, expect, it } from 'vitest';
import { mapWalletError } from './error-mapper';
import type { WalletError } from './types';

type WalletId = 'freighter' | 'xbull' | 'albedo' | 'lobstr';

const WALLET_LABELS: Record<WalletId, string> = {
  freighter: 'Freighter',
  xbull: 'xBull',
  albedo: 'Albedo',
  lobstr: 'LOBSTR',
};

/** Exact strings Freighter surfaces when the user dismisses the popup. */
const FREIGHTER_REJECTION_PHRASES = [
  'user declined',
  'declined access',
  'signing denied',
  'user rejected',
  'transaction was rejected',
  'request rejected',
  'user cancelled',
  'user canceled',
  'user cancel',
  'rejected by user',
  'denied by user',
  'user denied',
];

describe('mapWalletError rejection phrases', () => {
  it.each(FREIGHTER_REJECTION_PHRASES)(
    'maps the Freighter phrase "%s" to the declined copy',
    (phrase) => {
      expect(mapWalletError(new Error(phrase), 'freighter')).toEqual({
        headline: 'Request declined',
        detail: 'Freighter did not approve the request.',
        recovery: 'Open your wallet, approve the request, and try again.',
      });
    },
  );

  it('matches rejection phrases regardless of casing', () => {
    expect(mapWalletError(new Error('USER DECLINED'), 'freighter')).toMatchObject({
      headline: 'Request declined',
    });
    expect(mapWalletError('Signing Denied', 'freighter')).toMatchObject({
      headline: 'Request declined',
    });
  });

  it('maps xBull, Albedo, and LOBSTR rejection strings to their own labels', () => {
    const cases: Array<[WalletId, string]> = [
      ['xbull', 'User rejected the request'],
      ['albedo', 'User cancelled the request'],
      ['lobstr', 'Request rejected'],
    ];

    for (const [walletId, message] of cases) {
      const copy = mapWalletError(new Error(message), walletId);
      expect(copy).toEqual({
        headline: 'Request declined',
        detail: `${WALLET_LABELS[walletId]} did not approve the request.`,
        recovery: 'Open your wallet, approve the request, and try again.',
      });
    }
  });

  it('falls back to a generic label when no wallet id is known', () => {
    expect(mapWalletError(new Error('user declined'))).toMatchObject({
      detail: 'Your wallet did not approve the request.',
    });
    expect(mapWalletError(new Error('user denied'), 'unknown-wallet')).toMatchObject({
      detail: 'Your wallet did not approve the request.',
    });
  });
});

describe('mapWalletError typed codes', () => {
  it('maps user_rejected to the declined copy', () => {
    const error: WalletError = { message: 'whatever', code: 'user_rejected' };

    expect(mapWalletError(error, 'freighter')).toMatchObject({
      headline: 'Request declined',
    });
  });

  it('maps not_installed for each wallet label', () => {
    const error: WalletError = { message: 'whatever', code: 'not_installed' };

    expect(mapWalletError(error, 'lobstr')).toEqual({
      headline: 'LOBSTR is not installed',
      detail: 'The LOBSTR browser extension could not be found.',
      recovery: 'Install LOBSTR from the browser extension store, then try again.',
    });
  });

  it('maps network_mismatch', () => {
    const error: WalletError = { message: 'whatever', code: 'network_mismatch' };

    expect(mapWalletError(error, 'xbull')).toEqual({
      headline: 'Network mismatch',
      detail: 'xBull is connected to a different Stellar network than the app.',
      recovery: 'Switch your wallet network to match the app and reconnect.',
    });
  });

  it('maps not_connected', () => {
    const error: WalletError = { message: 'whatever', code: 'not_connected' };

    expect(mapWalletError(error, 'albedo')).toEqual({
      headline: 'Wallet not connected',
      detail: 'Albedo session ended or was revoked.',
      recovery: 'Reconnect your wallet to continue.',
    });
  });

  it('returns null for an unrecognized code', () => {
    expect(
      mapWalletError({ message: 'something broke', code: 'unknown_code' }, 'freighter'),
    ).toBeNull();
  });

  it('lets the code take precedence over a generic message', () => {
    const error: WalletError = { message: 'unrelated text', code: 'user_rejected' };

    expect(mapWalletError(error, 'freighter')?.headline).toBe('Request declined');
  });
});

describe('mapWalletError EIP-1193 shapes', () => {
  it('maps code 4001 to the declined copy', () => {
    expect(mapWalletError({ code: 4001 }, 'freighter')).toMatchObject({
      headline: 'Request declined',
    });
  });

  it('maps the ACTION_REJECTED string code', () => {
    expect(mapWalletError({ code: 'ACTION_REJECTED' }, 'xbull')).toMatchObject({
      headline: 'Request declined',
    });
  });

  it('does not treat a numeric code on a message-bearing object as a rejection', () => {
    // Numeric codes belong to the EVM adapter layer; the Stellar mapper only
    // understands the string `WalletError.code` contract, so it falls through.
    expect(mapWalletError({ message: 'boom', code: 4001 }, 'freighter')).toBeNull();
  });
});

describe('mapWalletError message analysis', () => {
  it('maps "not installed" and "extension not found"', () => {
    expect(mapWalletError(new Error('Freighter not installed'), 'freighter')).toEqual({
      headline: 'Freighter is not installed',
      detail: 'The Freighter browser extension could not be found.',
      recovery: 'Install Freighter from the browser extension store, then try again.',
    });

    expect(
      mapWalletError(new Error('Extension not found'), 'xbull')?.headline,
    ).toBe('xBull is not installed');
  });

  it('maps network mismatch wording', () => {
    expect(mapWalletError(new Error('Network mismatch detected'), 'albedo')).toEqual({
      headline: 'Network mismatch',
      detail: 'Albedo is connected to a different Stellar network than the app.',
      recovery: 'Switch your wallet to the same network as the app and reconnect.',
    });

    expect(mapWalletError(new Error('wrong network'), 'lobstr')?.headline).toBe(
      'Network mismatch',
    );
  });

  it('maps disconnected wording', () => {
    expect(mapWalletError(new Error('Wallet not connected'), 'freighter')).toEqual({
      headline: 'Wallet not connected',
      detail: 'Freighter is no longer connected.',
      recovery: 'Reconnect your wallet to continue.',
    });

    expect(mapWalletError(new Error('No session found'), 'xbull')?.headline).toBe(
      'Wallet not connected',
    );
  });

  it('returns null for an unrecognized message', () => {
    expect(mapWalletError(new Error('Something exploded'), 'freighter')).toBeNull();
  });
});

describe('mapWalletError non-Error inputs', () => {
  it('reads the message from a plain object', () => {
    expect(mapWalletError({ message: 'user rejected' }, 'freighter')).toMatchObject({
      headline: 'Request declined',
    });
  });

  it('accepts a bare string', () => {
    expect(mapWalletError('user declined', 'albedo')).toMatchObject({
      headline: 'Request declined',
    });
    expect(mapWalletError('totally unknown', 'albedo')).toBeNull();
  });

  it('returns null for null, undefined, numbers, and empty objects', () => {
    expect(mapWalletError(null, 'freighter')).toBeNull();
    expect(mapWalletError(undefined, 'freighter')).toBeNull();
    expect(mapWalletError(0, 'freighter')).toBeNull();
    expect(mapWalletError(42, 'freighter')).toBeNull();
    expect(mapWalletError({}, 'freighter')).toBeNull();
  });

  it('coerces a non-string object message through String()', () => {
    expect(mapWalletError({ message: 4001 }, 'freighter')).toBeNull();
  });
});
