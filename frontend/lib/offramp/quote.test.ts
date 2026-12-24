import { describe, expect, it } from 'vitest';

import {
  buildOfframpQuotePreview,
  buildOfframpRouteSteps,
  findOfframpSource,
  isValidNigerianAccountNumber,
} from './index';

describe('offramp quote preview', () => {
  it('quotes direct Stellar USDC to NGN with fee', () => {
    const asset = findOfframpSource('stellar-usdc')!;
    const quote = buildOfframpQuotePreview({
      asset,
      amount: '100',
      mode: 'direct',
    });

    expect(quote).not.toBeNull();
    expect(quote!.mode).toBe('direct');
    expect(quote!.indicative).toBe(true);
    expect(quote!.belowDisplayMinimum).toBe(false);
    expect(quote!.feeUsdc).toBe('0.50');
    expect(quote!.netUsdc).toBe('99.50');
    // 99.50 * 1580 = 157,210
    expect(quote!.receiveNgn).toBe('157,210.00');
  });

  it('flags positive amounts immediately below the ₦0.01 display threshold as belowDisplayMinimum', () => {
    const asset = findOfframpSource('stellar-usdc')!;
    // 0.000003 * 0.995 * 1580 = 0.0047163 -> rounds to 0.00
    const below = buildOfframpQuotePreview({
      asset,
      amount: '0.000003',
      mode: 'direct',
    });
    expect(below).not.toBeNull();
    expect(below!.belowDisplayMinimum).toBe(true);
    expect(below!.receiveNgn).toBe('0.00');

    // 0.000004 * 0.995 * 1580 = 0.0062884 -> rounds to 0.01
    const above = buildOfframpQuotePreview({
      asset,
      amount: '0.000004',
      mode: 'direct',
    });
    expect(above).not.toBeNull();
    expect(above!.belowDisplayMinimum).toBe(false);
    expect(above!.receiveNgn).toBe('0.01');
  });

  it('returns null for empty or invalid amounts', () => {
    const asset = findOfframpSource('stellar-usdc')!;
    expect(
      buildOfframpQuotePreview({ asset, amount: '', mode: 'direct' }),
    ).toBeNull();
    expect(
      buildOfframpQuotePreview({ asset, amount: '-1', mode: 'direct' }),
    ).toBeNull();
  });

  it('enforces swap decimal rules across Stellar and EVM source assets', () => {
    const stellarUsdc = findOfframpSource('stellar-usdc')!;
    const stellarXlm = findOfframpSource('stellar-xlm')!;
    const ethUsdc = findOfframpSource('eth-usdc')!;
    const baseUsdc = findOfframpSource('base-usdc')!;

    // Plain 7-decimal amounts succeed on Stellar (7 decimals) but fail on EVM (6 decimals)
    expect(
      buildOfframpQuotePreview({
        asset: stellarUsdc,
        amount: '100.1234567',
        mode: 'direct',
      }),
    ).not.toBeNull();
    expect(
      buildOfframpQuotePreview({
        asset: stellarXlm,
        amount: '100.1234567',
        mode: 'bridge',
      }),
    ).not.toBeNull();
    expect(
      buildOfframpQuotePreview({
        asset: ethUsdc,
        amount: '100.1234567',
        mode: 'bridge',
      }),
    ).toBeNull();
    expect(
      buildOfframpQuotePreview({
        asset: baseUsdc,
        amount: '100.1234567',
        mode: 'bridge',
      }),
    ).toBeNull();

    // Over-precision on Stellar (8 decimals) fails
    expect(
      buildOfframpQuotePreview({
        asset: stellarUsdc,
        amount: '100.12345678',
        mode: 'direct',
      }),
    ).toBeNull();

    // Whitespace is normalized on both Stellar and EVM
    expect(
      buildOfframpQuotePreview({
        asset: stellarUsdc,
        amount: '  100.25  ',
        mode: 'direct',
      }),
    ).not.toBeNull();
    expect(
      buildOfframpQuotePreview({
        asset: ethUsdc,
        amount: ' 1 000.50 ',
        mode: 'bridge',
      }),
    ).not.toBeNull();

    // Exponent notation is rejected on both Stellar and EVM
    for (const asset of [stellarUsdc, stellarXlm, ethUsdc, baseUsdc]) {
      for (const badAmount of ['1e2', '1E-3', '2e+4']) {
        expect(
          buildOfframpQuotePreview({
            asset,
            amount: badAmount,
            mode: asset.isStellarUsdc ? 'direct' : 'bridge',
          }),
        ).toBeNull();
      }
    }
  });
});

describe('offramp route steps', () => {
  it('skips bridge for direct Stellar USDC', () => {
    const asset = findOfframpSource('stellar-usdc')!;
    const steps = buildOfframpRouteSteps(asset, 'direct');
    expect(steps.map((s) => s.id)).toEqual([
      'source',
      'settle_usdc',
      'payout',
    ]);
  });

  it('includes CCTP bridge for Ethereum USDC', () => {
    const asset = findOfframpSource('eth-usdc')!;
    const steps = buildOfframpRouteSteps(asset, 'bridge');
    expect(steps.map((s) => s.id)).toEqual([
      'source',
      'bridge',
      'settle_usdc',
      'payout',
    ]);
  });

  it('swaps XLM on Stellar without a bridge hop', () => {
    const asset = findOfframpSource('stellar-xlm')!;
    const steps = buildOfframpRouteSteps(asset, 'bridge');
    expect(steps.map((s) => s.id)).toEqual([
      'source',
      'settle_usdc',
      'payout',
    ]);
    expect(steps[1].label).toMatch(/Swap/i);
  });
});

describe('isValidNigerianAccountNumber', () => {
  it('accepts 10-digit NUBAN', () => {
    expect(isValidNigerianAccountNumber('0123456789')).toBe(true);
  });

  it('rejects short or non-numeric values', () => {
    expect(isValidNigerianAccountNumber('123')).toBe(false);
    expect(isValidNigerianAccountNumber('abcdefghij')).toBe(false);
  });
});
